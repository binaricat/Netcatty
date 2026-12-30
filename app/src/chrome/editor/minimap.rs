//! The document overview shares the editor's parsed syntax and folded, wrapped display rows.
mod markers;
use super::*;
use gpui_kit::base::input::{DisplayPoint, RopeExt};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::input::{
    FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, InputHighlighterFactory, Rope,
};
use std::{cell::Cell, ops::Range, sync::Arc};

const GUTTER: usize = 8;
const SCROLLBAR: f32 = 14.;
fn font_scale(dpr: f32) -> usize {
    if dpr >= 2. {
        2
    } else {
        1
    }
}

pub(super) fn width(
    viewport: Option<Pixels>,
    character: f32,
    numbers: bool,
    lines: usize,
    dpr: f32,
) -> f32 {
    let Some(viewport) = viewport else { return 0. };
    // Monaco reserves five digits for line numbers and 26 pixels for folding.
    let digits = if numbers {
        (lines.max(1).ilog10() + 1).max(5)
    } else {
        0
    };
    let gutter = (character * digits as f32).round() + 26.;
    let mini_character = font_scale(dpr) as f32 / dpr;
    (((viewport.as_f32() - gutter - SCROLLBAR - 2.) * mini_character
        / (character + mini_character))
        .floor()
        .max(0.)
        + GUTTER as f32)
        .min((120. * mini_character).floor())
}

#[path = "syntax_colors.rs"]
mod syntax_colors;
use syntax_colors::SyntaxColors;

type Parser = Rc<RefCell<Box<dyn InputHighlighter>>>;
struct SharedParser {
    raw: Option<Parser>,
    language: SharedString,
    brackets: brackets::Brackets,
}
impl InputHighlighter for SharedParser {
    fn language(&self) -> SharedString {
        self.language.clone()
    }
    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        folding: bool,
        w: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if let Some(raw) = &self.raw {
            raw.borrow_mut().update(edit, text, folding, w, cx);
        }
        self.brackets.update(text, edit);
    }
    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        folding: bool,
        w: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if let Some(raw) = &self.raw {
            raw.borrow_mut().update_batch(edits, folding, w, cx);
        }
        for (edit, text) in edits {
            self.brackets.update(text, Some(*edit));
        }
    }
    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let borrowed = self.raw.as_ref().map(|p| p.borrow());
        let raw = borrowed.as_deref().map(|p| p.as_ref());
        let colors = SyntaxColors::new(&self.language, self.brackets.dark(), resolver);
        let base = raw.map(|p| p.styles(range, &colors)).unwrap_or_default();
        self.brackets.styles(range, base, raw)
    }
    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        self.raw
            .as_ref()
            .map(|p| p.borrow().fold_ranges(text))
            .unwrap_or_default()
    }
    fn fold_ranges_for_edit(&self, range: Range<usize>, text: &Rope) -> Vec<FoldRange> {
        self.raw
            .as_ref()
            .map(|p| p.borrow().fold_ranges_for_edit(range, text))
            .unwrap_or_default()
    }
}
#[derive(Clone, Default)]
pub(super) struct DocumentMap(Rc<State>);
#[derive(Default)]
struct State {
    width: Cell<f32>,
    revision: Cell<usize>,
    matches: RefCell<Vec<Range<usize>>>,
    parser: RefCell<Option<Parser>>,
    image: RefCell<Option<(ImageKey, Arc<RenderImage>)>>,
    drag: Cell<Option<(f32, f64)>>,
}
#[derive(PartialEq)]
struct ImageKey {
    version: usize,
    revision: usize,
    start: usize,
    width: u32,
    height: u32,
    scale: usize,
    dark: bool,
    background: Hsla,
    foreground: Hsla,
}
#[derive(Clone, Copy)]
struct Geometry {
    start: usize,
    rows: usize,
    line: f32,
    thumb: f32,
    mini_line: f32,
    top: f32,
    travel: f32,
    scroll: f64,
    max: f64,
    height: f32,
}
impl Geometry {
    fn new(editor: &EditorState, height: f32, mini_line: f32) -> Self {
        let rows = editor.display_map().display_row_count().max(1);
        let line = editor.line_height().map_or(21., |n| n.as_f32()).max(1.);
        let max = (editor.content_height_f64() - f64::from(height)).max(0.);
        let scroll = (-editor.scroll_y_f64()).clamp(0., max);
        let thumb = (height / line * mini_line).floor().min(height);
        let travel = (height.min(rows as f32 * mini_line) - thumb).max(0.);
        let top = if max > 0. {
            (scroll / max) as f32 * travel
        } else {
            0.
        };
        let start = ((scroll / f64::from(line)) as f32 - top / mini_line)
            .floor()
            .max(0.) as usize;
        let start = start.min(rows.saturating_sub((height / mini_line).ceil() as usize));
        Self {
            start,
            rows,
            line,
            thumb,
            mini_line,
            top,
            travel,
            scroll,
            max,
            height,
        }
    }
}
impl DocumentMap {
    pub(super) fn set_matches(&self, ranges: &[Range<usize>]) {
        let mut marks = self.0.matches.borrow_mut();
        marks.clear();
        marks.extend_from_slice(ranges);
    }
    pub(super) fn invalidate(&self) {
        self.0.revision.set(self.0.revision.get().wrapping_add(1));
    }

