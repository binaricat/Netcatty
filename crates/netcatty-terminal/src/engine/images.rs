//! Opt-in direct image output. Each covered cell has an otherwise empty
//! CellExtra. Weak identity follows grid moves, erases and scrollback without
//! polluting text, highlights, OSC8 links or selection with sentinel characters.
mod decode;
mod graphics;
pub(super) use graphics::Reports;
mod iip;
mod kitty;
mod placement;
mod scan;
mod sixel;
#[cfg(test)]
mod tests;

use super::*;
use alacritty_terminal::term::cell::CellExtra;
use gpui_kit::RenderImage;
use netcatty_domain::terminal_images::ImageOptions;
use scan::{Part, Protocol, Scanner};
use std::{collections::HashMap, sync::Weak};
use vte::ansi::Handler as _;

const MAX_MARKERS: usize = 65536;
const MAX_ENTRIES: usize = 256;
struct Entry {
    image: Arc<RenderImage>,
    id: Option<u32>,
    w: usize,
    h: usize,
    markers: Vec<usize>,
    earlier: Vec<usize>,
    latest_on_alternate: bool,
}

struct Marker {
    alternate: bool,
    drawing: Option<placement::Drawing>,
    tag: Weak<CellExtra>,
    image: Arc<RenderImage>,
    x: usize,
    y: usize,
    cols: usize,
    rows: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct Span {
    pub drawing: Option<placement::Drawing>,
    pub image: Arc<RenderImage>,
    pub row: usize,
    pub col: usize,
    pub x: usize,
    pub y: usize,
    pub cols: usize,
    pub rows: usize,
    pub len: usize,
}

#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<Entry>,
    markers: HashMap<usize, Marker>,
    bytes: usize,
    last_automatic_id: u32,
    alternate_generation: Option<u64>,
}

impl Cache {
    /// Only unaddressable images die with their final grid cell. Kitty
    /// uploads can be placed again by ID even after a complete screen erase.
    pub(super) fn reclaim_erased(&mut self) {
        if self.entries.is_empty() && self.markers.is_empty() {
            return;
        }
        self.markers.retain(|_, marker| marker.tag.strong_count() > 0);
        self.entries.retain_mut(|entry| {
            entry.markers.retain(|key| self.markers.contains_key(key));
            entry.earlier.retain(|key| self.markers.contains_key(key));
            if entry.id.is_none() && entry.markers.is_empty() && entry.earlier.is_empty() {
                self.bytes -= entry.w * entry.h * 4;
                return false;
            }
            if entry.markers.is_empty() {
                entry.markers = Vec::new();
            }
            if entry.earlier.is_empty() {
                entry.earlier = Vec::new();
            }
            true
        });
        if self.markers.len() < self.markers.capacity() / 4 {
            self.markers.shrink_to_fit();
        }
    }

    fn remove(&mut self, idx: usize) {
        let Some(old) = self.entries.remove(idx) else {
            return;
        };
        self.bytes -= old.w * old.h * 4;
        for key in old.markers.into_iter().chain(old.earlier) {
            self.markers.remove(&key);
        }
    }

    // xterm KittyImageStorage tracks only the most recent placement by ID.
    // Older placements stay in shared grid storage, subject to normal eviction.
    fn unlink_kitty(&mut self, idx: usize) {
        let entry = &mut self.entries[idx];
        entry.id = None;
        for key in entry.markers.drain(..) {
            self.markers.remove(&key);
        }
        if !entry.earlier.iter().any(|key| {
            self.markers
                .get(key)
                .is_some_and(|m| m.tag.strong_count() > 0)
        }) {
            self.remove(idx);
        }
    }

    // xterm wipes the alternate buffer on a real buffer change. The newest
    // placement owns the Kitty ID. Earlier primary tiles of the same image
    // must survive, as must uploads which have never been displayed.
    fn buffer_changed(&mut self, generation: u64) {
        if !self.alternate_generation.is_some_and(|old| old != generation) {
            return;
        }
        self.alternate_generation = None;
        for idx in (0..self.entries.len()).rev() {
            let entry = &mut self.entries[idx];
            if !entry.latest_on_alternate {
                continue;
            }
            entry.latest_on_alternate = false;
            entry.earlier.retain(|key| {
                if self.markers.get(key).is_some_and(|m| m.alternate) {
                    self.markers.remove(key);
                    return false;
                }
                true
            });
            self.unlink_kitty(idx);
        }
    }

