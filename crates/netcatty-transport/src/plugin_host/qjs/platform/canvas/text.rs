use super::{Align, Checked, FONTS};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
use ttf_parser::{Face, OutlineBuilder};

type Pair = [Face<'static>; 2];
const MISSING: &str = "No embedded font covers this character";
pub(super) fn faces() -> Checked<Pair> {
    let &(latin, fallback) = FONTS.get().ok_or("Canvas fonts unavailable")?;
    Ok([
        Face::parse(latin, 0).map_err(|_| MISSING)?,
        Face::parse(fallback, 0).map_err(|_| MISSING)?,
    ])
}

struct Outline {
    path: PathBuilder,
    scale: f32,
    x: f32,
    y: f32,
}
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path
            .move_to(self.x + self.scale * x, self.y - self.scale * y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path
            .line_to(self.x + self.scale * x, self.y - self.scale * y);
    }
    fn quad_to(&mut self, x: f32, y: f32, x1: f32, y1: f32) {
        self.path.quad_to(
            self.x + self.scale * x,
            self.y - self.scale * y,
            self.x + self.scale * x1,
            self.y - self.scale * y1,
        );
    }
    fn curve_to(&mut self, x: f32, y: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.path.cubic_to(
            self.x + self.scale * x,
            self.y - self.scale * y,
            self.x + self.scale * x1,
            self.y - self.scale * y1,
            self.x + self.scale * x2,
            self.y - self.scale * y2,
        );
    }
    fn close(&mut self) {
        self.path.close();
    }
}

pub(super) fn draw(
    pixels: &mut Pixmap,
    fonts: &Pair,
    text: &str,
    (x, y, angle): (f32, f32, f32),
    size: f32,
    align: Align,
    paint: &Paint,
) -> Checked<()> {
    let mut run = Vec::with_capacity(text.len().min(1024));
    let mut width = 0.;
    for ch in text.chars() {
        let ch = if ch.is_ascii_whitespace() { ' ' } else { ch };
        let (font, id) = fonts
            .iter()
            .find_map(|f| f.glyph_index(ch).map(|id| (f, id)))
            .ok_or(MISSING)?;
        let scale = size / f32::from(font.units_per_em());
        let advance = scale * f32::from(font.glyph_hor_advance(id).ok_or(MISSING)?);
        run.push((ch, font, id, scale, width));
        width += advance;
    }
    let left = x - match align {
        Align::Center => width * 0.5,
        Align::Right => width,
        Align::Left => 0.,
    };
    let transform = Transform::from_rotate_at(angle, x, y);
    for (ch, font, id, scale, offset) in run {
        if ch.is_whitespace() {
            continue;
        }
        let mut outline = Outline {
            path: PathBuilder::new(),
            scale,
            x: left + offset,
            y,
        };
        font.outline_glyph(id, &mut outline).ok_or(MISSING)?;
        let glyph = outline.path.finish().ok_or(MISSING)?;
        pixels.fill_path(&glyph, paint, FillRule::Winding, transform, None);
    }
    Ok(())
}
