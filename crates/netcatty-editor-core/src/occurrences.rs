//! Literal word selection for the file editor, in UTF-8 byte offsets.
use std::ops::Range;

pub fn word_separator(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n') || r##"`~!@#$%^&*()-=+[{]}\|;:'",.<>/?"##.contains(c)
}

pub fn word_at_caret(text: &str, offset: usize) -> Range<usize> {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let mut selected = offset..offset;
    for ch in text[..selected.start]
        .chars()
        .rev()
        .take_while(|&c| !word_separator(c))
    {
        selected.start -= ch.len_utf8();
    }
    for ch in text[selected.end..]
        .chars()
        .take_while(|&c| !word_separator(c))
    {
        selected.end += ch.len_utf8();
    }
    selected
}

/// With mixed selections, Cmd+D expands each caret independently and keeps
/// nonempty spans intact. Identical nonempty selections continue the search.
pub fn expand_mixed(
    text: &str,
    ranges: &[Range<usize>],
    match_case: bool,
) -> Option<Vec<Range<usize>>> {
    if ranges.len() < 2 {
        return None;
    }
    let first = text.get(ranges[0].clone())?;
    let folded = (!match_case).then(|| first.to_lowercase());
    if !first.is_empty()
        && ranges.iter().skip(1).all(|r| {
            text.get(r.clone()).is_some_and(|s| {
                s == first || folded.as_ref().is_some_and(|f| s.to_lowercase() == *f)
            })
        })
    {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let mut next = Vec::new();
    for range in ranges {
        text.get(range.clone())?;
        let hit = if range.is_empty() {
            word_at_caret(text, range.start)
        } else {
            range.clone()
        };
        if seen.insert(hit.clone()) {
            next.push(hit);
        }
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_cursors_preserve_existing_ranges_and_blank_rows() {
        let text = "猫 cat Cat\r\n\r\nriver";
        assert_eq!(
            expand_mixed(text, &[15..15, 0..0, 3..3, 4..7, 13..13], true).unwrap(),
            vec![15..20, 0..3, 4..7, 13..13]
        );
        assert_eq!(expand_mixed(text, &[4..7, 8..11], false), None);
        assert_eq!(
            expand_mixed(text, &[4..7, 8..11], true).unwrap(),
            vec![4..7, 8..11]
        );
    }
}
