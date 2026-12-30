//! Word candidates from the current document, independent of language servers.
use std::collections::HashSet;

pub fn word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub fn candidates(text: &str, start: usize, end: usize, manual: bool) -> Vec<String> {
    let Some(prefix) = text.get(start..end) else {
        return vec![];
    };
    if !manual && (prefix.is_empty() || text[end..].starts_with(word_char)) {
        return vec![];
    }
    let suffix = text[end..]
        .find(|c| !word_char(c))
        .unwrap_or(text.len() - end);
    let current = &text[start..end + suffix];
    let folded = prefix.to_lowercase();
    let mut seen = HashSet::new();
    let mut matches = Vec::new();
    for word in text.split(|c| !word_char(c)) {
        if word.is_empty() || word == current || word.len() > 512 || word.parse::<f64>().is_ok() {
            continue;
        }
        if !seen.insert(word) {
            continue;
        }
        if word.starts_with(prefix) || word.to_lowercase().starts_with(&folded) {
            matches.push(word);
        }
        if seen.len() >= 10_000 {
            break;
        }
    }
    matches.sort_unstable_by_key(|word| (!word.starts_with(prefix), *word));
    matches.into_iter().map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_document_excludes_current_word_numbers_and_duplicates() {
        let text = "server_name server_port server_name 324 变量名\r\nser";
        let offset = text.len();
        assert_eq!(
            candidates(text, offset - 3, offset, false),
            ["server_name", "server_port"]
        );
        assert_eq!(
            candidates(text, 0, 0, true),
            ["ser", "server_port", "变量名"]
        );
        assert!(candidates(text, 0, 2, false).is_empty());
        assert!(candidates(text, offset, offset + 1, true).is_empty());
    }

    #[test]
    fn unicode_prefix_and_case_priority() {
        let text = "abc abacus ABC Ab abc AB";
        assert_eq!(
            candidates(text, text.len() - 2, text.len(), false),
            ["ABC", "Ab", "abacus", "abc"]
        );
        let text = "猫咪 猫窝 猫";
        assert_eq!(
            candidates(text, text.len() - 3, text.len(), false),
            ["猫咪", "猫窝"]
        );
    }
}

mod multiple;
pub use multiple::{complete, mirrored_typing};
