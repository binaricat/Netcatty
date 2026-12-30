//! CSS normal wrapping keeps an over-wide word together. GPUI's default
//! emergency break splits it by glyph. Measure and paint the same slices.
use super::*;
use icu_segmenter::{
    options::{LineBreakOptions, LineBreakWordOption},
    LineSegmenter,
};
use std::sync::Arc;

#[cfg(target_os = "macos")]
#[path = "emoji.rs"]
mod emoji;
#[path = "tabs.rs"]
mod tabs;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wrap {
    None,
    Normal,
    Emergency,
    All,
}

#[derive(Clone, Copy)]
struct Word {
    start: usize,
    end: usize,
    left: Pixels,
    right: Pixels,
    newline: bool,
}

struct Breaks {
    words: Vec<Word>,
    tabs: tabs::Tabs,
    // Only allocated for overflow-wrap. An interior split is legal only
    // at a grapheme boundary that is also a shaped glyph boundary.
    emergency: Vec<(usize, Pixels)>,
}

impl Breaks {
    fn rows(&self, width: Option<Pixels>, mut emit: impl FnMut(Word)) -> (Pixels, usize) {
        let mut widest = px(0.);
        let mut count = 0;
        let mut finish = |row: Word| {
            widest = widest.max(row.right - row.left);
            emit(row);
            count += 1;
        };
        let mut pending: Option<Word> = None;
        let mut shift = px(0.);
        for &word in &self.words {
            if word.newline {
                finish(pending.take().unwrap_or(word));
                shift = px(0.);
                continue;
            }
            if let Some(mut row) = pending.take() {
                shift = self.tabs.shift(row, word.start, shift);
                if width.is_none_or(|w| word.right + shift - row.left <= w) {
                    row.end = word.end;
                    row.right = word.right + shift;
                    pending = Some(row);
                    continue;
                }
                finish(row);
                shift = px(0.);
            }
            let mut part = word;
            if let Some(w) = width.filter(|w| word.right - word.left > *w) {
                let first = self
                    .emergency
                    .partition_point(|(index, _)| *index <= word.start);
                let mut previous = None;
                for &(index, x) in &self.emergency[first..] {
                    if index >= word.end {
                        break;
                    }
                    if x - part.left > w {
                        if let Some((end, right)) = previous {
                            finish(Word { end, right, ..part });
                            part.start = end;
                            part.left = right;
                        }
                    }
                    previous = Some((index, x));
                }
                if let Some((end, right)) = previous.filter(|_| part.right - part.left > w) {
                    finish(Word { end, right, ..part });
                    part.start = end;
                    part.left = right;
                }
            }
            pending = Some(part);
        }
        if let Some(row) = pending {
            finish(row);
        }
        (widest, count)
    }
}

fn track(line: &mut ShapedLine, spacing: Pixels) {
    if spacing == px(0.) {
        return;
    }
    // Never modify a shared native shaping result. A combining sequence
    // (including an emoji with joiners) gets a single advance.
    let mut runs = line.runs.clone();
    let mut boundaries = line.text.grapheme_indices(true).skip(1).peekable();
    let mut shift = px(0.);
    for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
        while boundaries
            .next_if(|(index, _)| *index <= glyph.index)
            .is_some()
        {
            shift += spacing;
        }
        glyph.position.x += shift;
    }
    **line = Arc::new(LineLayout {
        font_size: line.font_size,
        ascent: line.ascent,
        descent: line.descent,
        len: line.len(),
        width: (line.width + spacing * line.text.graphemes(true).count() as f32).max(px(0.)),
        runs,
    });
}

pub(super) struct Paragraph {
    line: ShapedLine,
    words: Rc<Breaks>,
    height: Pixels,
    ellipsis: bool,
    #[cfg(target_os = "macos")]
    emoji_size: Option<Pixels>,
}

impl Paragraph {
    pub(super) fn new(
        line: ShapedLine,
        height: Pixels,
        spacing: Pixels,
        wrap: Wrap,
    ) -> Option<Self> {
        Self::build(line, height, spacing, wrap, None)
    }

    pub(super) fn preserved(
        line: ShapedLine,
        height: Pixels,
        spacing: Pixels,
        wrap: Wrap,
        source: &str,
    ) -> Option<Self> {
        Self::build(line, height, spacing, wrap, Some(source))
    }

