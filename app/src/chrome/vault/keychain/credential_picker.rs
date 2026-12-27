use super::*;
use gpui_kit::component::input::{InputEvent, InputState};
use netcatty_ui::controls::{NcCombobox, NcComboboxOption};

struct Picker {
    input: Entity<InputState>,
    open: bool,
    active: isize,
    _events: Subscription,
}

#[derive(IntoElement)]
pub(super) struct CredentialPicker {
    ui: UiTokens,
    kind: IdentityCredentialKind,
    options: Vec<NcComboboxOption>,
    revision: u64,
    select: Box<dyn Fn(String, &mut Window, &mut App)>,
}

impl CredentialPicker {
    pub(super) fn new<V: 'static>(
        state: &KeychainState,
        ui: &UiTokens,
        kind: IdentityCredentialKind,
        action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + 'static,
        cx: &Context<V>,
    ) -> Self {
        let cert = kind == IdentityCredentialKind::Certificate;
        let icon = if cert {
            IconName::Shield
        } else {
            IconName::KeyRound
        };
        let mut options = Vec::new();
        for key in &state.keys {
            let signed = state.key_certificates.contains_key(&key.id);
            let matches = if cert {
                signed || key.category == netcatty_domain::models::KeyCategory::Certificate
            } else {
                !signed && key.category == netcatty_domain::models::KeyCategory::Key
            };
            if !matches {
                continue;
            }
            let mut option =
                NcComboboxOption::new(key.id.clone(), key.label.clone()).icon(icon.clone());
            if !cert {
                let detail = state.key_sizes.get(&key.id).map_or_else(
                    || key.key_type.clone(),
                    |size| format!("{} {size}", key.key_type),
                );
                option = option.sublabel(detail);
            }
            options.push(option);
        }
        options.sort_by_key(|o| {
            state
                .key_ranks
                .get(o.value.as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });
        let weak = cx.entity().downgrade();
        Self {
            kind,
            options,
            ui: *ui,
            revision: state.form_rev,
            select: Box::new(move |id, w, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |v, cx| {
                        action(
                            v,
                            KeychainAction::SetDraftIdentityLinkedCredential {
                                key_id: Some(id),
                                auth_kind: if cert { "Certificate" } else { "SSH Key" }.into(),
                            },
                            w,
                            cx,
                        )
                    });
                }
            }),
        }
    }
}
impl RenderOnce for CredentialPicker {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = crate::chrome::i18n::Messages::current(cx);
        let (id, placeholder, empty, icon) = match self.kind {
            IdentityCredentialKind::Key => (
                "kc-ident-key",
                "hostDetails.keys.search",
                "hostDetails.keys.empty",
                IconName::KeyRound,
            ),
            IdentityCredentialKind::Certificate => (
                "kc-ident-cert",
                "hostDetails.certs.search",
                "hostDetails.certs.empty",
                IconName::Shield,
            ),
        };
        let picker = w.use_keyed_state(
            SharedString::from(format!("{id}-{}", self.revision)),
            cx,
            |w, cx| {
                let input = cx.new(|cx| InputState::new(w, cx).placeholder(m.text(placeholder)));
                // The type button is unmounted when the user chooses a credential.
                // Hand focus to the newly mounted search field once, after layout.
                let focus = input.read(cx).focus_handle(cx);
                w.defer(cx, move |w, cx| focus.focus(w, cx));
                let events = cx.subscribe(&input, |s: &mut Picker, _, e, cx| {
                    if matches!(e, InputEvent::Change) {
                        s.open = true;
                        s.active = -1;
                        cx.notify();
                    }
                });
                Picker {
                    input,
                    open: false,
                    active: -1,
                    _events: events,
                }
            },
        );
        let state = picker.read(cx);
        let input = state.input.clone();
        let text = input.read(cx).value().to_string();
        let select = self.select;
        let active = picker.clone();
        let opened = picker.clone();
        NcCombobox::new(id, &input, self.options, &self.ui)
            .aria_label(m.text(placeholder))
            .empty_text(m.text(empty))
            .icon(icon)
            .open(state.open)
            .active_index(state.active)
            .searching(!text.is_empty())
            .input_text(text)
            .clearable(false)
            .allow_create(false)
            .on_active_change(move |idx, _, cx| {
                active.update(cx, |s, cx| {
                    if s.active != idx {
                        s.active = idx;
                        cx.notify();
                    }
                })
            })
            .on_open_change(move |open, w, cx| {
                opened.update(cx, |s, cx| {
                    if open {
                        s.input.read(cx).focus_handle(cx).focus(w, cx);
                    } else if !s.input.read(cx).value().is_empty() {
                        s.input.update(cx, |i, cx| i.set_value("", w, cx));
                    }
                    s.open = open;
                    s.active = -1;
                    cx.notify();
                })
            })
            .on_select(move |id, w, cx| select(id.to_string(), w, cx))
    }
}

