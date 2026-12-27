//! Local word completion for the file editor. Each provider sees one document.
use super::*;
use gpui_kit::base::input::{CompletionProvider, Enter, MoveDown, MoveUp, Rope};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, TextEdit,
};
use netcatty_editor_core::word_suggestions::{candidates, word_char};

pub(super) struct Words(
    pub(super) minimap::DocumentMap,
    pub(super) Rc<javascript::Services>,
);

impl CompletionProvider for Words {
    fn is_completion_trigger(&self, _: usize, value: &str, _: &mut App) -> bool {
        if value == "." && self.1.active() {
            return true;
        }
        let mut chars = value.chars();
        chars.next().is_some_and(word_char) && chars.next().is_none()
    }

    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        context: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let manual = context.trigger_kind == CompletionTriggerKind::INVOKED;
        let length = text
            .chars_at(offset)
            .reversed()
            .take_while(|c| word_char(*c))
            .map(char::len_utf8)
            .sum::<usize>();
        let start = offset - length;
        if !manual
            && (text.len() > 1024 * 1024
                || self.0.with_parser(|p| {
                    p.is_some_and(|p| {
                        p.styles(&(start..offset), &brackets::Ignored)
                            .iter()
                            .any(|(_, style)| style.color.is_some())
                    })
                }))
        {
            return Task::ready(Ok(CompletionResponse::Array(vec![])));
        }
        let range = lsp_types::Range::new(
            text.offset_to_position(start),
            text.offset_to_position(offset),
        );
        let semantic = self.1.completions(text, offset);
        let text = text.clone();
        cx.background_executor().spawn(async move {
            let mut entries = semantic
                .into_iter()
                .map(|(label, detail)| CompletionItem {
                    kind: Some(CompletionItemKind::VARIABLE),
                    detail: Some(detail),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                        range,
                        label.clone(),
                    ))),
                    label,
                    ..Default::default()
                })
                .collect::<Vec<_>>();
            let words = candidates(&text.to_string(), start, offset, manual)
                .into_iter()
                .map(|label| CompletionItem {
                    kind: Some(CompletionItemKind::TEXT),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                        range,
                        label.clone(),
                    ))),
                    label,
                    ..Default::default()
                })
                .collect::<Vec<_>>();
            for entry in words {
                if !entries.iter().any(|existing| existing.label == entry.label) {
                    entries.push(entry)
                }
            }
            Ok(CompletionResponse::Array(entries))
        })
    }
}

mod multiple;
pub(super) fn bind(
    document: &str,
    editor: &Entity<EditorState>,
    tokens: UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let owner = window.window_handle();
    let menu = window.use_keyed_state(
        ("file-completions", editor.entity_id()),
        cx,
        |w, cx: &mut Context<multiple::Popup>| {
            let weak = editor.downgrade();
            let doc = document.to_owned();
            let popup = cx.weak_entity();
            let keys = cx.intercept_keystrokes(move |event, w, cx| {
                let key = &event.keystroke;
                let m = key.modifiers;
                let invoke = (m == Modifiers::control() && key.key == "space")
                    || (cfg!(target_os = "macos")
                        && ((m == Modifiers::secondary_key(cx) && key.key == "i")
                            || (m == Modifiers::alt() && key.key == "escape")));
                if w.window_handle() != owner
                    || (!invoke
                        && (m != Modifiers::default()
                            || !matches!(
                                key.key.as_str(),
                                "up" | "down" | "enter" | "tab" | "escape"
                            )))
                {
                    return;
                }
                let Some(editor) = weak.upgrade() else { return };
                let state = editor.read(cx);
                if !state.focus_handle(cx).is_focused(w) || !state.is_editable() {
                    return;
                }
                let native = state.completion_menu_state().open;
                if !invoke {
                    if popup
                        .update(cx, |menu, cx| menu.key(&doc, key.key.as_str(), w, cx))
                        .unwrap_or(false)
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    if !native {
                        return;
                    }
                }
                let handled = editor.update(cx, |state, cx| {
                    if invoke {
                        state.show_completions(w, cx);
                        return true;
                    }
                    let action: Box<dyn Action> = match key.key.as_str() {
                        "escape" => {
                            state.dismiss_completion_overlay(cx);
                            return true;
                        }
                        "up" => Box::new(MoveUp),
                        "down" => Box::new(MoveDown),
                        _ => Box::new(Enter {
                            secondary: false,
                            shift: false,
                        }),
                    };
                    state.route_overlay_action(action, w, cx)
                });
                if handled {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            });
            multiple::Popup::new(document, editor, w, cx, keys)
        },
    );
    multiple::render(menu, document, editor, tokens, window, cx)
}