    pub(super) fn logical_width(&self) -> f32 {
        self.0.width.get()
    }
    pub(super) fn with_parser<R>(
        &self,
        callback: impl FnOnce(Option<&dyn InputHighlighter>) -> R,
    ) -> R {
        let slot = self.0.parser.borrow();
        let guard = slot.as_ref().map(|p| p.borrow());
        callback(guard.as_deref().map(|p| p.as_ref()))
    }
    pub(super) fn highlighter_factory(
        &self,
        brackets: brackets::Brackets,
    ) -> InputHighlighterFactory {
        let slot = self.0.clone();
        let weak = Rc::downgrade(&slot);
        let factory = super::syntax::factory_with_invalidation(Rc::new(move || {
            if let Some(state) = weak.upgrade() {
                DocumentMap(state).invalidate();
            }
        }));
        Rc::new(move |language| {
            let parser = factory(language).map(|p| Rc::new(RefCell::new(p)));
            *slot.parser.borrow_mut() = parser.clone();
            slot.revision.set(slot.revision.get().wrapping_add(1));
            Some(Box::new(SharedParser {
                raw: parser,
                language: language.to_owned().into(),
                brackets: brackets.clone(),
            }) as Box<dyn InputHighlighter>)
        })
    }
    // The last painted image otherwise survives closing a file or hiding its editor.
    pub(super) fn track_visibility(&self, editor: EntityId, window: &mut Window, cx: &mut App) {
        window.use_keyed_state(("editor-minimap", editor), cx, |window, cx: &mut Context<Self>| {
            cx.on_release_in(window, |map, window, _| {
                if let Some((_, image)) = map.0.image.borrow_mut().take() {
                    let _ = window.drop_image(image);
                }
            }).detach();
            self.clone()
        });
    }

