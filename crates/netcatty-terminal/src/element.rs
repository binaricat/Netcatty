//! Custom GPUI `TerminalElement` for high-performance GPU cell rendering.
//!
//! Renders:
//! - Terminal background fill + optional active cursor line highlight
//! - Optional left timestamp gutter (measured from eight tabular digits, hidden on `ALT_SCREEN` #4056)
//! - Per-cell background rects (coalesced horizontally)
//! - Selection highlight rectangles
//! - Search match & active-match highlights
//! - Keyword regex highlights (skipping non-default ANSI cells #3941)
//! - Foreground text runs batched per row (capped at 64 cells per run to avoid
//!   glyph atlas overflow #4063/#4358) via `window.text_system().shape_line`,
//!   supporting ligatures, CJK wide glyphs (`WIDE_CHAR`/`WIDE_CHAR_SPACER`),
//!   underlines, strikethrough, and IME preedit overlay
//! - Cursor (`Block` / `Bar` with `cursor_bar_width` / `Underline`)

mod ascii_metrics;
mod grid_text;
mod search_paint;
mod ime;
mod contrast;
#[cfg(all(test, target_os = "windows", feature = "ui-tests"))]
mod windows_weight;
use std::panic::Location;
use std::sync::Arc;

use alacritty_terminal::term::cell::Flags as CellFlags;
use gpui_kit::{
    fill, outline, point, px, size, App, BorderStyle, Bounds, Element, ElementId, Font, FontFeatures, FontStyle,
    FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    Pixels, Point, SharedString, Size, StrikethroughStyle, Style, TextAlign, TextRun,
    UnderlineStyle, Window,
};
use parking_lot::Mutex;
use vte::ansi::{Color as AnsiColor, NamedColor};

use crate::engine::{
    match_keyword_highlights_on_row, CompiledHighlightRule, CursorShape, SearchMatch,
    TerminalConfig, TerminalRenderSnapshot,
};
use crate::themes::{resolve_ansi_color, TerminalPalette};

/// Maximum cells shaped in a single `shape_line` batch to prevent WebGL/glyph atlas
/// overflow on long ligature/punctuation lines (regressions #4063, #4358).
pub const MAX_SHAPED_RUN_CELLS: usize = 64;

fn paint_grid_underline(
    window: &mut Window,
    style: CellFlags,
    origin: Point<Pixels>,
    cell_width: Pixels,
    line_height: Pixels,
    color: Hsla,
) {
    let pixel = px(1. / window.scale_factor());
    let y = origin.y + line_height - pixel * 2.;
    let mut segment = |x: Pixels, y: Pixels, width: Pixels| {
        window.paint_quad(fill(
            Bounds {
                origin: point(x, y),
                size: size(width, pixel),
            },
            color,
        ));
    };
    if style.contains(CellFlags::DOUBLE_UNDERLINE) {
        segment(origin.x, y - pixel * 2., cell_width);
        segment(origin.x, y, cell_width);
    } else {
        let length = if style.contains(CellFlags::DOTTED_UNDERLINE) {
            pixel
        } else {
            pixel * 3.
        };
        let period = length + pixel;
        let mut offset = px(0.);
        while offset < cell_width {
            segment(origin.x + offset, y, length.min(cell_width - offset));
            offset += period;
        }
    }
}

const TIMESTAMP_SAMPLE: &str = "88:88:88";

fn timestamp_font(mut font: Font) -> Font {
    Arc::make_mut(&mut font.features.0).push(("tnum".into(), 1));
    font
}

/// Live measured terminal cell geometry shared between `TerminalElement` and `TerminalView`
/// for pixel-to-cell mouse mapping, resize grid calculation, and cursor-anchored IME bounds.
#[derive(Debug, Clone, Copy)]
pub struct TerminalLayoutMetrics {
    pub origin: Point<Pixels>,
    pub bounds: Bounds<Pixels>,
    pub cell_width: Pixels,
    pub line_height: Pixels,
    pub gutter_width: Pixels,
    pub cols: usize,
    pub rows: usize,
}

