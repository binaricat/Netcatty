use super::{NcButton, NcButtonSize, NcButtonVariant, SftpAction, UiTokens};
use gpui_kit::*;
use std::rc::Rc;
use uuid::Uuid;

struct HostKeyBindings;
impl Global for HostKeyBindings {}

const KEY_CONTEXT: &str = "NetcattyHostKeyVerification";

type Respond = Rc<dyn Fn(SftpAction, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(super) struct HostKeyButtons {
    request: Uuid,
    tokens: UiTokens,
    labels: [&'static str; 3],
    respond: Respond,
}

impl HostKeyButtons {
    pub(super) fn new(
        request: Uuid,
        tokens: UiTokens,
        labels: [&'static str; 3],
        respond: impl Fn(SftpAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            request,
            tokens,
            labels,
            respond: Rc::new(respond),
        }
    }
}

impl RenderOnce for HostKeyButtons {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Radix keeps the same dialog and focused button as a FIFO advances.
        if !cx.has_global::<HostKeyBindings>() {
            cx.bind_keys(
                ["tab", "shift-tab", "escape", "enter", "space"]
                    .map(|key| KeyBinding::new(key, NoAction, Some(KEY_CONTEXT))),
            );
            cx.set_global(HostKeyBindings);
        }
        let request = self.request;
        let scope = window.use_keyed_state("sftp-host-key-focus", cx, |window, cx| {
            let previous = window.focused(cx);
            let buttons: [FocusHandle; 3] = std::array::from_fn(|_| cx.focus_handle());
            buttons[0].focus(window, cx);
            cx.on_release_in(window, move |state: &mut [FocusHandle; 3], window, cx| {
                if let Some(previous) = previous.as_ref() {
                    if window.focused(cx).is_none() || state.iter().any(|f| f.is_focused(window)) {
                        previous.focus(window, cx);
                    }
                }
            })
            .detach();
            buttons
        });
        let buttons = scope.read(cx).clone();
        let cycle = buttons.clone();
        let keyboard = self.respond.clone();
        let action = move |i| SftpAction::ResolveHostKeyVerification {
            request,
            accept: i != 0,
            save: i == 2,
        };
        let variants = [
            ("sftp-host-key-reject", NcButtonVariant::Ghost),
            ("sftp-host-key-once", NcButtonVariant::Outline),
            ("sftp-host-key-save", NcButtonVariant::Default),
        ];
        div()
            .id("sftp-host-key-actions")
            .flex()
            .gap(px(8.0))
            .key_context(KEY_CONTEXT)
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
                    return;
                }
                let Some(i) = cycle.iter().position(|focus| focus.is_focused(window)) else {
                    return;
                };
                match stroke.key.as_str() {
                    "tab" => {
                        let step = if stroke.modifiers.shift {
                            cycle.len() - 1
                        } else {
                            1
                        };
                        cycle[(i + step) % cycle.len()].focus(window, cx);
                    }
                    "escape" => keyboard(SftpAction::DismissHostKeyVerification(request), window, cx),
                    "enter" | "space" => keyboard(action(i), window, cx),
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .children(variants.into_iter().enumerate().map(|(i, (id, variant))| {
                let respond = self.respond.clone();
                let decision = action(i);
                NcButton::new(id, &self.tokens)
                    .variant(variant)
                    .size(NcButtonSize::DialogSm)
                    .label(self.labels[i])
                    .accessibility_label(self.labels[i])
                    .track_focus(&buttons[i])
                    .on_click(move |_, window, cx| respond(decision.clone(), window, cx))
            }))
    }
}
