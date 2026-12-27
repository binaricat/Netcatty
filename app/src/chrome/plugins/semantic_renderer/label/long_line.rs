//! CoreText can shape a joined emoji as separate pictograms in very long
//! input runs. Keep GPUI's original decorations but remeasure such lines
//! with bounded grapheme-aligned runs before computing break positions.
use super::*;
use std::sync::Arc;

const MAX_CHUNK: usize = 8192;

fn chunks(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for (i, cluster) in text.grapheme_indices(true) {
        if i > start && i + cluster.len() - start > MAX_CHUNK {
            ranges.push(start..i);
            start = i;
        }
    }
    ranges.push(start..text.len());
    ranges
}

pub(super) fn joined(mut line: ShapedLine, styles: &[TextRun], w: &Window) -> ShapedLine {
    if line.len() <= MAX_CHUNK
        || line.text.is_ascii()
        || !line
            .runs
            .iter()
            .any(|r| r.glyphs.first().is_some_and(|g| g.is_emoji))
    {
        return line;
    }
    let mut combined = LineLayout {
        len: line.len(),
        font_size: line.font_size,
        ascent: line.ascent,
        descent: line.descent,
        ..Default::default()
    };
    let mut styles = styles.iter().cloned().peekable();
    let mut part = Vec::new();
    for range in chunks(&line.text) {
        let mut remaining = range.len();
        part.clear();
        while remaining > 0 {
            let Some(run) = styles.peek_mut() else {
                return line;
            };
            let count = run.len.min(remaining);
            part.push(TextRun {
                len: count,
                ..run.clone()
            });
            remaining -= count;
            run.len -= count;
            if run.len == 0 {
                styles.next();
            }
        }
        let layout =
            w.text_system()
                .layout_line(&line.text[range.clone()], line.font_size, &part, None);
        for mut run in layout.runs.iter().cloned() {
            for glyph in &mut run.glyphs {
                glyph.index += range.start;
                glyph.position.x += combined.width;
            }
            combined.runs.push(run);
        }
        combined.width += layout.width;
    }
    *line = Arc::new(combined);
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;
    #[test]
    fn chunk_edges_never_divide_a_joined_or_combining_character() {
        for cluster in ["👩‍🌾", "🇨🇳", "e\u{301}"] {
            let left = "X".repeat(MAX_CHUNK - 1);
            let text = format!("{left}{cluster}Y");
            let parts = chunks(&text);
            assert_eq!(parts.len(), 2);
            assert_eq!(&text[parts[1].clone()], format!("{cluster}Y"));
        }
    }
}