impl Default for TerminalLayoutMetrics {
    fn default() -> Self {
        Self {
            origin: point(px(0.0), px(0.0)),
            bounds: Bounds::default(),
            cell_width: px(8.0),
            line_height: px(18.0),
            gutter_width: px(0.0),
            cols: 80,
            rows: 24,
        }
    }
}

// On macOS the Chromium canvas used by xterm reports independently rounded
// fontBoundingBoxAscent and fontBoundingBoxDescent (Menlo 14px yields 13 + 3).
fn measured_char_height(ascent: f32, descent: f32) -> f32 {
    if cfg!(target_os = "macos") {
        ascent.abs().round() + descent.abs().round()
    } else {
        ascent.abs() + descent.abs()
    }
}

// xterm WebGL rounds the character box and the padded cell in device pixels.
fn grid_line_height(natural: f32, padding: f32, scale: f32) -> Pixels {
    let char_height = (natural * scale).ceil();
    px((char_height * (1. + padding / 10.)).floor() / scale).max(px(1.))
}

impl TerminalLayoutMetrics {
    /// Map a window-space pixel coordinate to viewport `(col, row)`.
    pub fn pixel_to_cell(&self, pos: Point<Pixels>) -> (usize, usize) {
        let rel_x = (pos.x - self.origin.x - self.gutter_width).max(px(0.0));
        let rel_y = (pos.y - self.origin.y).max(px(0.0));
        let cw = f32::from(self.cell_width).max(1.0);
        let lh = f32::from(self.line_height).max(1.0);
        let col = (f32::from(rel_x) / cw).floor() as usize;
        let row = (f32::from(rel_y) / lh).floor() as usize;
        (
            col.min(self.cols.saturating_sub(1)),
            row.min(self.rows.saturating_sub(1)),
        )
    }

    /// Compute window-space rectangle for a specific viewport cell `(col, row)` (used by IME).
    pub fn cell_bounds(&self, col: usize, row: usize) -> Bounds<Pixels> {
        let x = self.origin.x + self.gutter_width + self.cell_width * (col as f32);
        let y = self.origin.y + self.line_height * (row as f32);
        Bounds {
            origin: point(x, y),
            size: size(self.cell_width, self.line_height),
        }
    }
}

/// Custom GPUI Element rendering one terminal pane's grid.
pub struct TerminalElement {
    id: ElementId,
    snapshot: TerminalRenderSnapshot,
    palette: TerminalPalette,
    config: TerminalConfig,
    compiled_highlights: Vec<CompiledHighlightRule>,
    search_matches: Arc<[SearchMatch]>,
    active_search: Option<SearchMatch>,
    search_origin: (u64, i64),
    ime_preedit: Option<String>,
    focused: bool,
    cursor_phase:bool,
    content_inset: Point<Pixels>,
    history_preview: bool,
    hovered_link: Option<crate::engine::HoverSpan>,
    fallbacks: gpui_kit::FontFallbacks,
    metrics_out: Arc<Mutex<TerminalLayoutMetrics>>,
    on_grid_resized: Option<Arc<dyn Fn(u16, u16) + Send + Sync>>,
    on_paint_input: Option<Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App)>>,
}

