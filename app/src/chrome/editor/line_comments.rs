//! Add, remove or toggle line comments in the focused code editor only.
use super::*;
use netcatty_editor_core::line_ops::comment_edits;
pub(super) use netcatty_editor_core::line_ops::CommentMode;

fn marker(language: &str) -> Option<&'static str> {
    Some(match language {
        "c" | "cpp" | "csharp" | "dart" | "fsharp" | "go" | "java" | "javascript" | "json"
        | "jsonc" | "json5" | "kotlin" | "less" | "php" | "rust" | "sass" | "scss"
        | "swift" | "typescript" => "//",
        "dockerfile" | "graphql" | "makefile" | "nginx" | "perl" | "powershell" | "python"
        | "r" | "ruby" | "shell" | "toml" | "yaml" => "#",
        "lua" | "sql" => "--",
        "ini" => "#",
        "vb" => "'",
        _ => return None,
    })
}

pub(super) fn apply(
    key: &str,
    language: &str,
    block: bool,
    mode: CommentMode,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(binding) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
    else {
        return false;
    };
    let entity = binding.entity.clone();
    let selections = binding.selections.clone();
    if !entity.focus_handle(cx).is_focused(window) {
        return false;
    }
    entity.update(cx, |state, cx| {
        if !state.is_editable() {
            return false;
        }
        let text = state.value();
        let ranges = selections.borrow().current(state.selected_range());
        let Some((outer, replacement, selected)) = batch(&text, &ranges, language, block, mode)
        else {
            return false;
        };
        let reversed = state.is_selection_reversed();
        state.set_selected_range(outer, cx);
        state.replace(replacement, window, cx);
        if selected.len() == 1 {
            state.set_selected_range_with_direction(selected[0].clone(), !block && reversed, cx);
            selections.borrow_mut().clear();
        } else {
            comment_selections::restore(state, &selected, cx);
            selections
                .borrow_mut()
                .record(&text, &state.value(), ranges, selected);
        }
        true
    })
}

use std::ops::Range;
type Span = Range<usize>;

/// One transaction covers the smallest span containing the changes, including
/// selections sharing a line. Keep the primary cursor first, in creation order.
fn batch(
    text: &str,
    ranges: &[Span],
    language: &str,
    block: bool,
    mode: CommentMode,
) -> Option<(Span, String, Vec<Span>)> {
    let fallback = !block && marker(language).is_none();
    let mut changes = Vec::new();
    for (index, range) in ranges.iter().enumerate() {
        text.get(range.clone())?;
        if block {
            let (outer, replacement, selected) =
                block_comments::edit(text, range.clone(), language)?;
            changes.push((outer, replacement, Some((index, selected))));
        } else {
            let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
            let end = if !range.is_empty() && text[..range.end].ends_with('\n') {
                range.end - 1
            } else {
                text[range.end..]
                    .find('\n')
                    .map_or(text.len(), |n| n + range.end)
            };
            let end = end - usize::from(text[start..end].ends_with('\r'));
            changes.push((start..end, String::new(), None));
        }
    }
    changes.sort_by_key(|(span, _, _)| span.start);
    if !block {
        let mut groups: Vec<Span> = vec![];
        for (span, _, _) in changes.drain(..) {
            if let Some(last) = groups.last_mut().filter(|last| last.end >= span.start) {
                last.end = last.end.max(span.end);
            } else {
                groups.push(span)
            }
        }
        for span in groups {
            // A language with only block delimiters toggles the whole line span in all three modes.
            let Some(prefix) = marker(language) else {
                for (range, value) in block_comments::line_edits(text, span, language)? {
                    changes.push((range, value, None));
                }
                continue;
            };
            comment_edits(
                &text[span.clone()],
                span.start,
                prefix,
                mode,
                |range, value| changes.push((range, value, None)),
            );
        }
    }
    let start = changes.first()?.0.start;
    let mut cursor = start;
    let mut out = String::new();
    let mut selected = ranges.to_vec();
    let mut positions = Vec::new();
    for (span, value, inner) in changes {
        if span.start < cursor {
            return None;
        }
        out.push_str(&text[cursor..span.start]);
        if let Some((index, r)) = inner {
            let left = start + out.len() + (r.start - span.start);
            selected[index] = left..left + r.len();
        }
        out.push_str(&value);
        cursor = span.end;
        positions.push((span, start + out.len()));
    }
    if !block {
        let map = |offset: usize| {
            let mut count = positions.partition_point(|(span, _)| span.start <= offset);
            // Keep the cursor before an inserted closing delimiter at the end of a row.
            if fallback && count > 0 && count % 2 == 0 && positions[count - 1].0 == (offset..offset)
            {
                count -= 1;
            }
            if count == 0 {
                return offset;
            }
            let (span, after) = &positions[count - 1];
            after + offset.saturating_sub(span.end)
        };
        for r in &mut selected {
            *r = map(r.start)..map(r.end);
        }
    }
    Some((start..cursor, out, selected))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn toggle_indented_comments_preserves_crlf_blank_lines_and_byte_offsets() {
        let text = "ab\n  猫\r\n\r\n    🐾";
        let mut doc = text.to_owned();
        let (span, value, ranges) =
            batch(&doc, &[3..text.len()], "python", false, CommentMode::Toggle).unwrap();
        doc.replace_range(span, &value);
        assert_eq!(doc, "ab\n  # 猫\r\n\r\n  #   🐾");
        assert_eq!(ranges, vec![3..doc.len()]);
        let (span, value, ranges) =
            batch(&doc, &ranges, "python", false, CommentMode::Toggle).unwrap();
        doc.replace_range(span, &value);
        assert_eq!(doc, text);
        assert_eq!(ranges, vec![3..text.len()]);
        assert_eq!(marker("swift"), Some("//"));
        assert_eq!(marker("plaintext"), None);
    }
}
