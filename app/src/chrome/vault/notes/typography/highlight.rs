//! Share bounded highlighting results across notes in one window. Never retain source in the cache.
use gpui_kit::component::{
    highlighter::{HighlightTheme, LanguageRegistry, SyntaxHighlighter},
    input::{HighlightStyleResolver, Rope},
};
use gpui_kit::{App, HighlightStyle, Window};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::{collections::VecDeque, ops::Range};

type Spans = Vec<(Range<usize>, HighlightStyle)>;

type Key = [u8; 32];
type SharedCache = Arc<Mutex<Cache>>;

#[derive(Default)]
pub(super) struct Cache {
    ready: VecDeque<(Key, Spans)>,
    pending: std::collections::HashSet<Key>,
}

pub(super) struct Job {
    key: Key,
    language: String,
    code: String,
    dark: bool,
}

impl Cache {
    pub(super) fn for_window(window: &Window, cx: &mut App) -> SharedCache {
        crate::ui_bridge::WindowState::<SharedCache>::get_mut(
            window.window_handle().window_id(),
            cx,
        )
        .clone()
    }

    #[cfg(test)]
    fn styles(&mut self, code: &str, lang: Option<&str>, dark: bool) -> Spans {
        self.lookup(code, lang, dark, None)
    }

    pub(super) fn lookup(
        &mut self,
        code: &str,
        lang: Option<&str>,
        dark: bool,
        batch: Option<&mut Vec<Job>>,
    ) -> Spans {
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
        if let Some((_, styles)) = self.ready.iter().find(|(k, _)| *k == key) {
            return styles.clone();
        }
        if self.pending.contains(&key) {
            return vec![];
        }
        if let Some(batch) = batch.filter(|_| self.pending.len() < 32) {
            self.pending.insert(key);
            batch.push(Job {
                key,
                language: language.into(),
                code: code.into(),
                dark,
            });
            return vec![];
        }
        let styles = Self::compute(code, language, dark);
        self.store(key, &styles);
        styles
    }

    fn compute(code: &str, language: &str, dark: bool) -> Spans {
        let theme = if dark {
            HighlightTheme::default_dark()
        } else {
            HighlightTheme::default_light()
        };
        match language {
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
            _ => vec![],
        }
    }

    fn store(&mut self, key: Key, styles: &Spans) {
        self.pending.remove(&key);
        while self.ready.len() >= 32
            || (!self.ready.is_empty()
                && self.ready.iter().map(|(_, s)| s.len()).sum::<usize>() + styles.len() > 16384)
        {
            self.ready.pop_front();
        }
        if styles.len() <= 16384 {
            self.ready.push_back((key, styles.clone()));
        }
    }

    pub(super) fn finish_batch(
        cache: SharedCache,
        jobs: Vec<Job>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if jobs.is_empty() {
            return;
        }
        // Parsing language queries can take hundreds of milliseconds. No lock is
        // held while parsing, and completion never writes to the active document.
        let task = cx.background_executor().spawn(async move {
            for job in jobs {
                let styles = Self::compute(&job.code, &job.language, job.dark);
                cache.lock().unwrap().store(job.key, &styles);
            }
        });
        window
            .spawn(cx, async move |cx| {
                task.await;
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reading_defers_each_fence_once_and_reuses_only_matching_styles() {
        let mut cache = Cache::default();
        let mut batch = vec![];
        let code = "let a = 42;";
        for lang in ["Rust", "rs"] {
            assert!(
                cache
                    .lookup(code, Some(lang), false, Some(&mut batch))
                    .is_empty()
            );
        }
        assert_eq!(batch.len(), 1);
        let job = batch.pop().unwrap();
        let styles = Cache::compute(&job.code, &job.language, job.dark);
        assert!(!styles.is_empty());
        cache.store(job.key, &styles);
        assert_eq!(
            cache.lookup(code, Some("rust"), false, Some(&mut batch)),
            styles
        );
        assert!(batch.is_empty());
        cache.lookup(code, Some("rust"), true, Some(&mut batch));
        cache.lookup("let a = 12;", Some("rust"), false, Some(&mut batch));
        assert_eq!(batch.len(), 2);
    }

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
        assert!(
            cache
                .styles("let x = 2;", Some("plaintext"), false)
                .is_empty()
        );
        assert!(
            cache
                .styles("let x = 2;", Some("invalid-language"), true)
                .is_empty()
        );
    }
}