    pub(super) fn element(
        &self,
        entity: Entity<EditorState>,
        tokens: UiTokens,
        width: f32,
    ) -> impl IntoElement {
        self.0.width.set(width);
        let state = self.0.clone();
        div()
            .id("editor-minimap")
            .debug_selector(|| "editor-minimap".into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(SCROLLBAR))
            .w(px(width))
            .overflow_hidden()
            .on_hover(|_, w, _| w.refresh())
            .child(
                canvas(
                    |b, w, _| w.insert_hitbox(b, HitboxBehavior::Normal),
                    move |bounds, hitbox, w, cx| {
                        let editor = entity.read(cx);
                        let dpr = w.scale_factor();
                        let scale = font_scale(dpr);
                        let g = Geometry::new(
                            editor,
                            bounds.size.height.as_f32(),
                            2. * scale as f32 / dpr,
                        );
                        let key = ImageKey {
                            version: editor.display_map().version(),
                            revision: state.revision.get(),
                            start: g.start,
                            width: (width * dpr) as u32,
                            height: (g.height * dpr).floor() as u32,
                            scale,
                            dark: tokens.is_dark,
                            background: tokens.background,
                            foreground: tokens.foreground,
                        };
                        if key.width == 0 || key.height == 0 {
                            return;
                        }
                        let mut cached = state.image.borrow_mut();
                        if cached.as_ref().is_none_or(|(prev, _)| *prev != key) {
                            let img = render(editor, &key, state.parser.borrow().as_ref());
                            if let Some((_, old)) = cached.replace((key, Arc::new(img))) {
                                let _ = w.drop_image(old);
                            }
                        }
                        let _ = w.paint_image(
                            bounds,
                            bounds,
                            Corners::default(),
                            cached.as_ref().unwrap().1.clone(),
                            0,
                            false,
                        );
                        drop(cached);
                        markers::paint(
                            editor,
                            &state.matches.borrow(),
                            bounds,
                            g,
                            dpr,
                            tokens.is_dark,
                            w,
                        );
                        if g.max > 0. && (hitbox.is_hovered(w) || state.drag.get().is_some()) {
                            let rect = Bounds::new(
                                point(bounds.left(), bounds.top() + px(g.top)),
                                size(bounds.size.width, px(g.thumb)),
                            );
                            let color = if tokens.is_dark {
                                rgb(0x797979)
                            } else {
                                rgb(0x646464)
                            };
                            w.paint_quad(fill(
                                rect,
                                color.alpha(if state.drag.get().is_some() {
                                    0.48
                                } else {
                                    0.25
                                }),
                            ));
                        }
                        let id = hitbox.id;
                        let doc = entity.clone();
                        w.on_mouse_event(move |e: &ScrollEvent, phase, w, cx| {
                            if phase.bubble() && id.is_hovered(w) {
                                let delta = f64::from(e.delta.pixel_delta(px(g.line)).y.as_f32());
                                doc.update(cx, |doc, cx| doc.scroll_by_y_f64(delta, cx));
                                w.refresh();
                                cx.stop_propagation();
                            }
                        });

                        let doc = entity.clone();
                        let pointer = state.clone();
                        w.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                            if !phase.bubble() || e.button != MouseButton::Left || !id.is_hovered(w)
                            {
                                return;
                            }
                            cx.stop_propagation();
                            let y = (e.position.y - bounds.top()).as_f32();
                            if y >= g.top && y < g.top + g.thumb && g.travel > 0. {
                                pointer.drag.set(Some((y, g.scroll)));
                                w.capture_pointer(id);
                            } else {
                                let row =
                                    (g.start + (y / g.mini_line).floor() as usize).min(g.rows - 1);
                                let pos = (f64::from((row as f32 + 0.5) * g.line - g.height / 2.))
                                    .clamp(0., g.max);
                                doc.update(cx, |doc, cx| doc.set_scroll_y_f64(-pos, cx));
                            }
                            w.refresh();
                        });
                        let doc = entity.clone();
                        let pointer = state.clone();
                        w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                            if !phase.capture() {
                                return;
                            }
                            if let Some((initial, scroll)) = pointer.drag.get() {
                                if e.pressed_button != Some(MouseButton::Left) {
                                    return;
                                }
                                let delta = (e.position.y - bounds.top()).as_f32() - initial;
                                let pos = (scroll + f64::from(delta / g.travel.max(1.)) * g.max)
                                    .clamp(0., g.max);
                                doc.update(cx, |doc, cx| doc.set_scroll_y_f64(-pos, cx));
                                w.refresh();
                                cx.stop_propagation();
                            }
                        });
                        let pointer = state.clone();
                        w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                            if phase.capture()
                                && e.button == MouseButton::Left
                                && pointer.drag.take().is_some()
                            {
                                w.release_pointer();
                                w.refresh();
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}
pub(super) fn row_bytes(editor: &EditorState, row: usize) -> Option<Range<usize>> {
    let map = editor.display_map();
    let text = editor.text();
    if map.is_spacer_row(row) {
        return None;
    }
    let from = map.display_pos_to_buffer_pos(DisplayPoint::new(row, 0));
    let next = map.display_pos_to_buffer_pos(DisplayPoint::new(row + 1, 0));
    let base = text.line_start_offset(from.line);
    let start = base + from.col;
    let end = if row + 1 < map.display_row_count() && next.line == from.line {
        base + next.col
    } else {
        text.line_end_offset(from.line)
    };
    if end < start || end > text.len() {
        return None;
    }
    Some(start..end)
}

fn render(editor: &EditorState, key: &ImageKey, parser: Option<&Parser>) -> RenderImage {
    let bg = key.background.to_rgb();
    let background = [bg.b, bg.g, bg.r].map(|v| (v * 255.).round() as u8);
    let mut image = image::RgbaImage::from_pixel(
        key.width,
        key.height,
        image::Rgba([background[0], background[1], background[2], 255]),
    );
    let scale = key.scale;
    let glyphs: &[u8] = if scale == 2 {
        include_bytes!("../../../assets/editor-minimap/glyphs-2x.bin")
    } else {
        include_bytes!("../../../assets/editor-minimap/glyphs-1x.bin")
    };
    let map = editor.display_map();
    let text = editor.text();
    let theme = if key.dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    let language = parser.map(|p| p.borrow().language()).unwrap_or_default();
    let colors = SyntaxColors::new(&language, key.dark, theme.as_ref());
    let end = (key.start + key.height as usize / (2 * scale)).min(map.display_row_count());
    for row in key.start..end {
        let Some(range) = row_bytes(editor, row) else {
            continue;
        };
        let start = range.start;
        let end = range.end;
        // Avoid copying or tokenizing a megabyte-long line when only 120 columns fit.
        let clipped = text
            .slice(start..end)
            .chars()
            .take(key.width as usize / scale)
            .map(char::len_utf8)
            .sum::<usize>();
        let range = start..start + clipped;
        let runs = parser
            .map(|p| p.borrow().styles(&range, &colors))
            .unwrap_or_default();
        let mut ranges = runs.iter().peekable();
        let gutter = GUTTER / scale;
        let mut col = gutter;
        let mut offset = range.start;
        let mut tab_column = 0;
        for ch in text.slice(range).chars() {
            if (col + 1) * scale > key.width as usize {
                break;
            }
            while ranges.peek().is_some_and(|(r, _)| r.end <= offset) {
                ranges.next();
            }
            let ink = ranges
                .peek()
                .filter(|(r, _)| r.contains(&offset))
                .and_then(|(_, s)| s.color)
                .unwrap_or(key.foreground)
                .to_rgb();
            offset += ch.len_utf8();
            if ch == '\t' {
                let advance = 2 - tab_column % 2;
                col += advance;
                tab_column += advance;
                continue;
            }
            tab_column += ch.len_utf16();
            for &unit in ch.encode_utf16(&mut [0; 2]).iter() {
                let copies = if matches!(unit, 0x2e80..=0xd7af | 0xf900..=0xfaff | 0xff01..=0xff5e)
                {
                    2
                } else {
                    1
                };
                for _ in 0..copies {
                    if (col + 1) * scale > key.width as usize {
                        break;
                    }
                    if unit == 32 {
                        col += 1;
                        continue;
                    }
                    let index = (i32::from(unit) - 32).rem_euclid(96) as usize;
                    for sy in 0..2 * scale {
                        for sx in 0..scale {
                            let coverage = glyphs[(index * 2 * scale + sy) * scale + sx] as f32;
                            let factor =
                                (coverage * if key.dark { 0.8 } else { 50. / 60. }).floor() / 255.
                                    * ink.a;
                            let fg = [ink.b, ink.g, ink.r];
                            let mut color = [0u8; 4];
                            color[3] = 255;
                            for i in 0..3 {
                                color[i] = (background[i] as f32
                                    + (fg[i] * 255. - background[i] as f32) * factor)
                                    .round() as u8;
                            }
                            image.put_pixel(
                                (col * scale + sx) as u32,
                                ((row - key.start) * 2 * scale + sy) as u32,
                                image::Rgba(color),
                            );
                        }
                    }
                    col += 1;
                }
            }
        }
    }
    RenderImage::new(vec![image::Frame::new(image)])
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn mounted(key: &str, cx: &App) -> (f64, Range<usize>, usize, usize, Vec<u8>) {
    let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[key];
    let editor = binding.entity.read(cx);
    let cache = binding.minimap.0.image.borrow();
    let (texture, image) = cache.as_ref().expect("painted document minimap");
    (
        editor.scroll_y_f64(),
        editor.selected_range(),
        texture.start,
        texture.width as usize,
        image.as_bytes(0).unwrap().to_vec(),
    )
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn mounted_image(key: &str, cx: &App) -> Arc<RenderImage> {
    let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[key];
    binding.minimap.0.image.borrow().as_ref().unwrap().1.clone()
}
