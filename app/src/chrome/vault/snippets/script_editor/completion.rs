//! Local completions for the JavaScript script editor. No language server or script execution.
use gpui_kit::{
    base::input::{
        highlight_contains, CompletionProvider, EditorState, Enter, InputEditsEvent, MoveDown,
        MoveUp, Rope, RopeExt,
    },
    *,
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, Documentation, TextEdit,
};
use netcatty_domain::script_completion::{suggestions, Suggestion};
use std::{cell::RefCell, ops::Range, rc::Rc};

#[derive(Default)]
struct Provider {
    services: Rc<super::language::Services>,
    offered: RefCell<Option<(usize, Vec<Suggestion>)>>,
}

impl CompletionProvider for Provider {
    fn is_completion_trigger(&self, _: usize, value: &str, _: &mut App) -> bool {
        value.len() == 1 && (value == "." || value.as_bytes()[0].is_ascii_alphabetic())
    }

    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let end = text.offset_to_position(offset);
        let start = text.line_start_offset(end.line as usize);
        let prefix = text.slice(start..offset).to_string();
        if offset > 0 && self.services.with(text, |_, a| !a.in_code(offset - 1)) {
            self.offered.borrow_mut().take();
            return Task::ready(Ok(CompletionResponse::Array(vec![])));
        }
        let entries = suggestions(
            &prefix,
            trigger.trigger_kind == CompletionTriggerKind::INVOKED,
        );
        let mut items: Vec<CompletionItem> = entries
            .iter()
            .map(|entry| {
                let start = text.offset_to_position(offset - entry.replace_len);
                CompletionItem {
                    label: entry.method.label.into(),
                    detail: Some(entry.method.detail.into()),
                    documentation: Some(Documentation::String(entry.method.documentation.into())),
                    kind: Some(CompletionItemKind::METHOD),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                        lsp_types::Range::new(start, end),
                        entry.code.clone(),
                    ))),
                    ..Default::default()
                }
            })
            .collect();
        let word = prefix
            .rsplit(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '_' | '$' | '.'))
            .next()
            .unwrap_or_default();
        if !word.is_empty()
            && (word.contains('.')
                || trigger.trigger_kind == CompletionTriggerKind::INVOKED
                || word.chars().count() >= 2)
        {
            let start = text.offset_to_position(offset - word.len());
            let mut names = self.services.with(text, |_, a| a.complete(word, offset));
            if word.contains('.') || trigger.trigger_kind == CompletionTriggerKind::INVOKED {
                for label in netcatty_domain::script_completion::javascript_names("", word) {
                    names.entry(label).or_default();
                }
            }
            for (label, detail) in names.into_iter().take(64) {
                if entries.iter().any(|e| e.method.label == label) {
                    continue;
                }
                items.push(CompletionItem {
                    kind: Some(if label.contains('.') {
                        CompletionItemKind::PROPERTY
                    } else {
                        CompletionItemKind::VARIABLE
                    }),
                    detail: (!detail.is_empty()).then_some(detail),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                        lsp_types::Range::new(start, end),
                        label.clone(),
                    ))),
                    label,
                    ..Default::default()
                });
            }
        }
        *self.offered.borrow_mut() = (!entries.is_empty()).then_some((offset, entries));
        Task::ready(Ok(CompletionResponse::Array(items)))
    }
}

#[derive(Default)]
struct Fields {
    groups: Vec<Vec<Range<usize>>>,
    current: usize,
    end: usize,
}

impl Fields {
    fn inserted(
        &mut self,
        start: usize,
        mut item: Suggestion,
        editor: &Entity<EditorState>,
        cx: &mut App,
    ) {
        for range in item.parameters.iter_mut().flatten() {
            range.start += start;
            range.end += start;
        }
        self.current = 0;
        self.end = start + item.code.len();
        self.groups = item.parameters;
        if !self.groups.is_empty() {
            self.select(editor, cx);
        }
    }

    fn select(&self, editor: &Entity<EditorState>, cx: &mut App) {
        let group = &self.groups[self.current];
        editor.update(cx, |s, cx| {
            s.set_selected_range(group[0].clone(), cx);
            for extra in &group[1..] {
                s.add_selection(extra.clone(), cx);
            }
        });
    }

    fn adjust(&mut self, from: usize, old_end: usize, new_end: usize) {
        if self.groups.is_empty() {
            return;
        }
        if !self.groups[self.current]
            .iter()
            .any(|r| r.start <= from && old_end <= r.end)
        {
            self.groups.clear();
            return;
        }
        let shift = |n: usize| n - old_end + new_end;
        for range in self.groups.iter_mut().flatten() {
            if range.start > from {
                range.start = shift(range.start);
            }
            if range.end >= old_end {
                range.end = shift(range.end);
            }
        }
        self.end = shift(self.end);
    }