impl TerminalElement {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<ElementId>,
        snapshot: TerminalRenderSnapshot,
        mut palette: TerminalPalette,
        config: TerminalConfig,
        compiled_highlights: Vec<CompiledHighlightRule>,
        search_matches: Arc<[SearchMatch]>,
        active_search_index: usize,
        ime_preedit: Option<String>,
        focused: bool,
        metrics_out: Arc<Mutex<TerminalLayoutMetrics>>,
        on_grid_resized: Option<Arc<dyn Fn(u16, u16) + Send + Sync>>,
    ) -> Self {
        snapshot.apply_program_colors(&mut palette);
        Self {
            id: id.into(),
            search_origin: (snapshot.history_generation, snapshot.search_top),
            snapshot,
            palette,
            fallbacks: crate::themes::typography::fallback_stack(&config),
            config,
            compiled_highlights,
            active_search: search_matches.get(active_search_index).cloned(),
            search_matches,
            ime_preedit,
            focused,
            cursor_phase:true,
            content_inset: point(px(10.), px(4.)),
            history_preview: false,
            hovered_link: None,
            metrics_out,
            on_grid_resized,
            on_paint_input: None,
        }
    }

    /// TerminalView.tsx uses a 4px body inset and 6px of inner left padding.
    /// The normal and search bars occupy 28 and 60px in flow, respectively,
    /// while Electron's resolveTerminalTopOffsets reserves 30 and 64px.
    pub(crate) fn with_grid_insets(mut self, preview: bool, header: bool, search: bool) -> Self {
        self.history_preview = preview;
        self.content_inset.y = px(if search { 8. } else if header { 6. } else { 4. });
        self
    }

    // Moving through saved history must not resize the running application's PTY.
    fn paint_inset(&self) -> Point<Pixels> {
        if self.history_preview { point(px(6.), px(0.)) } else { self.content_inset }
    }
    pub(crate) fn with_active_search(mut self, active: Option<SearchMatch>, origin: (u64, i64)) -> Self {
        self.search_origin = origin;
        self.active_search = active;
        self
    }

    pub fn with_cursor_phase(mut self,visible:bool)->Self {self.cursor_phase=visible;self}
    pub fn with_hovered_link(mut self, link: Option<(usize, std::ops::Range<usize>)>) -> Self {
        self.hovered_link = link.map(|(row, cols)| crate::engine::HoverSpan::single(row, cols));
        self
    }

    pub(crate) fn with_hovered_span(mut self, link: Option<crate::engine::HoverSpan>) -> Self {
        self.hovered_link = link;
        self
    }

    /// Register a callback invoked during `Element::paint` (e.g. `window.handle_input`
    /// for IME/keyboard input handling, which GPUI only allows during the paint phase).
    pub fn with_paint_input(
        mut self,
        f: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_paint_input = Some(Box::new(f));
        self
    }

    fn base_font(&self, bold: bool, italic: bool) -> Font {
        Self::configured_font(&self.config, &self.fallbacks, bold, italic)
    }

    fn configured_font(config: &TerminalConfig, fallbacks: &gpui_kit::FontFallbacks, bold: bool, italic: bool) -> Font {
        let weight = if bold {
            FontWeight(crate::themes::typography::requested_bold_weight(&config.font_family, config.font_weight, config.font_weight_bold) as f32)
        } else {
            FontWeight(config.font_weight as f32)
        };
        let features = if config.font_ligatures {
            FontFeatures::default()
        } else {
            FontFeatures::disable_ligatures()
        };
        Font {
            family: SharedString::from(config.font_family.clone()),
            features,
            fallbacks: Some(fallbacks.clone()),
            weight,
            style: if italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        }
    }
}

pub struct TerminalPrepaintState {
    hitbox: Hitbox,
    cell_width: Pixels,
    line_height: Pixels,
    gutter_width: Pixels,
    font_size: Pixels,
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = TerminalPrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui_kit::relative(1.0).into();
        style.size.height = gpui_kit::relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let font_size = px(self.config.font_size.clamp(8.0, 48.0));
        let text_system = window.text_system();
        let mut font = self.base_font(false, false);
        if cfg!(target_os = "windows") || cfg!(target_os = "macos") {
            let fallback = ascii_metrics::platform_fallback(&self.config.font_family, |family| {
                let mut probe = font.clone();
                if family != self.config.font_family {
                    probe.family = SharedString::from(family.to_owned());
                }
                let id = text_system.resolve_font(&probe);
                ['M', 'i', '0'].map(|ch| {
                    text_system.advance(id, font_size, ch).ok().map(|a| a.width.as_f32())
                })
            });
            // Only change this render element. Measurement, styled text and
            // IME must all use the same family without rewriting preferences.
            if let Some(family) = fallback {
                self.config.font_family = family.to_owned();
                self.fallbacks = crate::themes::typography::fallback_stack(&self.config);
                font = self.base_font(false, false);
            }
        }
        let font_id = text_system.resolve_font(&font);
        let cell_width = text_system
            .advance(font_id, font_size, 'M')
            .map(|adv| adv.width)
            .unwrap_or_else(|_| px(f32::from(font_size) * 0.6))
            .max(px(4.0));
        // Match xterm WebGL's integer device-pixel advance. Round the cell,
        // not each glyph position, to avoid accumulated drift across the line.
        let scale = window.scale_factor().max(1.);
        let cell_width = px((cell_width.as_f32() * scale).floor() / scale);
        let natural_height = measured_char_height(
            f32::from(text_system.ascent(font_id, font_size)),
            f32::from(text_system.descent(font_id, font_size)),
        );
        let line_height = grid_line_height(natural_height, self.config.line_padding, scale);
        let gutter_width = if self.config.show_line_timestamps && !self.snapshot.alt_screen {
            let sample = TextRun {
                len: TIMESTAMP_SAMPLE.len(), font: timestamp_font(font),
                color: self.palette.timestamp, background_color: None, underline: None, strikethrough: None,
            };
            let measured = text_system.shape_line(TIMESTAMP_SAMPLE.into(),font_size,&[sample],None).width.as_f32();
            let text_width=if measured.is_finite() && measured>0. { measured } else { font_size.as_f32() * 8. * 0.62 };
            px((text_width + 16.).max(56.).ceil())
        } else {
            px(0.0)
        };

