//! Monaco searches multiline text with LF separators. GPUI keeps the file's
//! original bytes, so convert only when searching across a CRLF boundary.
use std::{borrow::Cow, ops::Range};

pub(super) struct SearchText<'a> {
    pub(super) value: Cow<'a, str>,
    line_breaks: Vec<usize>,
    base: usize,
}

impl<'a> SearchText<'a> {
    pub(super) fn new(
        text: &'a str,
        scope: Option<&Range<usize>>,
        query: &str,
        regex: bool,
    ) -> Option<Self> {
        // Apply the scope before evaluating anchors and lookarounds, just as
        // Monaco does when passing a selection to the regex engine.
        let base = scope.map_or(0, |s| s.start);
        let text = match scope {
            Some(range) => text.get(range.clone())?,
            None => text,
        };
        let mut line_breaks = Vec::new();
        let mut value = Cow::Borrowed(text);
        let multiline = query.contains('\n')
            || regex && ["\\n", "\\W", "\\r"].iter().any(|esc| query.contains(esc));
        if multiline && text.contains("\r\n") {
            let mut normalized = String::with_capacity(text.len());
            let mut start = 0;
            for (index, _) in text.match_indices("\r\n") {
                normalized.push_str(&text[start..index]);
                line_breaks.push(normalized.len());
                normalized.push('\n');
                start = index + 2;
            }
            normalized.push_str(&text[start..]);
            value = Cow::Owned(normalized);
        }
        Some(Self {
            value,
            line_breaks,
            base,
        })
    }

    pub(super) fn original(&self, range: Range<usize>) -> Range<usize> {
        let offset = |n| self.base + n + self.line_breaks.partition_point(|&lf| lf < n);
        offset(range.start)..offset(range.end)
    }

    pub(super) fn logical_offset(&self, offset: usize) -> usize {
        let offset = offset - self.base;
        let mut start = 0;
        let mut end = self.line_breaks.len();
        while start < end {
            let mid = (start + end) / 2;
            if self.line_breaks[mid] + mid < offset {
                start = mid + 1;
            } else {
                end = mid;
            }
        }
        offset - start
    }
}