    pub fn span(&self, extra: &Arc<CellExtra>, row: usize, col: usize, spans: &mut Vec<Span>) {
        let Some(mark) = self.markers.get(&(Arc::as_ptr(extra) as usize)) else {
            return;
        };
        if let Some(prev) = spans.last_mut().filter(|prev| {
            prev.row == row
                && prev.col + prev.len == col
                && prev.x + prev.len == mark.x
                && prev.y == mark.y
                && prev.drawing == mark.drawing
                && prev.cols == mark.cols
                && prev.rows == mark.rows
                && Arc::ptr_eq(&prev.image, &mark.image)
        }) {
            prev.len += 1;
        } else {
            spans.push(Span {
                drawing: mark.drawing,
                image: mark.image.clone(),
                row,
                col,
                x: mark.x,
                y: mark.y,
                cols: mark.cols,
                rows: mark.rows,
                len: 1,
            });
        }
    }

    // At the Kitty ID threshold xterm prunes pending uploads down to half
    // capacity, oldest first. Keep the shared byte and entry limits even
    // if every retained image was already displayed.
    fn reserve_image(&mut self, bytes: usize, limit: usize, kitty: bool) {
        let mut target = MAX_ENTRIES - 1;
        if kitty && self.entries.len() >= MAX_ENTRIES
            && self.entries.iter().all(|entry| entry.id.is_some())
        {
            target = MAX_ENTRIES / 2;
        }
        while self.entries.len() > target || self.bytes + bytes > limit {
            if let Some(idx) = self.entries.iter().position(|entry| {
                entry.id.is_some() && entry.markers.is_empty() && entry.earlier.is_empty()
            }) {
                self.remove(idx);
            } else {
                break;
            }
        }
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > limit {
            self.remove(0);
        }
    }

