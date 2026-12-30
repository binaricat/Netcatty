use super::*;

pub(super) fn port_stepper<V: 'static>(
    el: Div,
    input_owner: gpui_kit::WindowId,
    input_key: String,
    cx: &Context<V>,
) -> Div {
    // HTML number fields step on plain arrows, even from an empty value.
    el.capture_key_down(cx.listener(move |_, e: &KeyDownEvent, w, cx| {
        if e.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let delta = match e.keystroke.key.as_str() {
            "up" => 1,
            "down" => -1,
            _ => return,
        };
        let value = UiInputRegistry::value(input_owner, &input_key, cx);
        let port = value
            .trim()
            .parse::<i32>()
            .unwrap_or(0)
            .saturating_add(delta);
        let text = if port == 0 {
            String::new()
        } else {
            port.to_string()
        };
        UiInputRegistry::set_value(&input_key, &text, w, cx);
        cx.notify();
        cx.stop_propagation();
        w.prevent_default();
    }))
}

pub(super) fn host_selector_button<V: 'static>(
    selected: Option<&HostEntry>,
    wizard: bool,
    ui: &UiTokens,
    on_action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + 'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let choose = crate::chrome::i18n::Messages::current(cx).text("common.selectAHost");
    let content = if let Some(host) = selected {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(render_host_distro_badge_with_override(
                Some(&host.distro),
                Some(host.protocol.as_str()),
                host.avatar,
                if wizard {
                    AvatarSize::Sm
                } else {
                    AvatarSize::Tree
                },
            ))
            .child(host.label.clone())
            .into_any_element()
    } else {
        div().child(choose).into_any_element()
    };
    div()
        .id("pf-select-host")
        .debug_selector(|| "pf-select-host".into())
        .role(Role::Button)
        .aria_label(selected.map_or(choose, |host| host.label.as_str()).to_owned())
        .focusable()
        .tab_index(0)
        .when(wizard, |row| row.text_size(px(14.)).font_weight(FontWeight::MEDIUM))
        .w_full()
        .h(px(if wizard { 44. } else { 40. }))
        .px(px(12.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .when(wizard && selected.is_none(), |row| row.justify_center())
        .when(!wizard || selected.is_some(), |row| row.justify_between())
        .cursor_pointer()
        .bg(if wizard { ui.primary } else { ui.secondary })
        .text_color(if wizard {
            ui.primary_foreground
        } else {
            ui.foreground
        })
        .on_click(
            cx.listener(move |v, _, w, cx| on_action(v, PortForwardAction::OpenHostPicker, w, cx)),
        )
        .child(content)
        .when(!wizard || selected.is_some(), |row| {
            row.child(
                Icon::new(if wizard {
                    IconName::Check
                } else {
                    IconName::ChevronDown
                })
                .size(px(14.)),
            )
        })
}

pub(super) fn render_pf_aside<V: 'static>(
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    state: &PortForwardingState,
    editing_rule: Option<&PortForwardRuleItem>,
    selected_host: Option<&HostEntry>,
    aside_w: f32,
    on_action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    if editing_rule.is_none() && !state.prefer_form {
        return wizard::render(
            input_owner,
            ui,
            state,
            selected_host,
            aside_w,
            on_action,
            cx,
        );
    }
    let rev = state.form_rev;
    let key_label = format!("{PF_FORM_PREFIX}{rev}.label");
    let key_bind = format!("{PF_FORM_PREFIX}{rev}.bind");
    let key_local_port = format!("{PF_FORM_PREFIX}{rev}.local_port");
    let key_remote_host = format!("{PF_FORM_PREFIX}{rev}.remote_host");
    let key_remote_port = format!("{PF_FORM_PREFIX}{rev}.remote_port");

    let initial_label = editing_rule.map(|r| r.label.clone()).unwrap_or_default();
    let initial_bind = editing_rule
        .map(|r| r.bind_addr.clone())
        .unwrap_or_else(|| "127.0.0.1".into());
    let initial_local_port = editing_rule
        .map(|r| r.local_port.to_string())
        .unwrap_or_default();
    let (initial_remote_host, initial_remote_port) = editing_rule
        .map(|r| split_remote_target(r.remote_target.as_deref()))
        .unwrap_or_default();

    let valid_port = |s: String| s.trim().parse::<u16>().is_ok_and(|p| p != 0);
    let valid = state.hosts.iter().any(|(id, _)| id == &state.draft_host)
        && valid_port(live_input_value(
            input_owner,
            &key_local_port,
            &initial_local_port,
            cx,
        ))
        && (state.draft_type == ForwardRuleType::Dynamic
            || (!live_input_value(input_owner, &key_remote_host, &initial_remote_host, cx)
                .trim()
                .is_empty()
                && valid_port(live_input_value(
                    input_owner,
                    &key_remote_port,
                    &initial_remote_port,
                    cx,
                ))));
    let is_edit = editing_rule.is_some();
    let title = messages.text(if is_edit {
        "pf.wizard.editTitle"
    } else {
        "pf.wizard.newTitle"
    });

    let weak_close = cx.entity().downgrade();
    let on_close = on_action.clone();
    let weak_cancel = cx.entity().downgrade();
    let on_cancel = on_action.clone();
    let weak_save = cx.entity().downgrade();
    let on_save = on_action.clone();

    let k_label_save = key_label.clone();
    let k_bind_save = key_bind.clone();
    let k_lport_save = key_local_port.clone();
    let k_rhost_save = key_remote_host.clone();
    let k_rport_save = key_remote_port.clone();
    let selected_host_id = state.draft_host.clone();
    let draft_auto_start = state.draft_auto_start;
    let draft_auto_reconnect = state.draft_auto_reconnect;

    let mut panel = NcAsidePanel::new("pf-aside", title, ui)
        .width(aside_w)
        .on_close(move |_, window, cx| {
            UiInputRegistry::remove_prefix(window.window_handle().window_id(), PF_FORM_PREFIX, cx);
            if let Some(view) = weak_close.upgrade() {
                let cb = on_close.clone();
                view.update(cx, |v, cx| {
                    cb(v, PortForwardAction::CloseAside, window, cx);
                });
            }
        });

    if let Some(rule) = editing_rule {
        use PortForwardAction::*;
        let open = matches!(state.rule_menu, Some(ForwardMenu::Aside));
        let weak = cx.entity().downgrade();
        let action = on_action.clone();
        let send = move |command, w: &mut Window, cx: &mut App| {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |v, cx| action(v, command, w, cx));
            }
        };
        let duplicate = send.clone();
        let delete = send.clone();
        let toggle = send.clone();
        let source = rule.id.clone();
        let target = rule.id.clone();
        let items = vec![
            NcAsideActionMenuItem::new("pf-aside-duplicate", messages.text("action.duplicate"))
                .icon(IconName::Copy)
                .on_click(move |_, w, cx| {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), PF_FORM_PREFIX, cx);
                    duplicate(Duplicate(source.clone()), w, cx);
                    duplicate(CloseAside, w, cx);
                }),
            NcAsideActionMenuItem::new("pf-aside-delete", messages.text("action.delete"))
                .icon(IconName::Trash)
                .destructive()
                .on_click(move |_, w, cx| delete(RequestDelete(target.clone()), w, cx)),
        ];
        let menu = NcAsideActionMenu::new("pf-aside-menu", open, items, ui)
            .on_toggle(move |w, cx| toggle(if open { ClosePopovers } else { OpenAsideMenu }, w, cx))
            .on_close(move |w, cx| send(ClosePopovers, w, cx));
        panel = panel.header_actions(
            div().rounded(px(RADIUS_MD)).when(open, |button| button.bg(ui.secondary)).child(menu),
        );
    }

    if let Some(error) = &state.form_error {
        panel = panel.child(
            div()
                .text_sm()
                .text_color(rgb(0xff6467))
                .child(error.clone()),
        );
    }
    panel = panel.footer(
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                NcButton::new("pf-aside-save", ui)
                    .disabled(!valid)
                    .variant(NcButtonVariant::Default)
                    .size(NcButtonSize::Default)
                    .full_width()
                    .label(messages.text(if is_edit {
                        "pf.wizard.saveChanges"
                    } else {
                        "pf.form.createRule"
                    }))
                    .on_click(move |_, window, cx| {
                        let label = UiInputRegistry::value(
                            window.window_handle().window_id(),
                            &k_label_save,
                            cx,
                        );
                        let bind_addr = UiInputRegistry::value(
                            window.window_handle().window_id(),
                            &k_bind_save,
                            cx,
                        );
                        let local_port = UiInputRegistry::value(
                            window.window_handle().window_id(),
                            &k_lport_save,
                            cx,
                        );
                        let remote_host = UiInputRegistry::value(
                            window.window_handle().window_id(),
                            &k_rhost_save,
                            cx,
                        );
                        let remote_port = UiInputRegistry::value(
                            window.window_handle().window_id(),
                            &k_rport_save,
                            cx,
                        );
                        let ssh_host = selected_host_id.clone();
                        if let Some(view) = weak_save.upgrade() {
                            let cb = on_save.clone();
                            view.update(cx, |v, cx| {
                                cb(
                                    v,
                                    PortForwardAction::SaveDraftWith {
                                        label,
                                        bind_addr,
                                        local_port,
                                        remote_host,
                                        remote_port,
                                        ssh_host,
                                        auto_start: draft_auto_start,
                                        auto_reconnect: draft_auto_reconnect,
                                    },
                                    window,
                                    cx,
                                );
                            });
                        }
                    }),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        NcButton::new("pf-aside-cancel", ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Default)
                            .when(is_edit, |button| button.full_width().text_colors(ui.muted_foreground, ui.foreground))
                            .label(messages.text("common.cancel"))
                            .on_click(move |_, window, cx| {
                                UiInputRegistry::remove_prefix(
                                    window.window_handle().window_id(),
                                    PF_FORM_PREFIX,
                                    cx,
                                );
                                if let Some(view) = weak_cancel.upgrade() {
                                    view.update(cx, |v, cx| {
                                        on_cancel(v, PortForwardAction::CloseAside, window, cx)
                                    });
                                }
                            }),
                    )
                    .when(!is_edit, |footer| {
                        let action = on_action.clone();
                        footer.child(
                            NcButton::new("pf-open-wizard", ui)
                                .variant(NcButtonVariant::Ghost)
                                .icon(IconName::Zap)
                                .size(NcButtonSize::Sm)
                                .label(messages.text("pf.form.openWizard"))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    action(v, PortForwardAction::PreferForm(false), w, cx)
                                })),
                        )
                    }),
            ),
    );

    // The edit panel keeps its existing tunnel type. Only new rules have a type selector.
    if !is_edit {
        panel = panel.child(wizard::type_selector(
            "pf-form",
            state,
            ui,
            on_action.clone(),
            cx,
        ));
    }
    let field = |label: &'static str, control: AnyElement| {
        div()
            .w_full()
            .flex()
            .flex_col()
            .mb(px(4.))
            .flex_shrink_0()
            .child(
                div()
                    .text_size(px(10.))
                    .line_height(px(20.))
                    .text_color(ui.muted_foreground)
                    .child(messages.text(label)),
            )
            .child(control)
    };
    let input = |label, key: String, initial: String, placeholder: String| {
        field(
            label,
            VaultLiveInput::new(key.clone(), initial, placeholder, ui)
                .size(NcInputSize::HostField)
                .into_any_element(),
        )
        .when(key.ends_with(".local_port") || key.ends_with(".remote_port"), |el| {
            port_stepper(el, input_owner, key, cx)
        })
    };
    let example =
        |port: &str| messages.format("pf.wizard.placeholders.portExample", &[("port", port)]);
    panel = panel
        // PortForwardRuleFields places the diagram directly against the first
        // label. The remaining label rows use a 20px line box.
        .child(
            div()
                .flex_shrink_0()
                .mt(px(-4.))
                .mb(px(-16.))
                .child(traffic::render(state.draft_type, None, ui)),
        )
        .child(input(
            "field.label",
            key_label,
            initial_label,
            messages.text("pf.form.labelPlaceholder").into(),
        ))
        .child(input(
            "pf.wizard.localConfig.localPort",
            key_local_port,
            initial_local_port,
            example("8080"),
        ))
        .child(input(
            "pf.wizard.bindAddress",
            key_bind,
            initial_bind,
            "127.0.0.1".into(),
        ))
        .child(field(
            "pf.form.intermediateHost",
            host_selector_button(selected_host, false, ui, on_action.clone(), cx)
                .into_any_element(),
        ));
    if state.draft_type != ForwardRuleType::Dynamic {
        panel = panel
            .child(input(
                "pf.wizard.destination.address",
                key_remote_host,
                initial_remote_host,
                messages
                    .text("pf.wizard.destination.addressPlaceholder")
                    .into(),
            ))
            .child(input(
                "pf.wizard.destination.port",
                key_remote_port,
                initial_remote_port,
                example("3306"),
            ));
    }
    for (id, title, description, checked, start) in [
        (
            "pf-switch-autostart",
            "pf.form.autoStart",
            "pf.form.autoStartDesc",
            state.draft_auto_start,
            true,
        ),
        (
            "pf-switch-autoreconnect",
            "pf.form.autoReconnect",
            "pf.form.autoReconnectDesc",
            state.draft_auto_reconnect,
            false,
        ),
    ] {
        let action = on_action.clone();
        let weak = cx.entity().downgrade();
        panel = panel.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(8.))
                .flex_shrink_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(messages.text(title)),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(ui.muted_foreground)
                                .child(messages.text(description)),
                        ),
                )
                .child(
                    NcSwitch::new(id, checked, ui)
                        .size(NcSwitchSize::Compact)
                        .on_change(move |checked, window, cx| {
                            let change = if start {
                                PortForwardAction::SetDraftAutoStart(checked)
                            } else {
                                PortForwardAction::SetDraftAutoReconnect(checked)
                            };
                            if let Some(view) = weak.upgrade() {
                                view.update(cx, |v, cx| action(v, change, window, cx));
                            }
                        }),
                ),
        );
    }
    panel
}