    fn step(&mut self, back: bool, editor: &Entity<EditorState>, cx: &mut App) -> bool {
        let cursor = editor.read(cx).cursor();
        if self.groups.is_empty() {
            return false;
        }
        if !self.groups[self.current]
            .iter()
            .any(|r| r.start <= cursor && cursor <= r.end)
        {
            self.groups.clear();
            return false;
        }
        if back {
            self.current = self.current.saturating_sub(1);
        } else {
            self.current += 1;
        }
        if self.current == self.groups.len() {
            self.groups.clear();
            editor.update(cx, |s, cx| s.set_selected_range(self.end..self.end, cx));
        } else {
            self.select(editor, cx);
        }
        true
    }
}

pub(super) fn install(
    editor: &Entity<EditorState>,
    w: &mut Window,
    cx: &mut App,
) -> Rc<super::language::Services> {
    let owner = w.window_handle();
    let state = w.use_keyed_state(("script-api", editor.entity_id()), cx, |_, cx| {
        let provider = Rc::new(Provider::default());
        let services = provider.services.clone();
        let cache = services.clone();
        editor.update(cx, |s, _| {
            s.lsp_mut().hover_provider = Some(provider.services.clone());
            s.lsp_mut().definition_provider = Some(provider.services.clone());
            s.lsp_mut().completion_provider = Some(provider.clone());
            s.lsp_mut()
                .set_completion_highlighter(Rc::new(highlight_contains));
        });
        let fields = Rc::new(RefCell::new(Fields::default()));
        let changes = fields.clone();
        let edits = cx.subscribe(editor, move |_, editor, event: &InputEditsEvent, cx| {
            let mut fields = changes.borrow_mut();
            for (edit, text) in event.edits() {
                let from = edit.start_byte;
                let to = edit.new_end_byte;
                // Keyboard and mouse acceptance both produce the same replacement.
                let accepted = provider
                    .offered
                    .borrow_mut()
                    .take_if(|(offset, _)| *offset == edit.old_end_byte)
                    .and_then(|(offset, entries)| {
                        entries.into_iter().find(|item| {
                            from + item.replace_len == offset
                                && item.code.len() == to - from
                                && text.slice(from..to) == item.code.as_str()
                        })
                    });
                if let Some(item) = accepted {
                    fields.inserted(from, item, &editor, cx);
                } else {
                    fields.adjust(from, edit.old_end_byte, to);
                }
            }
        });
        let weak = editor.downgrade();
        let keys = cx.intercept_keystrokes(move |event, w, cx| {
            let key = &event.keystroke;
            if w.window_handle() != owner
                || !matches!(
                    key.key.as_str(),
                    "tab" | "enter" | "escape" | "space" | "up" | "down" | "f12" | "f2" | "f"
                )
            {
                return;
            }
            let Some(editor) = weak.upgrade() else {
                return;
            };
            if !editor.read(cx).focus_handle(cx).is_focused(w) {
                return;
            }
            let m = key.modifiers;
            if key.key == "f" && m.alt && m.shift && !m.control && !m.platform {
                editor.update(cx, |s, cx| {
                    if !s.is_editable() || s.text().len() > 256 * 1024 {
                        return;
                    }
                    if let Some(code) = super::format::format_script(&s.text().to_string()) {
                        s.dismiss_completion_overlay(cx);
                        s.set_selected_range(0..s.text().len(), cx);
                        s.replace_text_in_range(None, &code, w, cx);
                    }
                });
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            if m.platform || m.alt {
                return;
            }
            let open = editor.read(cx).completion_menu_state().open;
            let handled = match key.key.as_str() {
                "f2" | "f12" if !m.control && (key.key == "f2" || m.shift) => {
                    let s = editor.read(cx);
                    let refs = services.with(s.text(), |src, a| a.references(src, s.cursor()));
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
                    true
                }
                "f12" if !m.control && !m.shift => {
                    w.dispatch_action(Box::new(gpui_kit::base::input::GoToDefinition), cx);
                    true
                }
                "space" if m.control && !m.shift => {
                    editor.update(cx, |s, cx| s.show_completions(w, cx));
                    true
                }
                "escape" if open => {
                    editor.update(cx, |s, cx| s.dismiss_completion_overlay(cx));
                    true
                }
                "up" | "down" if open && !m.control && !m.shift => {
                    let action: Box<dyn Action> = if key.key == "up" {
                        Box::new(MoveUp)
                    } else {
                        Box::new(MoveDown)
                    };
                    editor.update(cx, |s, cx| s.route_overlay_action(action, w, cx))
                }
                "tab" | "enter" if !m.control && !m.shift && open => editor.update(cx, |s, cx| {
                    s.route_overlay_action(
                        Box::new(Enter {
                            secondary: false,
                            shift: false,
                        }),
                        w,
                        cx,
                    )
                }),
                "tab" if !m.control && !open => fields.borrow_mut().step(m.shift, &editor, cx),
                "escape" if !open && !fields.borrow().groups.is_empty() => {
                    fields.borrow_mut().groups.clear();
                    editor.update(cx, |s, cx| {
                        let cursor = s.cursor();
                        s.set_selected_range(cursor..cursor, cx);
                    });
                    true
                }
                _ => false,
            };
            if handled {
                w.prevent_default();
                cx.stop_propagation();
            }
        });
        (edits, keys, cache)
    });
    state.read(cx).2.clone()
}