    fn apply(
        &mut self,
        req: decode::Request,
        options: ImageOptions,
        cell: (f32, f32),
        term: &mut Term<TermEventProxy>,
    ) -> &'static str {
        if req.delete {
            for idx in (0..self.entries.len()).rev() {
                if self.entries[idx].id.is_some()
                    && (req.id.is_none() || self.entries[idx].id == req.id)
                {
                    self.unlink_kitty(idx);
                }
            }
            return kitty::OK;
        }
        let entry_idx = if let Some(mut pixels) = req.pixels {
            let w = pixels.width() as usize;
            let h = pixels.height() as usize;
            let bytes = w * h * 4;
            let limit = options.cache_mb.clamp(8, 512) * 1024 * 1024;
            if bytes > limit {
                return kitty::FAILED;
            }
            // Anonymous uploads are assigned 1, 2, ... independently of
            // explicit IDs. Deletion does not reset the allocator.
            let id = req.id.or_else(|| {
                req.reply.map(|_| {
                    self.last_automatic_id = self.last_automatic_id.wrapping_add(1).max(1);
                    self.last_automatic_id
                })
            });
            if let Some(idx) = self.entries.iter().position(|e| id.is_some() && e.id == id) {
                self.unlink_kitty(idx);
            }
            self.reserve_image(bytes, limit, id.is_some());
            for p in pixels.pixels_mut() {
                p.0.swap(0, 2)
            }
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
            self.bytes += bytes;
            self.entries.push_back(Entry {
                image,
                id,
                earlier: Vec::new(),
                latest_on_alternate: false,
                w,
                h,
                markers: Vec::new(),
            });
            self.entries.len() - 1
        } else if let Some(idx) = self
            .entries
            .iter()
            .position(|e| req.id.is_some() && e.id == req.id)
        {
            idx
        } else {
            return "ENOENT:image not found";
        };
        if req.store_only {
            return kitty::OK;
        }
        let entry = &mut self.entries[entry_idx];
        let original = term.grid().cursor.point;
        let start = if req.display_mode {
            Point::new(Line(0), Column(0))
        } else {
            original
        };
        let width = term.grid().columns() - start.column.0;
        let height = term.grid().screen_lines();
        let (cols, rows, drawing) = if let Some(placement) = req.placement {
            let limit = options.megapixels.clamp(1, 64) * 1024 * 1024;
            let Some((cols, rows, drawing)) =
                placement.layout((entry.w, entry.h), cell, req.cols, req.rows, limit)
            else {
                return kitty::FAILED;
            };
            // Kitty streams tall images through scrollback. Bound the work
            // of repeated linefeeds as well as the number of marked cells.
            if rows
                .saturating_sub(height)
                .saturating_mul(term.grid().columns())
                > 16 * MAX_MARKERS
            {
                return kitty::FAILED;
            }
            (cols.clamp(1, width), rows, Some(drawing))
        } else {
            let cell = (cell.0.round() as usize, cell.1.round() as usize);
            let ratio = entry.w as f64 * cell.1 as f64 / (entry.h as f64 * cell.0 as f64);
            let cols = req
                .cols
                .unwrap_or_else(|| {
                    req.rows.map_or(entry.w.div_ceil(cell.0), |rows| {
                        (rows as f64 * ratio).ceil() as usize
                    })
                })
                .clamp(1, width);
            let rows = req
                .rows
                .unwrap_or_else(|| (cols as f64 / ratio).ceil() as usize)
                .clamp(1, height);
            (cols, rows, None)
        };
        if cols.saturating_mul(rows) > MAX_MARKERS {
            return kitty::FAILED;
        }
        if self.markers.len() + cols * rows > MAX_MARKERS {
            self.markers.retain(|_, m| m.tag.strong_count() > 0);
            for e in &mut self.entries {
                e.markers.retain(|k| self.markers.contains_key(k));
                e.earlier.retain(|k| self.markers.contains_key(k));
            }
            if self.markers.len() + cols * rows > MAX_MARKERS {
                return kitty::FAILED;
            }
        }
        let entry = &mut self.entries[entry_idx];
        entry.earlier.append(&mut entry.markers);
        entry.latest_on_alternate = term.mode().contains(TermMode::ALT_SCREEN);
        if req.display_mode {
            term.grid_mut().cursor.point = start;
        }
        let history = term.grid().history_size();
        for y in 0..rows {
            if y > 0 {
                if req.display_mode {
                    if start.line.0 as usize + y >= height {
                        break;
                    }
                    term.grid_mut().cursor.point.line = Line(start.line.0 + y as i32);
                } else {
                    term.linefeed();
                }
            }
            term.goto_col(start.column.0);
            let line = term.grid().cursor.point.line;
            for x in 0..cols {
                let col = Column(start.column.0 + x);
                term.input(' ');
                let tag = Arc::new(CellExtra::default());
                let key = Arc::as_ptr(&tag) as usize;
                self.markers.insert(
                    key,
                    Marker {
                        alternate: entry.latest_on_alternate,
                        drawing,
                        tag: Arc::downgrade(&tag),
                        image: entry.image.clone(),
                        x,
                        y,
                        cols,
                        rows,
                    },
                );
                term.grid_mut()[line][col].extra = Some(tag);
                entry.markers.push(key);
            }
        }
        if req.no_move {
            // C=1 restores after placement, subtracting the actual ybase
            // change, which can be less than the number of lines scrolled.
            let added = term.grid().history_size().saturating_sub(history);
            term.grid_mut().cursor.point.line = Line((original.line.0 - added as i32).max(0));
            term.goto_col(original.column.0);
        } else if req.sixel {
            term.goto_col(start.column.0);
        }
        kitty::OK
    }
}

#[derive(Default)]
pub(super) struct Input {
    options: ImageOptions,
    scanner: Scanner,
    decoder: decode::Decoder,
    cell: Option<(f32, f32, f32)>,
}

impl TerminalEngine {
    // xterm storageUsage counts images in shared grid storage, not Kitty
    // uploads waiting for their first placement. Include scrollback cells.
    pub(crate) fn has_inline_images(&self) -> bool {
        self.inner
            .lock()
            .images
            .markers
            .values()
            .any(|m| m.tag.strong_count() > 0)
    }

    pub(crate) fn configure_images(&self, options: ImageOptions) {
        let mut input = self.image_input.lock();
        if input.options != options {
            *input = Input {
                options,
                cell: input.cell,
                ..Default::default()
            };
            let mut inner = self.inner.lock();
            inner.screen_switch.image_reports =
                options.enabled && (options.sixel || options.kitty || options.iip);
            *inner.keyboard.graphics() = Reports::default();
            inner.images = Cache::default();
            self.dirty.store(true, Ordering::Release);
        }
    }

    pub(crate) fn image_cell_size(&self, w: f32, h: f32, scale: f32) {
        if let Some(mut input) = self.image_input.try_lock() {
            input.cell = Some((w.max(1.), h.max(1.), scale));
        }
    }