    fn build(
        mut line: ShapedLine,
        height: Pixels,
        spacing: Pixels,
        wrap: Wrap,
        preserved: Option<&str>,
    ) -> Option<Self> {
        if line.len() != line.text.len()
            || !line
                .runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .map(|g| g.index)
                .is_sorted()
        {
            return None;
        }
        #[cfg(target_os = "macos")]
        let emoji_size = if wrap == Wrap::All || preserved.is_some() {
            emoji::fit(&mut line)
        } else {
            None
        };
        track(&mut line, spacing);
        let tabs = preserved
            .map(|s| tabs::Tabs::new(&line, s))
            .unwrap_or_default();
        // Group ordinary spaces and tabs into a single hanging sequence.
        // Keep LF for ICU so it supplies a mandatory line boundary.
        let source = preserved.map(|s| {
            if s.contains('\t') {
                std::borrow::Cow::Owned(s.replace('\t', " "))
            } else {
                std::borrow::Cow::Borrowed(s)
            }
        });
        let text = source.as_deref().unwrap_or(&line.text);
        let mut words = Vec::new();
        if wrap != Wrap::None {
            let mut glyphs = line.runs.iter().flat_map(|r| &r.glyphs).peekable();
            let mut start = 0;
            let mut left = px(0.);
            // ICU keeps a slash attached to the preceding word, even
            // across a space. Chromium allows a wrap at an ordinary space
            // before the slash. Keep NBSP and unspaced paths under ICU rules.
            let mut options = LineBreakOptions::default();
            if wrap == Wrap::All {
                options.word_option = Some(LineBreakWordOption::BreakAll);
            }
            let segmenter = LineSegmenter::new_for_non_complex_scripts(options);
            let mut clusters = text.grapheme_indices(true).peekable();
            let mut breaks = segmenter.segment_str(text).skip(1).peekable();
            let mut slashes = text.match_indices(" /").map(|(i, _)| i + 1).peekable();
            while let Some(&boundary) = breaks.peek() {
                let next = match slashes.next_if(|i| *i <= boundary) {
                    Some(i) if i < boundary => i,
                    _ => breaks.next().unwrap(),
                };
                if wrap == Wrap::All && next < line.len() {
                    // The Unicode line breaker can offer more boundaries than
                    // grapheme segmentation (e.g. emoji joined with a ZWJ).
                    while clusters.next_if(|(index, _)| *index < next).is_some() {}
                    if clusters.peek().is_none_or(|(index, _)| *index != next) {
                        continue;
                    }
                }
                let newline = preserved.is_some() && text.as_bytes()[next - 1] == b'\n';
                let body = next - usize::from(newline);
                let end = start + text[start..body].trim_end_matches(' ').len();
                while glyphs.next_if(|g| g.index < end).is_some() {}
                let right = glyphs.peek().map_or(line.width, |g| g.position.x);
                while glyphs.next_if(|g| g.index < next).is_some() {}
                // Do not cut a shaped cluster (e.g. a ligature).
                if next != line.len() && glyphs.peek().is_none_or(|g| g.index != next) {
                    continue;
                }
                // Preserved indentation occupies a line even if the
                // following word has to move to the next line. Spaces at
                // a soft wrap hang and do not create a row of their own.
                let indent = preserved.is_some()
                    && body > start
                    && (start == 0 || text.as_bytes()[start - 1] == b'\n');
                if end > start || indent {
                    words.push(Word {
                        start,
                        end,
                        left,
                        right,
                        newline: false,
                    });
                }
                if newline {
                    words.push(Word {
                        start: body,
                        end: body,
                        left: right,
                        right,
                        newline: true,
                    });
                }
                start = next;
                left = glyphs.peek().map_or(line.width, |g| g.position.x);
            }
        }
        if words.is_empty() {
            words.push(Word {
                start: 0,
                end: line.len(),
                left: px(0.),
                right: line.width,
                newline: false,
            });
        }
        let mut emergency = Vec::new();
        if wrap == Wrap::Emergency {
            let mut glyphs = line.runs.iter().flat_map(|r| &r.glyphs).peekable();
            for (index, _) in text.grapheme_indices(true).skip(1) {
                while glyphs.next_if(|g| g.index < index).is_some() {}
                if let Some(g) = glyphs.peek().filter(|g| g.index == index) {
                    emergency.push((index, g.position.x));
                }
            }
        }
        Some(Self {
            line,
            words: Rc::new(Breaks {
                words,
                emergency,
                tabs,
            }),
            height,
            ellipsis: false,
            #[cfg(target_os = "macos")]
            emoji_size,
        })
    }

    pub(super) fn with_ellipsis(mut self, enabled: bool) -> Self {
        self.ellipsis = enabled;
        self
    }