        let avail_w = (bounds.size.width - gutter_width - self.content_inset.x - px(4.)).as_f32().max(16.);
        let avail_h = (bounds.size.height - self.content_inset.y - px(4.)).as_f32().max(16.);
        let next_cols = ((avail_w / f32::from(cell_width)).floor() as usize).clamp(2, 500);
        let next_rows = ((avail_h / f32::from(line_height)).floor() as usize).clamp(1, 300);

        let grid_changed = {
            let mut m = self.metrics_out.lock();
            let changed = (m.cols, m.rows) != (next_cols, next_rows)
                || m.bounds.size.width <= px(32.) || m.bounds.size.height <= px(24.);
            m.origin = bounds.origin + self.paint_inset();
            m.bounds = bounds;
            m.cell_width = cell_width;
            m.line_height = line_height;
            m.gutter_width = gutter_width;
            m.cols = next_cols;
            m.rows = next_rows;
            changed
        };

        if (next_cols != self.snapshot.cols || next_rows != self.snapshot.rows)
            && bounds.size.width > px(32.0)
            && bounds.size.height > px(24.0)
        {
            // TerminalView fits the PTY during render, before prepaint knows the
            // new sidebar bounds. An idle shell may never produce another frame.
            if grid_changed {
                window.request_animation_frame();
            }
            if let Some(cb) = &self.on_grid_resized {
                cb(next_cols as u16, next_rows as u16);
            }
        }

