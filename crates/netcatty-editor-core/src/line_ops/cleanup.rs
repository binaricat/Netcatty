//! Whole-document whitespace trimming and joining selected lines.
use super::{content_end, line_end, line_start, LineEdit, Span};

/// Drop spaces and tabs only. The editor supplies the language's protected tokens.
pub fn trim_trailing(
    text: &str,
    ranges: &[Span],
    mut protected: impl FnMut(usize) -> bool,
) -> Option<LineEdit> {
    let mut selections = ranges.to_vec();
    let mut points = Vec::with_capacity(ranges.len() * 2);
    for (i, range) in ranges.iter().enumerate() {
        text.get(range.clone())?;
        points.extend([(range.start, i, true), (range.end, i, false)]);
    }
    points.sort_unstable();
    let mut points = points.into_iter().peekable();
    let mut edits = String::new();
    let mut first = None;
    let mut cursor = 0;
    let mut offset = 0;
    let mut removed = 0;
    for line in text.split_inclusive('\n') {
        let body = &line[..content_end(line)];
        let start = offset + body.trim_end_matches([' ', '\t']).len();
        let end = offset + body.len();
        offset += line.len();
        if start == end || protected(start) {
            continue;
        }
        let origin = *first.get_or_insert(start);
        edits.push_str(&text[cursor.max(origin)..start]);
        cursor = end;
        while points.peek().is_some_and(|p| p.0 <= end) {
            let (point, index, left) = points.next()?;
            let mapped = point.min(start) - removed;
            if left {
                selections[index].start = mapped;
            } else {
                selections[index].end = mapped;
            }
        }
        removed += end - start;
    }
    for (point, index, left) in points {
        if left {
            selections[index].start = point - removed;
        } else {
            selections[index].end = point - removed;
        }
    }
    selections.dedup();
    Some(LineEdit {
        range: first?..cursor,
        replacement: edits,
        selections,
    })
}

fn byte_column(line: &str, mut units: usize) -> usize {
    for (i, ch) in line.char_indices() {
        if units < ch.len_utf16() {
            return i;
        }
        units -= ch.len_utf16();
    }
    line.len()
}

pub fn join_lines(text: &str, ranges: &[Span]) -> Option<LineEdit> {
    let mut ordered = ranges.to_vec();
    for r in &ordered {
        text.get(r.clone())?;
    }
    ordered.sort_unstable_by_key(|r| (r.start, r.end));
    let mut groups: Vec<Span> = Vec::new();
    for range in ordered {
        if let Some(previous) = groups.last_mut() {
            let row = line_start(text, range.start);
            let previous_row = line_start(text, previous.end);
            if std::ops::Range::is_empty(previous) && previous_row == row {
                *previous = range;
                continue;
            }
            if row <= previous_row || std::ops::Range::is_empty(previous) && row == line_end(text, previous.end) {
                previous.end = previous.end.max(range.end);
                continue;
            }
        }
        groups.push(range);
    }
    let first = line_start(text, groups.first()?.start);
    let mut cursor = first;
    let mut replacement = String::new();
    let mut selections = Vec::with_capacity(groups.len());
    for range in groups {
        let start = line_start(text, range.start);
        let last = line_start(text, range.end);
        let first_end = line_end(text, start);
        let last_row = if start == last && text[start..first_end].ends_with('\n') {
            first_end
        } else {
            last
        };
        let end = last_row + content_end(&text[last_row..line_end(text, last_row)]);
        // Separate single-row selections can request overlapping joins. Monaco
        // rejects the whole transaction instead of dropping secondary cursors.
        if start < cursor {
            return None;
        }
        replacement.push_str(&text[cursor..start]);
        let base = first + replacement.len();
        let mut lines = text[start..end]
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l));
        let mut joined = lines.next()?.to_owned();
        let mut caret = joined.len();
        for line in lines {
            let part = line.trim_start_matches([' ', '\t']);
            if part.is_empty() {
                caret = joined.len();
                continue;
            }
            if joined.ends_with([' ', '\t']) {
                joined.truncate(
                    joined
                        .trim_end_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                        .len(),
                );
                joined.push(' ');
                caret = joined.len();
            } else {
                caret = joined.len();
                if !joined.is_empty() {
                    joined.push(' ');
                }
            }
            joined.push_str(part);
        }
        let selected = if range.is_empty() {
            caret..caret
        } else {
            let left = byte_column(&joined, text[start..range.start].encode_utf16().count());
            let right = if start == last {
                byte_column(&joined, text[start..range.end].encode_utf16().count())
            } else {
                let suffix = text.get(range.end..end)?.encode_utf16().count();
                byte_column(
                    &joined,
                    joined.encode_utf16().count().saturating_sub(suffix),
                )
            };
            left.min(right)..left.max(right)
        };
        let target = base + selected.start..base + selected.end;
        if (start..=end).contains(&ranges.first()?.start) {
            selections.insert(0, target);
        } else {
            selections.push(target);
        }
        replacement.push_str(&joined);
        cursor = end;
    }
    Some(LineEdit {
        range: first..cursor,
        replacement,
        selections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_preserves_tokens_mixed_newlines_and_clamps_partial_selections() {
        let mut text = String::from("猫🐾   \r\n  two\t \n   \r\n  abc\u{a0}   ");
        let skip = text.find("two").unwrap() + 3;
        let change = trim_trailing(&text, &[3..skip + 2], |p| p == skip).unwrap();
        text.replace_range(change.range, &change.replacement);
        assert_eq!(text, "猫🐾\r\n  two\t \n\r\n  abc\u{a0}");
        assert_eq!(&text[change.selections[0].clone()], "🐾\r\n  two\t ");
    }

    #[test]
    fn joins_follow_monaco_carets_and_selection_across_blank_lines() {
        let text = "猫🐾\r\n    two\r\n   \r\n  abc   ";
        let third = text.find("   \r").unwrap();
        let edit = join_lines(text, &[0..0, third..third]).unwrap();
        assert_eq!(edit.replacement, "猫🐾 two\r\n abc   ");
        assert_eq!(edit.selections, [7..7, 14..14]);
        let edit = join_lines(text, &[0..text.len() - 4]).unwrap();
        assert_eq!(edit.replacement, "猫🐾 two abc   ");
        assert_eq!(&edit.replacement[edit.selections[0].clone()], "猫🐾 two ab");
        let edit = join_lines("one\r\n  two\r\n3\r\n4", &[0..0, 6..6]).unwrap();
        assert_eq!(edit.replacement, "one two");
        assert_eq!(edit.selections, [0..3]);
    }
}
