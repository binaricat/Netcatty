//! JavaScript and TypeScript services for local and remote file buffers.
//! Use the bundled grammars. Never run, import, or resolve files from a document.
pub(crate) mod format;
mod json;
pub(crate) mod semantic;
use super::*;
use gpui_kit::base::input::{
    DefinitionProvider, Diagnostic, DiagnosticSeverity, HoverProvider, InputEditsEvent, Rope,
};
use gpui_kit::component::highlighter::LanguageRegistry;
use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind};
use semantic::Analysis;
use std::{cell::Cell, ops::Range, time::Duration};

fn grammar(lang: &str) -> Option<tree_sitter::Language> {
    match lang {
        "javascript" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "html" => LanguageRegistry::singleton().language("html")?.language,
        "typescript" => {
            LanguageRegistry::singleton()
                .language("typescript")?
                .language
        }
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Services {
    language: Cell<&'static str>,
    cache: RefCell<Option<(Rope, String, Analysis)>>,
}

impl Services {
    pub(super) fn active(&self) -> bool {
        matches!(self.language.get(), "javascript" | "typescript" | "html")
    }
    fn enabled(&self) -> bool {
        self.active() || matches!(self.language.get(), "json" | "jsonc")
    }
    fn read<T: Default>(&self, text: &Rope, read: impl FnOnce(&str, &Analysis) -> T) -> T {
        if !self.active() || text.len() > 1024 * 1024 {
            return T::default();
        }
        let mut slot = self.cache.borrow_mut();
        if slot.as_ref().is_none_or(|(old, _, _)| old != text) {
            if text.len() > 128 * 1024 {
                return T::default();
            }
            let Some(language) = grammar(self.language.get()) else {
                return T::default();
            };
            let src = text.to_string();
            let a = if self.language.get() == "html" {
                Analysis::html(&src, &language)
            } else {
                Analysis::parse_with(&src, &language, true)
            };
            *slot = Some((text.clone(), src, a));
        }
        let (_, src, a) = slot.as_ref().unwrap();
        read(src, a)
    }
    pub(super) fn completions(&self, text: &Rope, at: usize) -> Vec<(String, String)> {
        self.read(text, |src, a| {
            if !a.in_code(at.saturating_sub(1)) {
                return vec![];
            }
            let word = src[..at]
                .rsplit(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$' | '.'))
                .next()
                .unwrap_or_default();
            if word.is_empty() || word.len() > 512 {
                return vec![];
            }
            a.complete(word, at)
                .into_iter()
                .take(64)
                .map(|(name, detail)| {
                    (
                        name.rsplit('.').next().unwrap_or_default().to_owned(),
                        detail,
                    )
                })
                .collect()
        })
    }
}
fn range(text: &Rope, r: Range<usize>) -> lsp_types::Range {
    lsp_types::Range::new(
        text.offset_to_position(r.start),
        text.offset_to_position(r.end),
    )
}
impl DefinitionProvider for Services {
    fn definitions(
        &self,
        text: &Rope,
        at: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<Vec<lsp_types::LocationLink>>> {
        let link = self.read(text, |src, a| {
            let (from, to, _) = a.symbol(src, at)?;
            let target = range(text, to);
            Some(lsp_types::LocationLink {
                origin_selection_range: Some(range(text, from)),
                target_uri: "inmemory:///document".parse().ok()?,
                target_range: target,
                target_selection_range: target,
            })
        });
        Task::ready(Ok(link.into_iter().collect()))
    }
}
impl HoverProvider for Services {
    fn hover(
        &self,
        text: &Rope,
        at: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        Task::ready(Ok(self.read(text, |src, a| {
            let (word, _, value) = a.symbol(src, at)?;
            Some(Hover {
                range: Some(range(text, word)),
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::PlainText,
                    value,
                }),
            })
        })))
    }
}

fn schedule(services: Rc<Services>, editor: &Entity<EditorState>, cx: &mut App) -> Task<()> {
    let text = editor.read(cx).text().clone();
    let lang = services.language.get();
    let weak = editor.downgrade();
    let delay = cx.background_executor().timer(Duration::from_millis(220));
    cx.spawn(async move |cx| {
        delay.await;
        let snapshot = text.clone();
        let data = cx
            .background_executor()
            .spawn(async move {
                if snapshot.len() > 1024 * 1024 {
                    return None;
                }
                let src = snapshot.to_string();
                if matches!(lang, "json" | "jsonc") {
                    let issue = json::check(&src, lang == "jsonc").err();
                    return Some((src, None, vec![], issue));
                }
                let language = grammar(lang)?;
                let a = if lang == "html" {
                    Analysis::html(&src, &language)
                } else {
                    Analysis::parse_with(&src, &language, true)
                };
                let warnings = a.warnings(&src);
                let issue = a
                    .syntax_error
                    .clone()
                    .map(|r| (r, "Syntax error".to_string()));
                Some((src, Some(a), warnings, issue))
            })
            .await;
        let _ = weak.update(cx, |s, cx| {
            if s.text() != &text || services.language.get() != lang {
                return;
            }
            let Some(diagnostics) = s.diagnostics_mut() else {
                return;
            };
            diagnostics.clear();
            if let Some((src, a, warnings, issue)) = data {
                let source = if lang.starts_with("json") {
                    "JSON"
                } else if lang == "typescript" {
                    "TypeScript"
                } else {
                    "JavaScript"
                };
                if let Some((r, msg)) = issue {
                    let pos = range(&text, r);
                    diagnostics.push(
                        Diagnostic::new(pos.start..pos.end, msg)
                            .with_severity(DiagnosticSeverity::Error)
                            .with_source(source),
                    );
                } else {
                    for (r, msg) in warnings {
                        let pos = range(&text, r);
                        diagnostics.push(
                            Diagnostic::new(pos.start..pos.end, msg)
                                .with_severity(DiagnosticSeverity::Warning)
                                .with_source(source),
                        );
                    }
                }
                services.cache.replace(a.map(|a| (text, src, a)));
            } else {
                services.cache.take();
            }
            cx.notify();
        });
    })
}

struct Hooks {
    check: Option<Task<()>>,
    _edits: Subscription,
    _keys: Subscription,
}

pub(super) fn bind(
    editor: &Entity<EditorState>,
    services: Rc<Services>,
    lang: &'static str,
    replaced_document: bool,
    w: &mut Window,
    cx: &mut App,
) {
    let owner = w.window_handle();
    let mut mounted = false;
    let hooks = w.use_keyed_state(("document-analysis", editor.entity_id()), cx, |_, cx| {
        mounted = true;
        let parser = services.clone();
        let edits = cx.subscribe(
            editor,
            move |hooks: &mut Hooks, editor, _: &InputEditsEvent, cx| {
                if parser.enabled() {
                    hooks.check = Some(schedule(parser.clone(), &editor, cx));
                }
            },
        );
        let weak = editor.downgrade();
        let model = services.clone();
        let keys = cx.intercept_keystrokes(move |ev, w, cx| {
            let k = &ev.keystroke;
            let m = k.modifiers;
            if w.window_handle() != owner
                || !model.enabled()
                || (!model.active() && k.key != "f")
                || m.platform
                || m.control
                || !matches!(k.key.as_str(), "f" | "f2" | "f12")
            {
                return;
            }
            let Some(editor) = weak.upgrade() else { return };
            let s = editor.read(cx);
            if !s.focus_handle(cx).is_focused(w) {
                return;
            }
            match k.key.as_str() {
                "f12" if !m.shift && !m.alt => {
                    w.dispatch_action(Box::new(gpui_kit::base::input::GoToDefinition), cx)
                }
                "f2" | "f12" if !m.alt && (k.key == "f12" || s.is_editable()) => {
                    let refs = model.read(s.text(), |src, a| a.references(src, s.cursor()));
                    if refs.is_empty() || refs.len() > 1024 {
                        return;
                    }
                    editor.update(cx, |s, cx| {
                        s.dismiss_completion_overlay(cx);
                        s.set_selected_range(refs[0].clone(), cx);
                        for r in &refs[1..] {
                            s.add_selection(r.clone(), cx);
                        }
                    });
                }
                "f" if m.alt && m.shift && s.is_editable() && s.text().len() <= 256 * 1024 => {
                    let src = s.text().to_string();
                    let lang = model.language.get();
                    let formatted = match lang {
                        "html" => None,
                        "json" | "jsonc" => json::format(&src, lang == "jsonc"),
                        _ => grammar(lang).and_then(|g| format::format_with(&src, &g)),
                    };
                    let Some(code) = formatted else {
                        return;
                    };
                    editor.update(cx, |s, cx| {
                        s.dismiss_completion_overlay(cx);
                        s.set_selected_range(0..s.text().len(), cx);
                        s.replace_text_in_range(None, &code, w, cx);
                    });
                }
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
        });
        Hooks {
            check: None,
            _edits: edits,
            _keys: keys,
        }
    });
    // File loading and reloading use set_value, which intentionally emits no InputEditsEvent.
    if services.language.replace(lang) != lang || replaced_document || mounted {
        services.cache.take();
        editor.update(cx, |s, _| {
            s.lsp_mut().hover_provider = services
                .active()
                .then(|| services.clone() as Rc<dyn HoverProvider>);
            s.lsp_mut().definition_provider = services
                .active()
                .then(|| services.clone() as Rc<dyn DefinitionProvider>);
            if let Some(d) = s.diagnostics_mut() {
                d.clear();
            }
        });
        hooks.update(cx, |hooks, cx| {
            hooks.check = services.enabled().then(|| schedule(services, editor, cx))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn document_grammar_supports_types_without_automation_globals() {
        for (lang, code) in [
            ("javascript", "function f(name=''){return name.trim()}"),
            ("typescript", "function f(name:string){return name.trim()}"),
        ] {
            let a = Analysis::parse_with(code, &grammar(lang).unwrap(), true);
            assert!(a.syntax_error.is_none());
            let at = code.find("name.trim").unwrap();
            assert_eq!(
                a.symbol(code, at).unwrap().1.start,
                code.find("name").unwrap()
            );
            assert!(a.complete("name.tr", at).contains_key("name.trim"));
            assert!(a.complete("nct.sc", at).is_empty());
        }
    }
}

#[::core::prelude::v1::test]
fn html_resolves_embedded_script_at_original_offsets() {
    let html = r#"<p>中文</p><script type="application/json">{"x":1}</script><script type="module">const url="x"; url.trim()</script><div>url</div>"#;
    let a = Analysis::html(html, &grammar("html").unwrap());
    let pos = html.find("url.trim").unwrap();
    assert_eq!(
        a.symbol(html, pos).unwrap().1.start,
        html.find("url=").unwrap()
    );
    assert!(a.in_code(pos));
    assert!(a.complete("url.tr", pos).contains_key("url.trim"));
    assert!(!a.in_code(html.find("x").unwrap()));
    assert!(!a.in_code(html.rfind("url").unwrap()));
}

#[::core::prelude::v1::test]
fn mixed_scripts_keep_original_types_offsets_and_diagnostics() {
    let src = r#"<template>中</template><script setup lang="ts">const 名: string = 'a'; 名.trim()</script><script src="remote.js">broken = ;</script><script lang="coffee">bad = ;</script><script>const x = 1;</script>"#;
    let html = grammar("html").unwrap();
    let a = Analysis::html(src, &html);
    assert!(a.syntax_error.is_none());
    let pos = src.find("名.trim").unwrap();
    assert_eq!(
        a.symbol(src, pos).unwrap().1.start,
        src.find("名:").unwrap()
    );
    assert!(!a.in_code(src.find("broken").unwrap()));
    assert!(!a.in_code(src.find("bad").unwrap()));
    let bad = src.replace("const x = 1;", "const x = ;");
    let error = Analysis::html(&bad, &html).syntax_error.unwrap();
    assert!(error.start >= bad.find("const x").unwrap());
}