        TerminalPrepaintState {
            hitbox,
            cell_width,
            line_height,
            gutter_width,
            font_size,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = &prepaint.hitbox;
        // 0. Register OS IME / EntityInputHandler during paint phase (required by GPUI).
        if let Some(register_input) = self.on_paint_input.take() {
            register_input(bounds, window, cx);
        }
        let previous_rendering = cx.text_rendering_mode();
        if self.config.font_smoothing {
            cx.set_text_rendering_mode(gpui_kit::TextRenderingMode::Grayscale);
        }
        let mut contrast_cache=contrast::ContrastCache::default();
        // 1. Terminal surface background.
        window.paint_quad(fill(bounds, self.palette.background));

        let origin = bounds.origin + self.paint_inset();
        let origin_x = origin.x;
        let origin_y = origin.y;
        let content_x = origin_x + prepaint.gutter_width;
        let cell_w = prepaint.cell_width;
        let line_h = prepaint.line_height;

        // 2. Optional active cursor line highlight.
        if self.config.highlight_cursor_line
            && !self.snapshot.alt_screen && !self.snapshot.has_selection
            && self.snapshot.cursor_row < self.snapshot.rows
        {
            let line_hl = self.palette.cursor_line;
            let row_rect = Bounds {
                origin: point(
                    content_x,
                    origin_y + line_h * (self.snapshot.cursor_row as f32),
                ),
                size: Size {
                    width: (bounds.size.width - prepaint.gutter_width - self.content_inset.x - px(4.)).max(px(0.)),
                    height: line_h,
                },
            };
            window.paint_quad(fill(row_rect, line_hl));
        }

        // 3. Optional left line-timestamp gutter separator.
        if prepaint.gutter_width > px(0.0) {
            let mut sep_color = self.palette.foreground;
            sep_color.a *= 0.08;
            window.paint_quad(fill(
                Bounds {
                    origin: point(content_x - px(4.5), bounds.origin.y),
                    size: size(px(0.5), bounds.size.height),
                },
                sep_color,
            ));
        }

        // Resolve each face once per paint; single-weight fonts may map two
        // requested weights to the same native face.
        let faces = [false, true].map(|italic| {
            let normal = self.base_font(false, italic);
            let bold = self.base_font(true, italic);
            let bold = if window.text_system().resolve_font(&normal)
                == window.text_system().resolve_font(&bold)
            {
                normal.clone()
            } else {
                bold
            };
            [normal, bold]
        });
        let gutter_font = (prepaint.gutter_width > px(0.)).then(|| timestamp_font(faces[0][0].clone()));
        let gutter_font_size = prepaint.font_size;
        let gutter_fg = self.palette.timestamp;

        // 4. Paint each visible row.
        let mut selections = self.snapshot.selection_ranges.iter().peekable();
        for (vp_row, row) in self.snapshot.visible_rows.iter().enumerate() {
            let row_y = origin_y + line_h * (vp_row as f32);

            // 4a. Timestamp gutter text.
            if let Some(gutter_font) = &gutter_font {
                if let Some(ts) = &row.timestamp {
                    let run = TextRun {
                        len: ts.len(),
                        font: gutter_font.clone(),
                        color: gutter_fg,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(
                        SharedString::from(ts.clone()),
                        gutter_font_size,
                        &[run],
                        None,
                    );
                    let _ = shaped.paint(
                        point(bounds.origin.x + prepaint.gutter_width - px(8.) - shaped.width, row_y),
                        line_h,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }

            // 4b. Composite selection into cell backgrounds before painting glyphs.
            let selected = selections.next_if(|(index, _)| *index == vp_row)
                .map(|(_, columns)| columns);
            let is_selected = |col: usize| selected.is_some_and(|range| range.contains(&col));
            let mut bg_run_start: Option<(usize, Hsla)> = None;
            for (col, cell) in row.cells.iter().enumerate() {
                let is_inverse = cell.flags.contains(CellFlags::INVERSE);
                let effective_bg = if is_inverse {
                    Some(resolve_ansi_color(
                        cell.fg,
                        &self.palette,
                        self.config.draw_bold_in_bright_colors,
                        cell.flags.contains(CellFlags::BOLD),
                        cell.flags.contains(CellFlags::DIM),
                    ))
                } else if matches!(cell.bg, AnsiColor::Named(NamedColor::Background)) {
                    None
                } else {
                    Some(resolve_ansi_color(
                        cell.bg,
                        &self.palette,
                        false,
                        false,
                        false,
                    ))
                };

                let effective_bg = if is_selected(col) {
                    Some(self.palette.selected_background(effective_bg))
                } else {
                    effective_bg
                };
                match (bg_run_start, effective_bg) {
                    (Some((s, prev_c)), Some(c)) if prev_c == c => {
                        bg_run_start = Some((s, prev_c));
                    }
                    (Some((s, prev_c)), next) => {
                        let rect = Bounds {
                            origin: point(content_x + cell_w * (s as f32), row_y),
                            size: size(cell_w * ((col - s) as f32), line_h),
                        };
                        window.paint_quad(fill(rect, prev_c));
                        bg_run_start = next.map(|c| (col, c));
                    }
                    (None, Some(c)) => {
                        bg_run_start = Some((col, c));
                    }
                    (None, None) => {}
                }
            }
            if let Some((s, prev_c)) = bg_run_start {
                let rect = Bounds {
                    origin: point(content_x + cell_w * (s as f32), row_y),
                    size: size(cell_w * ((row.cells.len() - s) as f32), line_h),
                };
                window.paint_quad(fill(rect, prev_c));
            }

            let cursor_here = self.cursor_phase && self.snapshot.cursor_visible && self.snapshot.cursor_row==vp_row;
            let block_cursor = cursor_here && self.focused && self.snapshot.cursor_shape==CursorShape::Block;
            if block_cursor {
                let col=self.snapshot.cursor_col;
                let wide=row.cells.get(col).is_some_and(|c| c.flags.contains(CellFlags::WIDE_CHAR));
                window.paint_quad(fill(Bounds{origin:point(content_x+cell_w*col as f32,row_y), size:size(cell_w*if wide{2.}else{1.},line_h)},self.palette.cursor));
            }

            // 4d. Keyword regex highlights (disabled on ALT_SCREEN or active output-flood
            // pressure `04d3-063`; skips ANSI-fg cells #3941 / 04b-266).
            let kw_overrides = if self.config.keyword_highlight_enabled
                && !self.snapshot.alt_screen
                && !self.snapshot.degrade_keyword_highlight
                && !self.compiled_highlights.is_empty()
            {
                let mut row_text = String::with_capacity(row.cells.len());
                let mut byte_map = Vec::with_capacity(row.cells.len() + 1);
                let mut has_ansi = Vec::with_capacity(row.cells.len());
                for cell in &row.cells {
                    byte_map.push(row_text.len());
                    has_ansi.push(cell.has_ansi_color);
                    if !cell.flags.contains(CellFlags::WIDE_CHAR_SPACER)
                        && !cell.flags.contains(CellFlags::LEADING_WIDE_CHAR_SPACER)
                    {
                        cell.append_text(&mut row_text);
                    }
                }
                byte_map.push(row_text.len());
                match_keyword_highlights_on_row(
                    &row_text,
                    &byte_map,
                    &has_ansi,
                    &self.compiled_highlights,
                )
            } else {
                Vec::new()
            };

            // 4e. Batched foreground text runs (capped at MAX_SHAPED_RUN_CELLS per batch #4063).
            let mut col = 0;
            while col < row.cells.len() {
                let cell = &row.cells[col];
                if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER)
                    || cell.flags.contains(CellFlags::LEADING_WIDE_CHAR_SPACER)
                    || cell.flags.contains(CellFlags::HIDDEN)
                    || cell.blank_without_decoration()
                {
                    col += 1;
                    continue;
                }

                let start_col = col;
                let mut batch_text = String::new();
                let mut runs: Vec<TextRun> = Vec::new();
                let mut batch_cells = 0usize;
                let mut cell_starts = Vec::new();

                while col < row.cells.len() && batch_cells < MAX_SHAPED_RUN_CELLS {
                    let cur = &row.cells[col];
                    if cur.flags.contains(CellFlags::WIDE_CHAR_SPACER)
                        || cur.flags.contains(CellFlags::LEADING_WIDE_CHAR_SPACER)
                    {
                        col += 1;
                        continue;
                    }
                    if cur.flags.contains(CellFlags::HIDDEN) {
                        break;
                    }
                    // Break batch before a long run of plain spaces so we don't shape empty padding.
                    if cur.blank_without_decoration()
                        && col + 1 < row.cells.len()
                        && row.cells[col + 1].blank_without_decoration()
                    {
                        break;
                    }

                    let is_wide = cur.flags.contains(CellFlags::WIDE_CHAR);
                    let is_bold = cur.flags.contains(CellFlags::BOLD);
                    let is_italic = cur.flags.contains(CellFlags::ITALIC);
                    let is_dim = cur.flags.contains(CellFlags::DIM);
                    let is_inverse = cur.flags.contains(CellFlags::INVERSE);

                    let mut fg_color = if is_inverse {
                        resolve_ansi_color(cur.bg, &self.palette, false, false, false)
                    } else if let Some(kw) = kw_overrides
                        .iter()
                        .find(|span| col >= span.col_start && col < span.col_end)
                    {
                        kw.color
                    } else {
                        resolve_ansi_color(
                            cur.fg,
                            &self.palette,
                            self.config.draw_bold_in_bright_colors,
                            is_bold,
                            is_dim,
                        )
                    };
                    if self.config.minimum_contrast>1 {
                        let actual_bg = if is_inverse {resolve_ansi_color(cur.fg,&self.palette,false,false,false)}
                            else if self.config.highlight_cursor_line && !self.snapshot.alt_screen && !self.snapshot.has_selection && self.snapshot.cursor_row==vp_row && matches!(cur.bg,AnsiColor::Named(NamedColor::Background)){self.palette.cursor_line}
                            else {resolve_ansi_color(cur.bg,&self.palette,false,false,false)};
                        let actual_bg = if is_selected(col) {
                            let ansi = is_inverse || !matches!(cur.bg, AnsiColor::Named(NamedColor::Background));
                            self.palette.selected_background(ansi.then_some(actual_bg))
                        } else { actual_bg };
                        fg_color=contrast_cache.foreground(cur.c,fg_color,actual_bg,self.config.minimum_contrast,is_dim);
                    }
                    if block_cursor && col==self.snapshot.cursor_col { fg_color=self.palette.background; }
                    let underline_color = cur.underline_color.map_or(fg_color, |color| {
                        resolve_ansi_color(color, &self.palette, false, false, false)
                    });
                    let underline = if cur.flags.intersects(CellFlags::UNDERLINE | CellFlags::UNDERCURL) {
                        Some(UnderlineStyle {
                            thickness: px(1.),
                            color: Some(underline_color),
                            wavy: cur.flags.contains(CellFlags::UNDERCURL),
                        })
                    } else {
                        let style = cur.flags
                            & (CellFlags::DOUBLE_UNDERLINE
                                | CellFlags::DOTTED_UNDERLINE
                                | CellFlags::DASHED_UNDERLINE);
                        if !style.is_empty() {
                            paint_grid_underline(
                                window,
                                style,
                                point(content_x + cell_w * col as f32, row_y),
                                cell_w * if is_wide { 2. } else { 1. },
                                line_h,
                                underline_color,
                            );
                        } else if cur.has_hyperlink {
                            paint_grid_underline(
                                window,
                                CellFlags::DOTTED_UNDERLINE,
                                point(content_x + cell_w * col as f32, row_y),
                                cell_w * if is_wide { 2. } else { 1. },
                                line_h,
                                fg_color,
                            );
                        }
                        None
                    };
                    let strikethrough = if cur.flags.contains(CellFlags::STRIKEOUT) {
                        Some(StrikethroughStyle {
                            thickness: px(1.0),
                            color: Some(fg_color),
                        })
                    } else {
                        None
                    };

                    let font = faces[is_italic as usize][is_bold as usize].clone();
                    let before=batch_text.len();
                    cell_starts.push(grid_text::CellStart {byte:before,column:col-start_col});
                    cur.append_text(&mut batch_text);
                    let ch_len=batch_text.len()-before;
                    if let Some(last) = runs.last_mut() {
                        if last.color == fg_color
                            && last.font == font
                            && last.underline == underline
                            && last.strikethrough == strikethrough
                        {
                            last.len += ch_len;
                        } else {
                            runs.push(TextRun {
                                len: ch_len,
                                font,
                                color: fg_color,
                                background_color: None,
                                underline,
                                strikethrough,
                            });
                        }
                    } else {
                        runs.push(TextRun {
                            len: ch_len,
                            font,
                            color: fg_color,
                            background_color: None,
                            underline,
                            strikethrough,
                        });
                    }

                    batch_cells += if is_wide { 2 } else { 1 };
                    col += if is_wide { 2 } else { 1 };
                }

                if !batch_text.is_empty() {
                    cell_starts.push(grid_text::CellStart{byte:batch_text.len(),column:col-start_col});
                    let shaped=grid_text::shape(window,batch_text,prepaint.font_size,&runs,&cell_starts,cell_w,self.config.font_ligatures);
                    let _ = shaped.paint(
                        point(content_x + cell_w * (start_col as f32), row_y),
                        line_h,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
            // xterm draws a continuous foreground stroke across the cells,
            // including spaces in OSC 8 labels and any fully wrapped rows.
            if let Some(cols) = self.hovered_link.and_then(|span| span.columns(vp_row, self.snapshot.cols)) {
                let at = point(content_x + cell_w * cols.start as f32,
                    row_y + line_h - px(1.) - px(1. / window.scale_factor()));
                window.paint_quad(fill(Bounds::new(at, size(cell_w * cols.len() as f32, px(1.))), self.palette.foreground));
            }
        }

        // 5. xterm's search decorations overlay selection and glyphs.
        if !self.search_matches.is_empty() || self.active_search.is_some() {
            let rows = search_paint::rows(&self.snapshot, self.search_origin);
            for (vp_row, columns, active) in search_paint::layers(
                &self.search_matches, self.active_search.as_ref(), rows, self.snapshot.cols,
            ) {
                let row_y = origin_y + line_h * vp_row as f32;
                let mut color = crate::themes::hex_rgb(if active { 0xff8800 } else { 0xffff00 });
                color.a = if active { 0x88 as f32 / 255. } else { 0x44 as f32 / 255. };
                let rect = Bounds {
                    origin: point(content_x + cell_w * columns.start as f32, row_y),
                    size: size(cell_w * columns.len() as f32, line_h),
                };
                window.paint_quad(fill(rect, color));
                color.a = 1.;
                // CSS outline is outside the matched cells, unlike a GPUI border.
                window.paint_quad(outline(rect.dilate(px(1.)), color, BorderStyle::Solid));
            }
        }

        // Row spans are clipped to surviving cells after scrollback, overwrite and erase.
        for span in &self.snapshot.image_spans {
            let x = content_x + cell_w * span.col as f32;
            let y = origin_y + line_h * span.row as f32;
            let clip = Bounds::new(point(x, y), size(cell_w * span.len as f32, line_h));
            let full = Bounds::new(
                point(x - cell_w * span.x as f32, y - line_h * span.y as f32),
                size(cell_w * span.cols as f32, line_h * span.rows as f32),
            );
            let (full, clip) = if let Some(drawing) = span.drawing {
                let (texture, visible) = drawing.bounds(full.origin, cell_w, line_h);
                (texture, clip.intersect(&visible))
            } else {
                (full, clip)
            };
            let _ = window.paint_image(clip.intersect(&bounds), full, Default::default(), span.image.clone(), 0, false);
        }

        // 6. Cursor rendering (Block / Bar / Underline).
        if self.cursor_phase && self.snapshot.cursor_visible && self.snapshot.cursor_row < self.snapshot.rows {
            let cx_pos = content_x + cell_w * (self.snapshot.cursor_col as f32);
            let cy_pos = origin_y + line_h * (self.snapshot.cursor_row as f32);
            let cursor_color = self.palette.cursor;
            let wide=self.snapshot.visible_rows.get(self.snapshot.cursor_row).and_then(|r|r.cells.get(self.snapshot.cursor_col)).is_some_and(|c| c.flags.contains(CellFlags::WIDE_CHAR));
            let cursor_width=cell_w*if wide{2.}else{1.};
            if !self.focused {
                window.paint_quad(outline(Bounds{origin:point(cx_pos,cy_pos),size:size(cursor_width,line_h)},cursor_color,BorderStyle::Solid));
            } else { match self.snapshot.cursor_shape {
                CursorShape::Block => {},
                CursorShape::Bar => {
                    let bar_w = px(self.config.cursor_bar_width.clamp(1.0, 4.0));
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(cx_pos, cy_pos),
                            size: size(bar_w, line_h),
                        },
                        cursor_color,
                    ));
                }
                CursorShape::Underline => {
                    // xterm RectangleRenderer paints a single logical pixel.
                    let h = px(1.0);
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(cx_pos, cy_pos + line_h - h),
                            size: size(cursor_width, h),
                        },
                        cursor_color,
                    ));
                }
            }}
        }

        self.paint_preedit(prepaint.font_size, window, cx);
        cx.set_text_rendering_mode(previous_rendering);
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn grid_line_height_rounds_on_the_scaled_pixel_grid() {
    #[cfg(target_os = "macos")]
    for (size, expected) in [(10., 11.), (14., 16.), (16., 19.), (32., 38.)] {
        let height = measured_char_height(size * 1901. / 2048., size * -483. / 2048.);
        assert_eq!(grid_line_height(height, 0., 2.), px(expected));
    }
    assert_eq!(grid_line_height(17.2, 0., 1.), px(18.));
    assert_eq!(grid_line_height(17.2, 0., 2.), px(17.5));
    assert_eq!(grid_line_height(17.2, 1., 2.), px(19.));
    assert_eq!(grid_line_height(17.2, 1., 1.25), px(19.2));
}
