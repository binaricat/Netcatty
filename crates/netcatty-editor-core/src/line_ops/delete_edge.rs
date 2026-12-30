//! Monaco deleteAllLeft and deleteAllRight operate on logical lines.
use super::{content_end, line_end, line_start, LineEdit, Span};

#[derive(Clone, Copy)]
pub enum LineEdge {
    Start,
    End,
}

fn deletion(text: &str, range: &Span, edge: LineEdge) -> Option<Span> {
    text.get(range.clone())?;
    for point in [range.start, range.end] {
        if text[..point].ends_with('\r') && text[point..].starts_with('\n') {
            return None;
        }
    }
    let at = range.start;
    Some(match edge {
        LineEdge::Start => {
            let start = line_start(text, at);
            if range.is_empty() && at == start {
                content_end(&text[..at])..at
            } else {
                start..range.end
            }
        }
        // Unlike deleteAllLeft, deleteAllRight never extends a nonempty selection.
        LineEdge::End if !range.is_empty() => range.clone(),
        LineEdge::End => {
            let end = line_end(text, at);
            let body = content_end(&text[at..end]);
            at..if body == 0 { end } else { at + body }
        }
    })
}

/// Merge touching ranges, preserving the primary caret and a single undo step.
pub fn delete_to_line_edge(text: &str, ranges: &[Span], edge: LineEdge) -> Option<LineEdit> {
    let mut removals = ranges
        .iter()
        .map(|r| deletion(text, r, edge))
        .collect::<Option<Vec<_>>>()?;
    let primary = removals.first()?.start;
    removals.sort_unstable_by_key(|r| r.start);
    let first = removals.first()?.start;
    let mut end = first;
    let mut replacement = String::new();
    let mut selections = Vec::new();
    let mut main = 0;
    for range in removals {
        if selections.is_empty() || range.start > end {
            replacement.push_str(&text[end..range.start]);
            let at = first + replacement.len();
            selections.push(at..at);
        }
        if range.start == primary {
            main = selections.len() - 1;
        }
        end = end.max(range.end);
    }
    selections[..=main].rotate_right(1);
    (first < end).then_some(LineEdit {
        range: first..end,
        replacement,
        selections,
    })
}

#[cfg(test)]
mod tests {
    use super::{delete_to_line_edge as delete, LineEdge::*};

    #[test]
    fn cross_line_selection_extends_only_to_the_left() {
        let text = "猫abc\r\n  two";
        let selected = std::iter::once(3..10).collect::<Vec<_>>();
        assert_eq!(delete(text, &selected, Start).unwrap().range, 0..10);
        assert_eq!(delete(text, &selected, End).unwrap().range, 3..10);
        assert!(delete(text, &[1..1, 3..3], End).is_none());
        assert!(delete(text, &[7..7, 3..3], Start).is_none());
    }

    #[test]
    fn overlapping_prefixes_merge_and_keep_primary_first() {
        let edit = delete("abcde\r\n猫🐾", &[10..10, 1..1, 3..4], Start).unwrap();
        assert_eq!(edit.range, 0..10);
        assert_eq!(edit.replacement, "e\r\n");
        assert_eq!(edit.selections, vec![3..3, 0..0]);
    }

    #[test]
    fn adjacent_newlines_are_indivisible() {
        let text = "猫\r\n\r\n🐾";
        for (edge, ranges) in [(Start, [5..5, 7..7]), (End, [3..3, 5..5])] {
            let edit = delete(text, &ranges, edge).unwrap();
            assert_eq!(edit.range, 3..7);
            assert_eq!(edit.selections, vec![3..3]);
        }
    }
}