    pub(super) fn reset_images(&self) {
        let mut input = self.image_input.lock();
        *input = Input {
            options: input.options,
            cell: input.cell,
            ..Default::default()
        };
        self.inner.lock().images = Cache::default();
    }

    pub(super) fn feed_unwrapped(&self, bytes: &[u8], boundaries: &[usize]) {
        let mut guard = self.image_input.lock();
        if !guard.options.enabled {
            drop(guard);
            return self.feed_text(bytes, boundaries);
        }
        let Input {
            options,
            scanner,
            decoder,
            cell,
        } = &mut *guard;
        let (width, height, scale) = cell.unwrap_or((7., 14., 1.));
        let cell = (width.round() as usize, height.round() as usize);
        {
            let mut inner = self.inner.lock();
            if inner.screen_switch.image_reports {
                let grid = (
                    inner.term.grid().columns(),
                    inner.term.grid().screen_lines(),
                );
                inner
                    .keyboard
                    .graphics()
                    .configure(*options, (width, height), grid);
            }
        }
        let mut start = 0;
        for end in boundaries
            .iter()
            .copied()
            .chain(std::iter::once(bytes.len()))
        {
            scanner.feed(&bytes[start..end], *options, |part| match part {
                Part::Text(data) => {
                    self.feed_text(data, &[]);
                    let mut inner = self.inner.lock();
                    let generation = inner.screen_switch.generation;
                    inner.images.buffer_changed(generation);
                    if std::mem::take(&mut inner.screen_switch.grid_erased) {
                        inner.images.reclaim_erased();
                    }
                    let reports = inner.keyboard.graphics();
                    if std::mem::take(&mut reports.reset_decoder) {
                        *decoder = Default::default();
                    }
                    if std::mem::take(&mut reports.reset_storage) {
                        inner.images = Cache::default();
                    }
                }
                Part::Discard(kind) => decoder.discard(kind),
                Part::Image(kind, data) => {
                    let (size, fill, display_mode) = {
                        let mut inner = self.inner.lock();
                        if kind == Protocol::ReportCellSize {
                            if data.is_empty() {
                                inner.event_proxy.push(TerminalSideEvent::PtyWrite(format!(
                                    "\x1b]1337;ReportCellSize={height:.3};{width:.3};{scale:.3}\x1b\\"
                                )));
                            }
                            return;
                        }
                        let grid = inner.term.grid();
                        let fill = match kind {
                            Protocol::Sixel { transparent: false } => sixel::background(&inner),
                            _ => image::Rgba([0; 4]),
                        };
                        let size = (grid.columns(), grid.screen_lines());
                        let reports = inner.keyboard.graphics();
                        decoder.sixel.set_limit(reports.colors());
                        (size, fill, reports.display_mode)
                    };
                    if let Some(mut req) = decoder.decode(kind, data, *options, size, cell, fill) {
                        // Inline file images have a fixed grid footprint. Addressable
                        // Kitty images can be placed again at any size; keep those intact.
                        if matches!(kind, Protocol::Iip(_)) {
                            iip::fit_display(&mut req, (width, height), scale);
                        }
                        if req.sixel {
                            // Round the tile count, not the CSS cell size.
                            if let Some(pixels) = &req.pixels {
                                req.cols = Some((pixels.width() as f64 / f64::from(width)).ceil() as usize);
                                req.rows = Some((pixels.height() as f64 / f64::from(height)).ceil() as usize);
                            }
                            req.display_mode = display_mode;
                            req.no_move = display_mode;
                        }
                        let mut inner = self.inner.lock();
                        let reply = req.reply;
                        let status = if let Some(status) = req.status {
                            status
                        } else {
                            if inner.term.mode().contains(TermMode::ALT_SCREEN) {
                                inner.images.alternate_generation = Some(inner.screen_switch.generation);
                            }
                            let EngineInner { term, images, .. } = &mut *inner;
                            let status = images.apply(req, *options, (width,height), term);
                            self.output_revision.fetch_add(1, Ordering::Release);
                            self.dirty.store(true, Ordering::Release);
                            status
                        };
                        if let Some(response) = reply.and_then(|r| r.encode(status)) {
                            inner.event_proxy.push(TerminalSideEvent::PtyWrite(response));
                        }
                    }
                }
            });
            start = end;
        }
    }
}

#[cfg(test)]
mod graphics_tests;

#[cfg(test)]
mod kitty_tests;
