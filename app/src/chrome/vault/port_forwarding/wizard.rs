use super::*;
use crate::chrome::i18n::Messages;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Type,
    LocalPort,
    RemotePort,
    Destination,
    Host,
    Label,
}

fn steps(kind: ForwardRuleType) -> &'static [Step] {
    use Step::*;
    match kind {
        ForwardRuleType::Local => &[Type, LocalPort, Destination, Host],
        ForwardRuleType::Remote => &[Type, Host, RemotePort, Destination, Label],
        ForwardRuleType::Dynamic => &[Type, LocalPort, Host],
    }
}

pub(super) fn render<V: 'static>(
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    state: &PortForwardingState,
    selected_host: Option<&HostEntry>,
    width: f32,
    on_action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcAsidePanel {
    let messages = Messages::current(cx);
    let sequence = steps(state.draft_type);
    let index = state.wizard_step.min(sequence.len() - 1);
    let current = sequence[index];
    let finish = index + 1 == sequence.len();
    let key = |name: &str| format!("{PF_FORM_PREFIX}{}.{name}", state.form_rev);
    let field = |name: &str, title: &'static str, initial: &str, placeholder: &str| {
        let input_key = key(name);
        let input = VaultLiveInput::new(
            input_key.clone(),
            initial.to_owned(),
            placeholder.to_owned(),
            ui,
        )
        .size(NcInputSize::HostField);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(messages.text(title)),
            )
            .child(input)
            .when(matches!(name, "local_port" | "remote_port"), |el| {
                port_stepper(el, input_owner, input_key, cx)
            })
    };
    let val = |name: &str| UiInputRegistry::value(input_owner, &key(name), cx);
    let port = |s: String| s.trim().parse::<u16>().is_ok_and(|p| p != 0);
    let can_proceed = match current {
        Step::Type | Step::Label => true,
        Step::LocalPort | Step::RemotePort => port(val("local_port")),
        Step::Host => state.hosts.iter().any(|(id, _)| id == &state.draft_host),
        Step::Destination => !val("remote_host").trim().is_empty() && port(val("remote_port")),
    };
    let bind = live_input_value(input_owner, &key("bind"), "127.0.0.1", cx);
    // Electron stores numeric drafts, so leading zeroes never enter generated names.
    let port_number = |name| val(name).trim().parse::<u16>().unwrap_or_default();
    let generated_label = match state.draft_type {
        ForwardRuleType::Local | ForwardRuleType::Remote => format!(
            "{}:{} -> {}:{}",
            state.draft_type.short_label(),
            port_number("local_port"),
            val("remote_host"),
            port_number("remote_port")
        ),
        ForwardRuleType::Dynamic => format!("SOCKS:{}", port_number("local_port")),
    };
    let label = val("label");
    let next = if finish {
        PortForwardAction::SaveDraftWith {
            label: if state::trim_js(&label).is_empty() {
                generated_label
            } else {
                label
            },
            bind_addr: bind,
            local_port: val("local_port"),
            remote_host: val("remote_host"),
            remote_port: val("remote_port"),
            ssh_host: state.draft_host.clone(),
            auto_start: state.draft_auto_start,
            auto_reconnect: state.draft_auto_reconnect,
        }
    } else {
        PortForwardAction::WizardStep(index + 1)
    };
    let close = on_action.clone();
    let back = on_action.clone();
    let skip = on_action.clone();
    let proceed = on_action.clone();
    let next_text = messages.text(if finish {
        "pf.wizard.done"
    } else {
        "pf.wizard.continue"
    });
    let mut panel = NcAsidePanel::new("pf-wizard", messages.text("pf.wizard.newTitle"), ui)
        .width(width)
        .show_back(index > 0)
        .on_close(cx.listener(move |v, _, w, cx| {
            UiInputRegistry::remove_prefix(w.window_handle().window_id(), PF_FORM_PREFIX, cx);
            close(v, PortForwardAction::CloseAside, w, cx)
        }))
        .on_back(cx.listener(move |v, _, w, cx| {
            back(
                v,
                PortForwardAction::WizardStep(index.saturating_sub(1)),
                w,
                cx,
            )
        }))
        .footer(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    NcButton::new("pf-wizard-next", ui)
                        .full_width()
                        .disabled(!can_proceed)
                        .font_size(px(14.))
                        .accessibility_label(next_text)
                        .label(next_text)
                        .on_click(cx.listener(move |v, _, w, cx| proceed(v, next.clone(), w, cx))),
                )
                .child(
                    NcButton::new("pf-wizard-skip", ui)
                        .variant(NcButtonVariant::Ghost)
                        .full_width()
                        .font_size(px(14.))
                        .text_colors(ui.muted_foreground, ui.foreground)
                        .accessibility_label(messages.text("pf.wizard.skipWizard"))
                        .label(messages.text("pf.wizard.skipWizard"))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            skip(v, PortForwardAction::PreferForm(true), w, cx)
                        })),
                ),
        );
    let (title, description) = match current {
        Step::Type => (
            "pf.wizard.type.title",
            match state.draft_type {
                ForwardRuleType::Local => "pf.type.local.desc",
                ForwardRuleType::Remote => "pf.type.remote.desc",
                ForwardRuleType::Dynamic => "pf.type.dynamic.desc",
            },
        ),
        Step::Host if state.draft_type == ForwardRuleType::Remote => {
            ("pf.wizard.remoteHost.title", "pf.wizard.remoteHost.desc")
        }
        Step::Host => (
            "pf.wizard.sshServer.title",
            if state.draft_type == ForwardRuleType::Dynamic {
                "pf.wizard.sshServer.desc.dynamic"
            } else {
                "pf.wizard.sshServer.desc.default"
            },
        ),
        Step::LocalPort => ("pf.wizard.localConfig.title", "pf.wizard.localConfig.desc"),
        Step::RemotePort => (
            "pf.wizard.remoteConfig.title",
            "pf.wizard.remoteConfig.desc",
        ),
        Step::Destination => (
            "pf.wizard.destination.title",
            if state.draft_type == ForwardRuleType::Remote {
                "pf.wizard.destination.desc.remote"
            } else {
                "pf.wizard.destination.desc.local"
            },
        ),
        Step::Label => ("pf.wizard.label.title", ""),
    };
    // Electron `WizardContent.tsx:45-69` renders the type step as title (mb-3), the type row, the
    // diagram (mt-6) and only then the description (mt-4).
    let title_row = || {
        div()
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::MEDIUM)
            .child(messages.text(title))
    };
    let description_row = || {
        div()
            .text_size(px(13.75))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(22.75))
            .text_color(ui.muted_foreground)
            .child(messages.text(description))
    };
    let role = match current {
        Step::Type | Step::Label => None,
        Step::LocalPort => Some(traffic::Role::App),
        Step::Destination => Some(traffic::Role::Target),
        Step::RemotePort | Step::Host => Some(traffic::Role::Server),
    };
    if current != Step::Type {
        panel = panel.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(title_row())
                .child(
                    div()
                        .mt(px(12.))
                        .child(traffic::render(state.draft_type, role, ui)),
                )
                .when(!description.is_empty(), |el| {
                    el.child(div().mt(px(8.)).child(description_row()))
                }),
        );
    }
    match current {
        Step::Type => {
            // Electron `WizardContent.tsx:46-60`: `flex gap-1 p-1 bg-secondary/80 rounded-lg border
            // border-border/60` with `flex-1 h-9` buttons, `default` (primary) for the selected type
            // and `ghost` for the others.
            let row = type_selector("pf-wizard", state, ui, on_action, cx);
            panel
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(title_row())
                        .child(row),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(traffic::render(state.draft_type, None, ui))
                        .child(description_row()),
                )
        }
        Step::LocalPort | Step::RemotePort => panel
            .child(field(
                "local_port",
                if current == Step::LocalPort {
                    "pf.wizard.localConfig.localPort"
                } else {
                    "pf.wizard.remoteConfig.remotePort"
                },
                "",
                &messages.format("pf.wizard.placeholders.portExample", &[("port", "8080")]),
            ))
            .child(field(
                "bind",
                "pf.wizard.bindAddress",
                "127.0.0.1",
                "127.0.0.1",
            )),
        Step::Destination => panel
            .child(field(
                "remote_host",
                "pf.wizard.destination.address",
                "",
                messages.text("pf.wizard.destination.addressPlaceholder"),
            ))
            .child(field(
                "remote_port",
                "pf.wizard.destination.port",
                "",
                &messages.format("pf.wizard.placeholders.portExample", &[("port", "3306")]),
            )),
        Step::Label => panel.child(field(
            "label",
            "field.label",
            "",
            messages.text("pf.wizard.label.placeholder.remoteRule"),
        )),
        Step::Host => {
            let host = panel.child(host_selector_button(selected_host, true, ui, on_action, cx));
            if !finish {
                return host;
            }
            let placeholder = if state.draft_type == ForwardRuleType::Dynamic {
                "pf.wizard.label.placeholder.dynamic"
            } else {
                "pf.wizard.label.placeholder.default"
            };
            host.child(div().mt(px(8.)).child(field(
                "label",
                "field.label",
                "",
                messages.text(placeholder),
            )))
        }
    }
}

