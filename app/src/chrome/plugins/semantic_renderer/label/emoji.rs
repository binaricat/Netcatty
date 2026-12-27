//! CoreText enlarges Apple Color Emoji in small text (e.g. a 21px
//! advance at 15px). Use the browser's advance for character wrapping,
//! fitting the bitmap independently of the surrounding text's baseline.
use super::*;

pub(super) fn fit(line: &mut ShapedLine) -> Option<Pixels> {
    if line.text.is_ascii() {
        return None;
    }
    let size = line.font_size;
    let target = size.max((size + px(12.)) / 2.);
    let mut glyphs = line.runs.iter().flat_map(|r| &r.glyphs).peekable();
    let first = glyphs.find(|g| g.is_emoji)?;
    let advance = glyphs.peek().map_or(line.width, |g| g.position.x) - first.position.x;
    if advance <= target {
        return None;
    }
    let mut runs = line.runs.clone();
    let mut shift = px(0.);
    let mut glyphs = runs.iter_mut().flat_map(|r| &mut r.glyphs).peekable();
    while let Some(glyph) = glyphs.next() {
        let x = glyph.position.x;
        glyph.position.x -= shift;
        if glyph.is_emoji {
            let end = glyphs.peek().map_or(line.width, |g| g.position.x);
            shift += (end - x - target).max(px(0.));
        }
    }
    **line = Arc::new(LineLayout {
        font_size: size,
        ascent: line.ascent,
        descent: line.descent,
        len: line.len(),
        width: line.width - shift,
        runs,
    });
    Some(size * (target / advance))
}

// GPUI accepts one point size per painted line. Split only the rows
// that contain a color glyph, preserving their decorations and origin.
pub(super) fn paint(
    line: &ShapedLine,
    size: Pixels,
    mut origin: Point<Pixels>,
    height: Pixels,
    width: Pixels,
    w: &mut Window,
    cx: &mut App,
) {
    let spare = width - line.width;
    origin.x += match w.text_style().text_align {
        TextAlign::Left => px(0.),
        TextAlign::Center => spare / 2.,
        TextAlign::Right => spare,
    };
    let mut cursor = line.cursor();
    let mut runs = line.runs.iter().filter(|r| !r.glyphs.is_empty()).peekable();
    while let Some(run) = runs.next() {
        let end = runs.peek().map_or(line.len(), |r| r.glyphs[0].index);
        let mut part = cursor.take_until(end);
        if run.glyphs[0].is_emoji {
            if let Some(layout) = Arc::get_mut(&mut *part) {
                // The bundled mono face has a taller baseline than
                // system UI text. Scale the vertical metrics of its
                // color fallback with the bitmap inside the line box.
                if w.text_style().font_family.as_ref() == crate::theme::MONO_FONT_FAMILY {
                    let scale = size / layout.font_size;
                    layout.ascent = layout.ascent * scale;
                    layout.descent = layout.descent * scale;
                }
                layout.font_size = size;
            }
        }
        let _ = part.paint(origin, height, TextAlign::Left, None, w, cx);
        origin.x += part.width;
    }
}
