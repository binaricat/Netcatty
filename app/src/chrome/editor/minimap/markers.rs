//! Selection and search decorations sit above the glyph image, independently of its cache.
use super::*;

fn number_of_columns(ch: char) -> usize {
    if matches!(ch as u32, 0x2e80..=0xd7af | 0xf900..=0xfaff | 0xff01..=0xff5e) {
        2
    } else {
        ch.len_utf16()
    }
}

fn position(
    text: &Rope,
    row: &Range<usize>,
    offset: usize,
    width: f32,
    gutter: f32,
    char_width: f32,
) -> f32 {
    let mut column = 0;
    let mut utf16_column = 0;
    for ch in text
        .slice(row.start..offset.clamp(row.start, row.end))
        .chars()
    {
        if gutter + column as f32 * char_width >= width {
            return width;
        }
        let advance = if ch == '\t' {
            2 - utf16_column % 2
        } else {
            number_of_columns(ch)
        };
        column += advance;
        utf16_column += if ch == '\t' { advance } else { ch.len_utf16() };
    }
    (gutter + column as f32 * char_width).min(width)
}

pub(super) fn paint(
    editor: &EditorState,
    matches: &[Range<usize>],
    bounds: Bounds<Pixels>,
    layout: Geometry,
    dpr: f32,
    dark: bool,
    window: &mut Window,
) {
    let text = editor.text();
    let selected = editor.selected_range();
    let gutter = GUTTER as f32 / dpr;
    let width = bounds.size.width.as_f32();
    let end = (layout.start + (layout.height / layout.mini_line).ceil() as usize).min(layout.rows);
    let selected_color: Hsla = rgb(if dark { 0x264f78 } else { 0xadd6ff }).into();
    let match_color: Hsla = rgb(0xd18616).into();
    for row in layout.start..end {
        let Some(bytes) = row_bytes(editor, row) else {
            continue;
        };
        let has_sel = selected.start <= bytes.end && selected.end >= bytes.start;
        let first = matches.partition_point(|r| r.end < bytes.start);
        let last = first + matches[first..].partition_point(|r| r.start <= bytes.end);
        let hits = &matches[first..last];
        if !has_sel && hits.is_empty() {
            continue;
        }
        let y = bounds.top() + px((row - layout.start) as f32 * layout.mini_line);
        let mut quad = |start: f32, end: f32, color: Hsla| {
            if end > start {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left() + px(start), y),
                        size(px(end - start), px(layout.mini_line)),
                    ),
                    color,
                ));
            }
        };
        // The original paints only one full-line stripe. The selection takes priority.
        quad(
            gutter,
            width,
            if has_sel { selected_color } else { match_color }.alpha(0.5),
        );
        for hit in hits {
            quad(
                position(
                    text,
                    &bytes,
                    hit.start,
                    width,
                    gutter,
                    layout.mini_line / 2.,
                ),
                position(text, &bytes, hit.end, width, gutter, layout.mini_line / 2.),
                match_color,
            );
        }
        if has_sel && !selected.is_empty() {
            quad(
                position(
                    text,
                    &bytes,
                    selected.start,
                    width,
                    gutter,
                    layout.mini_line / 2.,
                ),
                position(
                    text,
                    &bytes,
                    selected.end,
                    width,
                    gutter,
                    layout.mini_line / 2.,
                ),
                selected_color,
            );
        }
    }
}
