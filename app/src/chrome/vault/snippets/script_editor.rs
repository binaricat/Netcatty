//! Shared JavaScript surface for the snippets drawer and the full-size script editor.
mod completion;
use crate::chrome::editor::javascript::{format, semantic};
mod language;

use super::*;
use crate::chrome::vault::known_hosts::LiveTextCallback;
use gpui_kit::component::input::InputEvent;

#[derive(IntoElement)]
pub(crate) struct ScriptEditor {
    pub expanded: bool,
    pub key: String,
    pub initial: String,
    pub ui: UiTokens,
    pub changed: Option<LiveTextCallback>,
}

impl RenderOnce for ScriptEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let wh = window.window_handle();
        let fresh = !UiInputRegistry::contains(wh.window_id(), &self.key, cx);
        let editor = UiInputRegistry::ensure_code_editor(
            &self.key,
            &self.initial,
            "javascript",
            true,
            window,
            cx,
        );
        if fresh {
            if let Some(callback) = self.changed {
                cx.subscribe(&editor, move |entity, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = entity.read(cx).value().to_string();
                        let callback = callback.clone();
                        cx.defer(move |cx| {
                            let _ = wh.update(cx, |_, w, cx| callback(text, w, cx));
                        });
                    }
                })
                .detach();
            }
        }
        let services = completion::install(&editor, window, cx);
        language::install(services.clone(), &editor, window, cx);
        let state = editor.read(cx);
        let ui = self.ui;
        let signature =
            if state.focus_handle(cx).is_focused(window) && !state.completion_menu_state().open {
                services.with(state.text(), |src, a| a.signature(src, state.cursor()))
            } else {
                None
            };
        div()
            .relative()
            .size_full()
            .child(crate::chrome::editor::script_surface::render(
                editor,
                ui,
                self.expanded,
                window,
                cx,
            ))
            .children(signature.map(|(name, args, index)| {
                let mut tip = div()
                    .absolute()
                    .bottom(px(3.))
                    .right(px(16.))
                    .flex()
                    .items_center()
                    .max_w(relative(0.95))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .bg(ui.popover)
                    .border_1()
                    .border_color(ui.border)
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(2.))
                    .text_size(px(12.))
                    .text_color(ui.popover_foreground)
                    .debug_selector(|| "script-parameter-hint".into())
                    .child(format!("{name}("));
                for (i, arg) in args.into_iter().enumerate() {
                    if i != 0 {
                        tip = tip.child(", ");
                    }
                    tip = tip.child(
                        div()
                            .when(i == index, |d| {
                                d.text_color(ui.primary).font_weight(FontWeight::BOLD)
                            })
                            .child(arg),
                    );
                }
                tip.child(")")
            }))
    }
}
