//! Kitty uses source pixels (x/y/w/h) and offsets inside the first cell
//! (X/Y). Keep all placements on the same texture; only their clips differ.
use gpui_kit::{point, size, Bounds, Pixels, Point};

#[derive(Default)]
pub(super) struct Placement {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub offset_x: i64,
    pub offset_y: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drawing {
    // Cell-space bounds [left, top, width, height] relative to the placement.
    texture: [f32; 4],
    visible: [f32; 4],
}

impl Drawing {
    pub(crate) fn bounds(
        self,
        origin: Point<Pixels>,
        cw: Pixels,
        ch: Pixels,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let area = |[x, y, w, h]: [f32; 4]| {
            Bounds::new(
                point(origin.x + cw * x, origin.y + ch * y),
                size(cw * w, ch * h),
            )
        };
        (area(self.texture), area(self.visible))
    }
}

impl Placement {
    pub fn layout(
        &self,
        image: (usize, usize),
        cell: (f32, f32),
        columns: Option<usize>,
        rows: Option<usize>,
        limit: usize,
    ) -> Option<(usize, usize, Drawing)> {
        let (cw, ch) = (f64::from(cell.0), f64::from(cell.1));
        let (iw, ih) = (image.0 as f64, image.1 as f64);
        let (x, y) = (self.x.max(0) as f64, self.y.max(0) as f64);
        let crop = |available: f64, requested: i64| {
            if requested == 0 {
                available
            } else {
                available.min(requested as f64)
            }
        };
        let (w, h) = (crop(iw - x, self.w), crop(ih - y, self.h));
        if w <= 0. || h <= 0. {
            return None;
        }
        let cols = columns.map(|v| v as f64);
        let lines = rows.map(|v| v as f64);
        let (width, height) = match (cols, lines) {
            (None, None) => (w, h),
            (Some(c), None) => (
                (c * cw).round(),
                ((h / w * c * cw / ch).ceil() * ch).round(),
            ),
            (None, Some(r)) => (
                ((w / h * r * ch / cw).ceil() * cw).round(),
                (r * ch).round(),
            ),
            (Some(c), Some(r)) => ((c * cw).round(), (r * ch).round()),
        };
        let dx = (self.offset_x.max(0) as f64).min(cw - 1.);
        let dy = (self.offset_y.max(0) as f64).min(ch - 1.);
        // Explicit dimensions clip the shifted image. Natural dimensions
        // expand by the offset, including an extra grid cell if necessary.
        let canvas_w = if columns.is_some() {
            width
        } else {
            (width + dx).floor()
        };
        let canvas_h = if rows.is_some() {
            height
        } else {
            (height + dy).floor()
        };
        if !(width >= 1. && height >= 1. && canvas_w * canvas_h <= limit as f64) {
            return None;
        }
        let c = columns.unwrap_or_else(|| (canvas_w / cw).ceil() as usize);
        let r = rows.unwrap_or_else(|| (canvas_h / ch).ceil() as usize);
        let rect = |x: f64, y: f64, w: f64, h: f64| {
            [
                (x / cw) as f32,
                (y / ch) as f32,
                (w / cw) as f32,
                (h / ch) as f32,
            ]
        };
        let texture = rect(
            dx - x * width / w,
            dy - y * height / h,
            iw * width / w,
            ih * height / h,
        );
        let visible = rect(dx, dy, (canvas_w - dx).max(0.), (canvas_h - dy).max(0.));
        Some((c, r, Drawing { texture, visible }))
    }
}