pub(super) fn type_selector<V: 'static>(
    prefix: &'static str,
    state: &PortForwardingState,
    ui: &UiTokens,
    on_action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    let messages = Messages::current(cx);
    let mut row = div()
        .w_full()
        .flex()
        .gap(px(4.))
        .p(px(4.))
        .rounded(px(RADIUS_LG))
        .bg(ui.secondary.alpha(0.8))
        .border_1()
        .border_color(ui.border.alpha(0.6));
    for kind in ForwardRuleType::ALL {
        let kind = *kind;
        let cb = on_action.clone();
        let label = messages.text(match kind {
            ForwardRuleType::Local => "pf.type.local",
            ForwardRuleType::Remote => "pf.type.remote",
            ForwardRuleType::Dynamic => "pf.type.dynamic",
        });
        let selected = kind == state.draft_type;
        row = row.child(
            NcButton::new(
                SharedString::from(format!("{prefix}-type-{}", kind.short_label())),
                ui,
            )
            .label(label)
            .accessibility_label(label)
            .when(prefix == "pf-wizard", |b| b.font_size(px(14.)))
            .variant(if selected {
                NcButtonVariant::Default
            } else {
                NcButtonVariant::Ghost
            })
            .text_colors(ui.foreground, ui.foreground)
            .size(NcButtonSize::Sm)
            .full_width()
            .on_click(cx.listener(move |v, _, w, cx| {
                cb(v, PortForwardAction::SelectDraftType(kind), w, cx)
            })),
        );
    }
    row
}
