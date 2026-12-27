//! Keep only styles and content fingerprints for mounted note fences.
use gpui_kit::component::{
    highlighter::{HighlightTheme, LanguageRegistry, SyntaxHighlighter},
    input::{HighlightStyleResolver, Rope},
};
use gpui_kit::HighlightStyle;
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, ops::Range};

type Spans = Vec<(Range<usize>, HighlightStyle)>;

#[derive(Default)]
pub(super) struct Cache(VecDeque<([u8; 32], Spans)>);

impl Cache {
    pub(super) fn styles(&mut self, code: &str, lang: Option<&str>, dark: bool) -> Spans {
        let Some(label) = lang.and_then(|s| s.split_whitespace().next()) else {
            return vec![];
        };
        if code.is_empty() || code.len() > 256 * 1024 || label.len() > 64 {
            return vec![];
        }
        let lower = label.to_ascii_lowercase();
        let language = match lower.as_str() {
            "text" | "plaintext" | "plain" => return vec![],
            "js" | "jsx" => "javascript",
            "ts" => "typescript",
            "sh" | "shell" | "zsh" => "bash",
            "yml" => "yaml",
            "py" => "python",
            "rs" => "rust",
            "conf" | "env" => "ini",
            "c++" => "cpp",
            "cs" | "c#" => "csharp",
            other => other,
        };
        let key: [u8; 32] = Sha256::new()
            .chain_update([dark as u8, language.len() as u8])
            .chain_update(language)
            .chain_update(code)
            .finalize()
            .into();
        if let Some((_, styles)) = self.0.iter().find(|(k, _)| *k == key) {
            return styles.clone();
        }
        let theme = if dark {
            HighlightTheme::default_dark()
        } else {
            HighlightTheme::default_light()
        };
        let styles = match language {
            "ini" => crate::chrome::editor::syntax::tokenize_ini(code)
                .into_iter()
                .filter_map(|t| Some((t.range, theme.style(t.kind.semantic_name())?)))
                .collect(),
            "nginx" => crate::chrome::editor::syntax::tokenize_nginx(code)
                .into_iter()
                .filter_map(|t| Some((t.range, theme.style(t.kind.semantic_name())?)))
                .collect(),
            name if LanguageRegistry::singleton().language(name).is_some() => {
                let mut parser = SyntaxHighlighter::new(name);
                parser.update(None, &Rope::from_str(code), None);
                parser.styles(&(0..code.len()), theme.as_ref())
            }
            _ => return vec![],
        };
        while self.0.len() >= 32
            || (!self.0.is_empty()
                && self.0.iter().map(|(_, s)| s.len()).sum::<usize>() + styles.len() > 16384)
        {
            self.0.pop_front();
        }
        if styles.len() <= 16384 {
            self.0.push_back((key, styles.clone()));
        }
        styles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn note_fence_highlights_follow_language_content_and_theme() {
        let mut cache = Cache::default();
        for (label, code) in [
            ("JS", "const n = '中文';"),
            ("rust", "let x = 2;"),
            ("sh", "echo \"hello\""),
            ("json", r#"{"key": 42}"#),
            ("python", "def test(): return 1"),
            ("ini", "[db]\nuser=root"),
            ("nginx", "server { listen 80; }"),
        ] {
            let spans = cache.styles(code, Some(label), false);
            assert!(spans.iter().any(|(_, s)| s.color.is_some()), "{label}");
            assert!(spans.iter().all(|(r, _)| code.get(r.clone()).is_some()));
            assert_ne!(spans, cache.styles(code, Some(label), true), "{label}");
        }
        assert!(cache.styles("x", None, false).is_empty());
        assert!(cache
            .styles("let x = 2;", Some("plaintext"), false)
            .is_empty());
        assert!(cache
            .styles("let x = 2;", Some("invalid-language"), true)
            .is_empty());
    }
}
