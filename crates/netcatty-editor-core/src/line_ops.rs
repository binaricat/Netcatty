//! Line operations use byte offsets like the native editor. A selection that
//! ends at column one of the next row does not include that row.
use std::ops::Range;
mod cleanup;
mod comments;
mod delete_edge;
pub use cleanup::{join_lines, trim_trailing};
pub use comments::{comment_edits, CommentMode};

pub use delete_edge::{delete_to_line_edge, LineEdge};

type Span = Range<usize>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineOperation {
    MoveUp,
    MoveDown,
    CopyUp,
    CopyDown,
}

pub struct LineEdit {
    pub range: Span,
    pub replacement: String,
    pub selections: Vec<Span>,
}

fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |pos| pos + 1)
}

fn content_end(line: &str) -> usize {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
        .len()
}

fn line_end(text: &str, offset: usize) -> usize {
    text[offset..]
        .find('\n')
        .map_or(text.len(), |pos| offset + pos + 1)
}

/// Combine overlapping selections and adjacent moves. The result is one
/// contiguous edit so that a multicursor command takes a single undo.
pub fn edit(text: &str, ranges: &[Span], op: LineOperation) -> Option<LineEdit> {
    let copy = matches!(op, LineOperation::CopyUp | LineOperation::CopyDown);
    let mut order: Vec<_> = (0..ranges.len()).collect();
    order.sort_unstable_by_key(|&index| ranges[index].start);
    let mut groups: Vec<(Span, Vec<usize>)> = Vec::new();
    for index in order {
        let range = &ranges[index];
        text.get(range.clone())?;
        let start = line_start(text, range.start);
        let end = if !range.is_empty() && text[..range.end].ends_with('\n') {
            range.end
        } else {
            line_end(text, range.end)
        };
        if let Some((span, members)) = groups.last_mut().filter(|(span, _)| {
            start < span.end || start == span.start || (!copy && start == span.end)
        }) {
            span.end = span.end.max(end);
            members.push(index);
        } else {
            groups.push((start..end, vec![index]));
        }
    }
    let mut output = String::new();
    let mut outer: Option<Span> = None;
    let mut selected = ranges.to_vec();
    for (group, members) in groups {
        let mut start = group.start;
        let mut end = group.start + content_end(&text[group.clone()]);
        let body = &text[start..end];
        let mut separator = &text[end..group.end];
        let (first, second, offset) = match op {
            LineOperation::CopyUp | LineOperation::CopyDown => {
                if separator.is_empty() {
                    separator = if text[..start].ends_with("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    };
                }
                let shift = if op == LineOperation::CopyDown {
                    body.len() + separator.len()
                } else {
                    0
                };
                (body, body, shift)
            }
            LineOperation::MoveUp if start > 0 => {
                let prev_end = content_end(&text[..start]);
                separator = &text[prev_end..start];
                start = line_start(text, prev_end);
                (body, &text[start..prev_end], 0)
            }
            LineOperation::MoveDown if !separator.is_empty() => {
                // The final row may be empty. Trim only its own terminator.
                end = group.end + content_end(&text[group.end..line_end(text, group.end)]);
                let next = &text[group.end..end];
                (next, body, next.len() + separator.len())
            }
            _ => continue,
        };
        let span = outer.get_or_insert(start..start);
        output.push_str(text.get(span.end..start)?);
        let destination = span.start + output.len() + offset;
        output.push_str(first);
        output.push_str(separator);
        output.push_str(second);
        span.end = end;
        for index in members {
            let map = |pos: usize| {
                let relative = pos - group.start;
                if relative <= body.len() {
                    destination + relative
                } else if offset == 0 && !matches!(op, LineOperation::MoveDown) {
                    destination + body.len() + separator.len()
                } else {
                    destination + body.len() + (line_end(text, end) - end)
                }
            };
            selected[index] = map(ranges[index].start)..map(ranges[index].end);
        }
    }
    Some(LineEdit {
        range: outer?,
        replacement: output,
        selections: selected,
    })
}

#[cfg(test)]
#[path = "line_ops_tests.rs"]
mod tests;

/// Monaco splits on CRLF or LF, retains the final empty line and assigns lines
/// in selection order. A lone CR inside the final segment is part of the text.
pub fn clipboard_lines(text: &str, count: usize) -> Option<Vec<&str>> {
    if count < 2 {
        return None;
    }
    let mut rest = text;
    let mut lines = Vec::with_capacity(count.min(256));
    for _ in 1..count {
        let (line, next) = rest.split_once('\n')?;
        lines.push(line.strip_suffix('\r').unwrap_or(line));
        rest = next;
    }
    if rest.contains('\n') {
        return None;
    }
    lines.push(rest);
    Some(lines)
}

/// Monaco distributes CRLF/LF lines first, then normalizes each inserted
/// string to the destination model. Existing mixed line endings stay intact.
/// Leave a plain, already compatible paste to the native input.
pub fn paste_edit(
    text: &str,
    ranges: &[Span],
    clipboard: &str,
    ending: crate::LineEnding,
) -> Option<LineEdit> {
    if let Some(lines) = clipboard_lines(clipboard, ranges.len()) {
        if !lines.iter().any(|s| s.contains('\r')) {
            return replace_each(text, ranges, &lines);
        }
        let eol = if ending == crate::LineEnding::Lf {
            "\n"
        } else {
            "\r\n"
        };
        let normalized = lines
            .iter()
            .map(|s| s.replace('\r', eol))
            .collect::<Vec<_>>();
        let parts = normalized.iter().map(String::as_str).collect::<Vec<_>>();
        return replace_each(text, ranges, &parts);
    }
    let mut bytes = clipboard.bytes();
    let mut compatible = true;
    while let Some(b) = bytes.next() {
        if (b == b'\n' && ending == crate::LineEnding::CrLf)
            || (b == b'\r' && (ending == crate::LineEnding::Lf || bytes.next() != Some(b'\n')))
        {
            compatible = false;
            break;
        }
    }
    if compatible {
        return None;
    }
    let lf = clipboard.replace("\r\n", "\n").replace('\r', "\n");
    let normalized = match ending {
        crate::LineEnding::Lf => lf,
        crate::LineEnding::CrLf => lf.replace('\n', "\r\n"),
    };
    replace_each(text, ranges, &vec![normalized.as_str(); ranges.len()])
}

pub(crate) fn replace_each(text: &str, ranges: &[Span], lines: &[&str]) -> Option<LineEdit> {
    if ranges.is_empty() || ranges.len() != lines.len() {
        return None;
    }
    let mut order: Vec<_> = (0..ranges.len()).collect();
    order.sort_unstable_by_key(|&index| ranges[index].start);
    let start = ranges[order[0]].start;
    let mut cursor = start;
    let mut replacement = String::new();
    let mut selections = vec![0..0; ranges.len()];
    for index in order {
        let range = &ranges[index];
        text.get(range.clone())?;
        replacement.push_str(text.get(cursor..range.start)?);
        replacement.push_str(lines[index]);
        cursor = range.end;
        let caret = start + replacement.len();
        selections[index] = caret..caret;
    }
    Some(LineEdit {
        range: start..cursor,
        replacement,
        selections,
    })
}

#[cfg(test)]
mod paste_tests {
    use super::*;

    #[test]
    fn normalize_insertions_after_distributing_to_cursors() {
        use crate::LineEnding::{CrLf, Lf};
        let change = paste_edit("--", &[0..1, 1..2], "ab\rc\nd", CrLf).unwrap();
        assert_eq!(change.replacement, "ab\r\ncd");
        let change = paste_edit("x\ny", &[0..1, 2..3], "a\nb\nc", CrLf).unwrap();
        assert_eq!(change.replacement, "a\r\nb\r\nc\na\r\nb\r\nc");
        assert_eq!(change.selections, [7..7, 15..15]);
        assert_eq!(
            paste_edit("", &[0..0], "a\rb\r\nc", Lf)
                .unwrap()
                .replacement,
            "a\nb\nc"
        );
        assert!(paste_edit("", &[0..0], "a\nb", Lf).is_none());
    }

    #[test]
    fn mixed_eols_preserve_order_and_empty_trailing_segment() {
        assert_eq!(clipboard_lines("a\r\nb\n", 3).unwrap(), ["a", "b", ""]);
        assert_eq!(clipboard_lines("a\r\nb\r", 2).unwrap(), ["a", "b\r"]);
        assert!(clipboard_lines("a\r\nb\r\n", 2).is_none());
        let change = paste_edit("x1,x2", &[3..4, 0..1], "甲\r\n乙", crate::LineEnding::Lf).unwrap();
        assert_eq!(change.range, 0..4);
        assert_eq!(change.replacement, "乙1,甲");
        assert_eq!(change.selections, [8..8, 3..3]);
        assert!(paste_edit("xyz", &[0..2, 1..2], "a\nb", crate::LineEnding::Lf).is_none());
    }
}

mod whole_lines;
pub use whole_lines::{whole_lines, WholeLineOperation};

/// Monaco's expandLineSelection includes the *ending* row even when the
/// selection terminates at column one. Repeated presses therefore extend it.
pub fn expand_line_selections(text: &str, ranges: &[Span]) -> Option<Vec<Span>> {
    let mut order: Vec<_> = ranges.iter().enumerate().collect();
    order.sort_unstable_by_key(|(_, span)| span.start);
    let mut groups: Vec<(usize, Span)> = Vec::new();
    for (index, range) in order {
        text.get(range.clone())?;
        if let Some((first, last)) = groups.last_mut() {
            if range.start < last.end || range.start == text.len() && last.end == text.len() {
                *first = (*first).min(index);
                if range.end >= last.end {
                    last.end = line_end(text, range.end);
                }
                continue;
            }
        }
        groups.push((
            index,
            line_start(text, range.start)..line_end(text, range.end),
        ));
    }
    groups.sort_unstable_by_key(|(index, _)| *index);
    Some(groups.into_iter().map(|(_, span)| span).collect())
}

/// Monaco inserts cursors at the logical line ends covered by each selection.
/// A partial last line uses the selection end. A final column-one is excluded.
pub fn cursors_at_line_ends(text: &str, ranges: &[Span]) -> Option<Vec<Span>> {
    let mut cursors = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for range in ranges {
        let selected = text.get(range.clone())?;
        if selected.is_empty() {
            continue;
        }
        for (offset, _) in selected.match_indices('\n') {
            let newline = range.start + offset;
            let end = newline - usize::from(text[..newline].ends_with('\r'));
            if seen.insert(end) {
                cursors.push(end..end);
            }
            // Monaco editor.multiCursorLimit default
            if cursors.len() == 10_000 {
                return Some(cursors);
            }
        }
        if !selected.ends_with('\n') && seen.insert(range.end) {
            cursors.push(range.end..range.end);
            if cursors.len() == 10_000 {
                return Some(cursors);
            }
        }
    }
    Some(cursors)
}