    // Native truncation trims ASCII punctuation and spaces. A CSS ellipsis
    // must instead preserve every whole cluster that fits, including those
    // characters. Only consider boundaries the font actually shaped.
    fn prefix(&self, available: Pixels) -> usize {
        let mut glyphs = self.line.runs.iter().flat_map(|run| &run.glyphs).peekable();
        let mut end = None;
        for (index, _) in self.line.text.grapheme_indices(true).skip(1) {
            while glyphs.next_if(|g| g.index < index).is_some() {}
            if let Some(g) = glyphs.peek().filter(|g| g.index == index) {
                if end.is_some() && g.position.x > available {
                    break;
                }
                end = Some(index);
            }
        }
        end.unwrap_or(self.line.len())
    }

    fn paint_ellipsis(&self, bounds: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        let style = w.text_style();
        let suffix = w.text_system().shape_line(
            "…".into(),
            self.line.font_size,
            &[style.to_run("…".len())],
            None,
        );
        let width = bounds.size.width;
        let end = self.prefix(width - suffix.width);
        // Chromium keeps at least the first shaped cluster and clips any
        // part of it or the following ellipsis outside the text box.
        if end == self.line.len() {
            let _ = self
                .line
                .paint(bounds.origin, self.height, TextAlign::Left, None, w, cx);
            return;
        }
        let prefix = self.line.cursor().take_until(end);
        let mut origin = bounds.origin;
        let spare = (width - prefix.width - suffix.width).max(px(0.));
        origin.x += match style.text_align {
            TextAlign::Left => px(0.),
            TextAlign::Center => spare / 2.,
            TextAlign::Right => spare,
        };
        let _ = prefix.paint(origin, self.height, TextAlign::Left, None, w, cx);
        origin.x += prefix.width;
        let _ = suffix.paint(origin, self.height, TextAlign::Left, None, w, cx);
    }
}

impl Element for Paragraph {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let words = self.words.clone();
        let height = self.height;
        let ellipsis = self.ellipsis;
        let id = w.request_measured_layout(Style::default(), move |known, available, window, _| {
            let width = match (known.width, available.width) {
                (Some(w), _) => Some(w),
                (None, AvailableSpace::Definite(w)) => Some(w),
                (None, AvailableSpace::MinContent) if !ellipsis => {
                    // A minimum-content query asks for the narrowest legal
                    // line, not a zero-width viewport. Break at every allowed
                    // opportunity without clipping the longest remaining word.
                    let (minimum, rows) = words.rows(Some(px(0.)), |_| {});
                    return size(minimum, window.pixel_snap(height * rows as f32));
                }
                (None, AvailableSpace::MinContent) => Some(px(0.)),
                (None, AvailableSpace::MaxContent) => None,
            };
            let (widest, count) = words.rows(width, |_| {});
            if ellipsis {
                // Match GPUI's single-line intrinsic size for labels that
                // fit. Only shorten the painted run when constrained.
                return size(
                    width.map_or(widest.ceil(), |w| w.min(widest.ceil())),
                    height,
                );
            }
            size(
                width.map_or(widest, |w| w.min(widest)),
                // GPUI rounds measured sizes up. Snap once per paragraph
                // so a column of short labels does not accumulate extra rows
                // of device pixels, without rounding each baseline.
                window.pixel_snap(height * count as f32),
            )
        });
        (id, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        if self.ellipsis && w.pixel_snap(self.line.width) > bounds.size.width {
            return self.paint_ellipsis(bounds, w, cx);
        }
        let align = w.text_style().text_align;
        let mut origin = bounds.origin;
        let mut cursor = self.line.cursor();
        let width = Some(bounds.size.width);
        let clip = w.content_mask().bounds;
        // A long log can contain thousands of rows but only a few are
        // visible. Allow overhanging glyphs one em beyond either edge.
        let first = clip.origin.y - self.height - self.line.font_size;
        let last = clip.origin.y + clip.size.height + self.line.font_size;
        let mut paint = |line: &ShapedLine, origin| {
            #[cfg(target_os = "macos")]
            if let Some(size) = self.emoji_size {
                if line
                    .runs
                    .iter()
                    .any(|r| r.glyphs.first().is_some_and(|g| g.is_emoji))
                {
                    return emoji::paint(line, size, origin, self.height, bounds.size.width, w, cx);
                }
            }
            let _ = line.paint(origin, self.height, align, width, w, cx);
        };
        self.words.rows(width, |row| {
            if origin.y < first || origin.y > last {
                origin.y += self.height;
                return;
            }
            if row.start == 0 && row.end == self.line.len() && self.words.tabs.is_empty() {
                paint(&self.line, origin);
            } else if row.end > row.start {
                cursor.take_until(row.start);
                let mut piece = cursor.take_until(row.end);
                self.words.tabs.place(row, &mut piece);
                paint(&piece, origin);
            }
            origin.y += self.height;
        });
    }
}

#[cfg(test)]
#[path = "paragraph_tests.rs"]
mod tests;
