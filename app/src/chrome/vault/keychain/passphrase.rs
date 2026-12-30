use super::*;
use netcatty_forms::NcInput;

/// Keep the same masked input when toggling visibility, including its selection and draft.
#[derive(IntoElement)]
pub(super) struct Passphrase {
    pub key: String,
    pub tokens: UiTokens,
    pub kind: SecretKind,
}

pub(super) enum SecretKind {
    Generate { busy: bool },
    Key,
    Identity(String),
    Edit(EditPassphrase),
}

impl RenderOnce for Passphrase {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = crate::chrome::i18n::Messages::current(cx);
        let (field_label, placeholder, initial) = match &self.kind {
            SecretKind::Identity(value) => (
                m.text("terminal.auth.passwordLabel"),
                m.text("terminal.auth.password.placeholder"),
                value.as_str(),
            ),
            SecretKind::Edit(value) => (
                m.text("terminal.auth.passphrase"),
                m.text("keychain.generate.passphrasePlaceholder"),
                value.value(),
            ),
            _ => (
                m.text("terminal.auth.passphrase"),
                m.text("keychain.generate.passphrasePlaceholder"),
                "",
            ),
        };
        let input = UiInputRegistry::ensure_masked(&self.key, initial, placeholder, window, cx);
        if input.read(cx).presentation().placeholder().as_ref() != placeholder {
            input.update(cx, |field, cx| {
                field.set_placeholder(placeholder, window, cx)
            });
        }
        let (label, icon) = if input.read(cx).context_menu_capabilities().is_masked() {
            (m.text("hostDetails.password.show"), IconName::Eye)
        } else {
            (m.text("hostDetails.password.hide"), IconName::EyeOff)
        };
        let ui = self.tokens;
        let disabled = matches!(self.kind, SecretKind::Generate { busy: true });
        let generation = matches!(self.kind, SecretKind::Generate { .. });
        let toggle =
            move |w: &mut Window,
                  cx: &mut App,
                  field: &Entity<gpui_kit::component::input::InputState>| {
                field.update(cx, |state, cx| state.toggle_masked(w, cx));
                cx.refresh_windows();
            };
        let pointer = input.clone();
        let keyboard = input.clone();
        div()
            .relative()
            .w_full()
            .child(
                NcInput::new(&input, &ui)
                    .size(NcInputSize::HostField)
                    .right_padding(px(40.))
                    .disabled(disabled)
                    .aria_label(field_label),
            )
            .child(
                div()
                    .id("keychain-toggle-passphrase")
                    .debug_selector(|| "keychain-toggle-passphrase".into())
                    .role(Role::Button)
                    .aria_label(label)
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .size(px(32.))
                    .rounded(px(RADIUS_MD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(if generation {
                        ui.muted_foreground
                    } else {
                        ui.foreground
                    })
                    .when(!disabled, |button| {
                        button
                            .focusable()
                            .tab_index(0)
                            .cursor_pointer()
                            .hover(move |style| {
                                style.bg(ui.accent).text_color(ui.accent_foreground)
                            })
                            .on_click(move |_, w, cx| toggle(w, cx, &pointer))
                            .on_key_down(move |event, w, cx| {
                                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                                    && !event.is_held
                                {
                                    cx.stop_propagation();
                                    w.prevent_default();
                                    toggle(w, cx, &keyboard);
                                }
                            })
                    })
                    .child(Icon::new(icon).size(px(if generation { 15. } else { 14. }))),
            )
    }
}


/// The editor and import forms show one native checkbox at a time. Retain its
/// focus handle across renders, including when the user toggles it with Space.
#[derive(IntoElement)]
pub(super) struct Remember(pub NcCheckbox);

impl RenderOnce for Remember {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let label = crate::chrome::i18n::Messages::current(cx)
            .text("keychain.generate.savePassphrase");
        let focus = w.use_keyed_state("keychain-remember-focus", cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        });
        self.0.label(label).labelled_focus(focus.read(cx), label)
    }
}
