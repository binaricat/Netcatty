//! Snippet matching and local PTY erase semantics (#3622, #4549).
use super::{shell_words, ComposeSnippet, LazyLock};
use crate::autocomplete_prompt::is_program_input_prompt_text;
use regex::Regex;

pub(super) fn matches(snippet: &ComposeSnippet, needle: &str, argument: bool) -> bool {
    static SEPARATORS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"[\s\p{Pd}_/\\|.,，。;；:：!！?？()（）\[\]{}<>《》、"'~·\x60]+"#).unwrap()
    });
    let first = snippet.command.lines().next().unwrap_or_default().trim();
    let fields = [snippet.label.as_str(), first];
    if !argument {
        if fields.iter().any(|s| s.to_lowercase().contains(needle)) {
            return true;
        }
        return netcatty_domain::host_search::matches_search_query(needle, &fields);
    }
    // Do not match an option like "--ve" to "version" via the compact fallback.
    let compact = needle
        .as_bytes()
        .first()
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|_| SEPARATORS.replace_all(needle, ""));
    fields.iter().any(|field| {
        let lower = field.to_lowercase();
        lower.starts_with(needle)
            || SEPARATORS.split(&lower).any(|word| {
                word.starts_with(needle)
                    || compact.as_deref().is_some_and(|query| {
                        word.starts_with(query)
                            || netcatty_domain::pinyin::search_variants(word).is_some_and(
                                |(full, initials)| {
                                    full.starts_with(query) || initials.starts_with(needle)
                                },
                            )
                    })
            })
    })
}

/// None requests the shell's whole-line kill, including for automation scripts.
/// Search from the left so "echo Check si" removes "Check si", not just "si".
fn erase_suffix<'a>(line: &'a str, label: &str, prompt: &str) -> Option<&'a str> {
    let label = label.to_lowercase();
    let mut boundary = true;
    for (start, ch) in line.char_indices() {
        let suffix = &line[start..];
        if boundary
            && suffix.len() <= label.len().saturating_mul(4)
            && label.starts_with(&suffix.to_lowercase())
        {
            return (start != 0).then_some(suffix);
        }
        boundary = ch.is_whitespace();
    }
    let words = shell_words(line);
    let word = *words.last()?;
    (!word.is_empty() && (words.len() > 1 || is_program_input_prompt_text(prompt))).then_some(word)
}

pub(crate) fn erase_sequence(
    line: &str,
    label: &str,
    prompt: &str,
    os: &str,
    script: bool,
) -> Option<String> {
    if script {
        return None;
    }
    let suffix = erase_suffix(line, label, prompt)?;
    let erase = if crate::autocomplete_prompt::is_windows_shell_line_input(os, prompt) {
        "\x08"
    } else {
        "\x7f"
    };
    Some(erase.repeat(suffix.chars().count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_completion_erase_at_boundaries_and_program_prompts() {
        for (os, erase) in [("linux", "\x7f"), ("windows", "\x08")] {
            for (line, label, prompt, n) in [
                ("git pull CHECK si", "Check size", "$ ", 8),
                ("git pull xCheck size", "Check size", "$ ", 4),
                ("git pull Check 🚀", "Check 🚀", "$ ", 7),
                ("git pull use", "other", "$ ", 3),
                ("use", "other", "Email: ", 3),
                ("echo 'a b'", "other", "$ ", 5),
            ] {
                assert_eq!(
                    erase_sequence(line, label, prompt, os, false),
                    Some(erase.repeat(n))
                );
                assert_eq!(erase_sequence(line, label, prompt, os, true), None);
            }
            for line in ["", "Check si", "check size", "other"] {
                assert_eq!(erase_sequence(line, "Check size", "$ ", os, false), None);
            }
        }
        assert_eq!(
            erase_sequence("git pull ex", "example", "C:\\Users\\me>", "linux", false),
            Some("\x08\x08".into())
        );
    }

    #[test]
    fn snippet_completion_argument_matches_word_prefix_not_flags_or_substrings() {
        let s = ComposeSnippet {
            id: "s".into(),
            label: "My Gmail 部署服务 version".into(),
            command: "copy example\nsecret".into(),
            package: None,
        };
        for hit in ["gm", "bsfw", "bushu", "exa", "ve"] {
            assert!(matches(&s, hit, true), "{hit}");
        }
        for miss in ["mai", "--ve", "-d", "secret"] {
            assert!(!matches(&s, miss, true), "{miss}");
        }
        assert!(matches(&s, "mai", false));
    }
}