#[derive(IntoElement)]
pub(super) struct CredentialMenu {
    pub ui: UiTokens,
    pub expanded: bool,
    pub send: std::rc::Rc<dyn Fn(KeychainAction, &mut Window, &mut App)>,
}

impl RenderOnce for CredentialMenu {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let ui = &self.ui;
        let expanded = self.expanded;
        let send = self.send;
        // Keep both handles alive while the popup is closed, so opening it always
        // focuses the first option and Escape can return to the same trigger.
        let (back, first) = w
            .use_keyed_state("kc-ident-menu-focus", cx, |_, cx| {
                (
                    cx.focus_handle().tab_stop(true),
                    cx.focus_handle().tab_stop(true),
                )
            })
            .read(cx)
            .clone();
        let click_first = first.clone();
        let trigger = MenuTriggerBounds::default();
        let open = send.clone();
        let dismiss = send.clone();
        let muted = ui.muted_foreground;
        let fg = ui.foreground;
        let hover = ui.secondary.alpha(0.8);
        let activate = |action: KeychainAction| {
            let dispatch = send.clone();
            let first = first.clone();
            let back = back.clone();
            move |event: &KeyDownEvent, w: &mut Window, cx: &mut App| {
                if event.keystroke.key == "escape" && expanded {
                    cx.stop_propagation();
                    back.focus(w, cx);
                    dispatch(KeychainAction::ClosePopovers, w, cx);
                } else if !event.is_held
                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                {
                    cx.stop_propagation();
                    w.prevent_default();
                    if !expanded && matches!(action, KeychainAction::ToggleIdentityCredPopover) {
                        first.focus(w, cx);
                    }
                    dispatch(action.clone(), w, cx);
                }
            }
        };
        let option = |id: &'static str, kind, icon, label| {
            let select = send.clone();
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(messages.text(label))
                .when(kind == IdentityCredentialKind::Key, |el| {
                    el.track_focus(&first)
                })
                .when(kind == IdentityCredentialKind::Certificate, |el| {
                    el.focusable()
                })
                .focus_visible(move |style| style.bg(hover))
                .tab_index(0)
                .on_key_down(activate(KeychainAction::SelectIdentityCredPickerKind(
                    Some(kind),
                )))
                .w_full()
                .h(px(40.))
                .px(px(12.))
                .rounded(px(RADIUS_MD))
                .flex()
                .items_center()
                .gap(px(12.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(Icon::new(icon).size(px(16.)).text_color(muted))
                .child(messages.text(label))
                .on_click(move |_, w, cx| {
                    select(
                        KeychainAction::SelectIdentityCredPickerKind(Some(kind)),
                        w,
                        cx,
                    )
                })
        };
        div()
            .relative()
            .w_full()
            .flex()
            .items_start()
            .child(
                div()
                    .id("kc-ident-add-cred-btn")
                    .debug_selector(|| "kc-ident-add-cred-btn".into())
                    .role(Role::Button)
                    .aria_label(messages.text("hostDetails.credential.keyCertificate"))
                    .track_focus(&back)
                    .aria_expanded(expanded)
                    .focus_visible(move |s| s.text_color(fg).bg(hover))
                    .tab_index(0)
                    .on_key_down(activate(KeychainAction::ToggleIdentityCredPopover))
                    .relative()
                    .child(trigger.marker())
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(24.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(muted)
                    .hover(move |s| s.text_color(fg))
                    .child(Icon::new(IconName::Plus).size(px(12.)))
                    .child(messages.text("hostDetails.credential.keyCertificate"))
                    .on_click(move |_, w, cx| {
                        if !expanded {
                            click_first.focus(w, cx);
                        }
                        open(KeychainAction::ToggleIdentityCredPopover, w, cx)
                    }),
            )
            .when(expanded, |el| {
                el.child(
                    NcPopover::new("kc-ident-cred-popover", ui)
                        .trigger(&trigger)
                        .position(0., 28.)
                        .width(200.)
                        .p(4.)
                        .shadow_md()
                        .on_close(move |w, cx| dismiss(KeychainAction::ClosePopovers, w, cx))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(option(
                                    "kc-ident-opt-key",
                                    IdentityCredentialKind::Key,
                                    IconName::KeyRound,
                                    "hostDetails.credential.key",
                                ))
                                .child(option(
                                    "kc-ident-opt-cert",
                                    IdentityCredentialKind::Certificate,
                                    IconName::Shield,
                                    "hostDetails.credential.certificate",
                                )),
                        ),
                )
            })
    }
}
