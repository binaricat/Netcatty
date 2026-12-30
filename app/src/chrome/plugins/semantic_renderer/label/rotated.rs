//! Single-line labels rotated about the text anchor. Draw only embedded
//! glyphs, on demand, without retaining bitmaps or a cache of plugin strings.
use super::*;
use std::sync::OnceLock;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

type Fonts = [Face<'static>; 2];

fn faces() -> Option<&'static Fonts> {
    static FONTS: OnceLock<Option<Fonts>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let [a, b] = crate::assets::canvas_fonts()?;
            Some([Face::parse(a, 0).ok()?, Face::parse(b, 0).ok()?])
        })
        .as_ref()
}

struct Outline {
    path: PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    offset: f32,
    sin: f32,
    cos: f32,
}

impl Outline {
    fn pos(&self, x: f32, y: f32) -> Point<Pixels> {
        let dx = self.offset + x * self.scale;
        let dy = -y * self.scale;
        self.origin
            + point(
                px(dx * self.cos - dy * self.sin),
                px(dx * self.sin + dy * self.cos),
            )
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.pos(x, y))
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.pos(x, y))
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.curve_to(self.pos(x, y), self.pos(x1, y1))
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path
            .cubic_bezier_to(self.pos(x, y), self.pos(x1, y1), self.pos(x2, y2))
    }
    fn close(&mut self) {
        self.path.close()
    }
}

// Borrow the same fallback as the other labels. Only ever cache the four
// bundled weights, never strings, glyph paths or per-view font copies.
fn mono(weight: &str) -> Option<&'static Face<'static>> {
    static MONO: [OnceLock<Option<Face<'static>>>; 4] = [const { OnceLock::new() }; 4];
    let index = match weight {
        "medium" => 1,
        "semibold" => 2,
        "bold" => 3,
        _ => 0,
    };
    MONO[index]
        .get_or_init(|| Face::parse(crate::assets::embedded_mono_font(index)?, 0).ok())
        .as_ref()
}

#[derive(Clone, Copy)]
struct Run {
    primary: &'static Face<'static>,
    fallback: &'static Face<'static>,
    size: f32,
    spacing: f32,
}

impl Run {
    fn new(p: &Value) -> Option<Self> {
        let [ui, fallback] = faces()?;
        let monospace = matches!(string(p, "variant"), "mono" | "code");
        let (primary, spacing, default_size) = if monospace {
            (
                mono(string(p, "weight"))?,
                number(p, "letterSpacingPx", 0.),
                if string(p, "variant") == "code" {
                    11.5
                } else {
                    12.
                },
            )
        } else {
            (ui, 0., 12.5)
        };
        Some(Self {
            primary,
            fallback,
            size: number(p, "fontSize", default_size),
            spacing,
        })
    }

    fn glyph(self, ch: char) -> Option<(&'static Face<'static>, GlyphId)> {
        [self.primary, self.fallback]
            .into_iter()
            .find_map(|font| font.glyph_index(ch).map(|id| (font, id)))
    }

    // Include trailing letter spacing in the aligned run, just as for
    // unrotated text. Never insert extra spacing inside a grapheme.
    fn glyphs(
        self,
        text: &str,
    ) -> impl Iterator<Item = Option<(char, &'static Face<'static>, GlyphId, f32)>> + '_ {
        text.graphemes(true).flat_map(move |cluster| {
            cluster.char_indices().map(move |(i, ch)| {
                let (font, id) = self.glyph(ch)?;
                let mut advance = f32::from(font.glyph_hor_advance(id).unwrap_or_default())
                    * self.size
                    / f32::from(font.units_per_em());
                if i + ch.len_utf8() == cluster.len() {
                    advance += self.spacing;
                }
                Some((ch, font, id, advance))
            })
        })
    }

    fn width(self, text: &str) -> Option<f32> {
        self.glyphs(text)
            .try_fold(0., |width, next| Some(width + next?.3))
    }
}

