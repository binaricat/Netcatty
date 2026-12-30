//! Monaco SnippetSession applies the primary prefix length at every caret,
//! keeping nonmatching prefixes intact. All offsets here are UTF-8 bytes.
use crate::line_ops::{replace_each, LineEdit};
use std::ops::Range;
type Span = Range<usize>;

pub fn complete(text: &str, ranges: &[Span], cursor: usize, label: &str) -> Option<LineEdit> {
    let primary = ranges.first()?;
    if ranges.len() < 2 || (cursor != primary.start && cursor != primary.end) {
        return None;
    }
    let prefix = text
        .get(..cursor)?
        .rsplit(|ch| !super::word_char(ch))
        .next()?;
    let mut edits = Vec::with_capacity(ranges.len());
    for (index, range) in ranges.iter().enumerate() {
        text.get(range.clone())?;
        let pos = if index == 0 { cursor } else { range.end };
        let from = pos
            .checked_sub(prefix.len())
            .filter(|&start| text.get(start..pos) == Some(prefix));
        let start = if prefix.is_empty() {
            range.start
        } else {
            from.unwrap_or(range.start)
        };
        edits.push(start..range.end);
    }
    replace_each(text, &edits, &vec![label; ranges.len()])
}

/// The native editor only reports the primary cursor after typing. Keep the
/// sibling positions only if the entire resulting document matches a single
/// identical insertion at each known selection.
pub fn mirrored_typing(old: &str, new: &str, ranges: &[Span], active: &Span) -> Option<Vec<Span>> {
    if ranges.len() < 2 || !active.is_empty() || old == new {
        return None;
    }
    let replaced = ranges
        .iter()
        .try_fold(0usize, |n, r| n.checked_add(old.get(r.clone())?.len()))?;
    let bytes = new.len().checked_sub(old.len().checked_sub(replaced)?)?;
    if bytes == 0 || bytes % ranges.len() != 0 {
        return None;
    }
    let word = new.get(active.end.checked_sub(bytes / ranges.len())?..active.end)?;
    if !word.chars().all(super::word_char) {
        return None;
    }
    let result = replace_each(old, ranges, &vec![word; ranges.len()])?;
    let left = result.range.start;
    let right = left + result.replacement.len();
    if result.selections.first() != Some(active)
        || old.get(..left) != new.get(..left)
        || new.get(left..right) != Some(&result.replacement)
        || new.get(right..) != old.get(result.range.end..)
    {
        return None;
    }
    Some(result.selections)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_prefixes_differ_from_unrelated_words() {
        let plan = complete("猫 伍 猫", &[11..11, 3..3, 7..7], 11, "猫咪").unwrap();
        assert_eq!(plan.replacement, "猫咪 伍猫咪 猫咪");
        assert_eq!(plan.selections, [23..23, 6..6, 16..16]);
        assert!(complete("aaa", &[2..2, 3..3], 2, "aaaa").is_none());
    }
    #[test]
    fn mirrored_typing_requires_byte_exact_match() {
        let ranges = [4..5, 0..1];
        assert_eq!(
            mirrored_typing("a---a", "文---文", &ranges, &(9..9)).unwrap(),
            [9..9, 3..3]
        );
        for changed in ["文---字", "文-- 文", "a---文", "文---文z"] {
            assert!(mirrored_typing("a---a", changed, &ranges, &(9..9)).is_none())
        }
    }
}