pub(super) fn content(text: &SharedString, p: &Value) -> Option<AnyElement> {
    let angle = number(p, "textRotationDeg", 0.);
    if angle == 0. || text.chars().count() > 128 || p["noWrap"] != true {
        return None;
    }
    let run = Run::new(p)?;
    let size = run.size;
    let width = run.width(text)?;
    let align = match string(p, "textAlign") {
        "center" => 0.5,
        "right" => 1.,
        _ => 0.,
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    let text = text.clone();
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let anchor = bounds.origin + point(bounds.size.width * align, px(size));
                let clip = w.content_mask().bounds;
                let ink = w.text_style().color;
                let mut offset = -width * align;
                for next in run.glyphs(&text) {
                    let Some((ch, font, id, advance)) = next else {
                        return;
                    };
                    let mut outline = Outline {
                        path: PathBuilder::fill(),
                        origin: anchor,
                        scale: size / f32::from(font.units_per_em()),
                        offset,
                        sin,
                        cos,
                    };
                    offset += advance;
                    if ch.is_whitespace()
                        || !clip.dilate(px(size * 2.)).contains(&outline.pos(0., 0.))
                    {
                        continue;
                    }
                    if font.outline_glyph(id, &mut outline).is_some() {
                        if let Ok(path) = outline.path.build() {
                            w.paint_path(path, ink)
                        }
                    }
                }
            },
        )
        .w_full()
        .h(px(size * 1.3))
        .into_any_element(),
    )
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn quarter_turns_keep_the_anchor_and_rotate_the_baseline() {
    let run = Run::new(&json!({})).unwrap();
    for ch in "b2轴".chars() {
        assert!(run.glyph(ch).is_some())
    }
    for sin in [-1., 1.] {
        let o = Outline {
            path: PathBuilder::fill(),
            origin: point(px(30.), px(60.)),
            scale: 0.5,
            offset: 0.,
            sin,
            cos: 0.,
        };
        assert_eq!(o.pos(0., 0.), o.origin);
        assert_eq!(o.pos(10., 0.), point(px(30.), px(60. + sin * 5.)));
        assert_eq!(o.pos(0., 10.), point(px(30. + sin * 5.), px(60.)));
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn rotated_mono_uses_each_bundled_weight_and_shares_fallback() {
    let ui = Run::new(&json!({"fontSize":9.5})).unwrap();
    for (weight, number) in [
        ("normal", 400),
        ("medium", 500),
        ("semibold", 600),
        ("bold", 700),
    ] {
        for variant in ["mono", "code"] {
            let props = json!({"variant":variant,"weight":weight,"fontSize":9.5,
                               "letterSpacingPx":0.285,"textRotationDeg":-35,"noWrap":true});
            let run = Run::new(&props).unwrap();
            assert_eq!(run.primary.weight().to_number(), number);
            assert!(std::ptr::eq(run.primary, Run::new(&props).unwrap().primary));
            assert!(std::ptr::eq(run.glyph('轴').unwrap().0, ui.fallback));
            assert!((run.width("TEST").unwrap() - 23.94).abs() < 0.0001);
            assert!(content(&"TEST轴".into(), &props).is_some());
        }
    }
    let same = Run::new(&json!({"fontSize":9.5,"letterSpacingPx":2,"weight":"bold"})).unwrap();
    assert!(std::ptr::eq(same.primary, ui.primary));
    assert_eq!(same.width("TEST"), ui.width("TEST"));
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn rotated_mono_requires_single_line_bounded_text_and_a_supported_glyph() {
    let mut props = json!({"variant":"mono","textRotationDeg":90,"noWrap":true});
    assert!(content(&"a".repeat(128).into(), &props).is_some());
    assert!(content(&"a".repeat(129).into(), &props).is_none());
    assert!(content(&"\u{10ffff}".into(), &props).is_none());
    props["noWrap"] = json!(false);
    assert!(content(&"A".into(), &props).is_none());
    props["noWrap"] = json!(true);
    props["textRotationDeg"] = json!(0);
    assert!(content(&"A".into(), &props).is_none());
}
