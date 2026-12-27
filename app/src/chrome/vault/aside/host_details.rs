mod roaming;
use super::*;

pub(super) fn icon_square_box(ui: &UiTokens, icon: IconName) -> Div {
    div()
        .w(px(40.0))
        .h(px(40.0))
        .flex_shrink_0()
        .rounded(px(netcatty_ui::tokens::RADIUS_LG))
        .border_1()
        .border_color(ui.border.alpha(0.6))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(px(16.0)).text_color(ui.muted_foreground))
}

pub(super) fn wrap_aside_popover(input_owner: gpui_kit::WindowId, el: impl IntoElement) -> Div {
    div()
        .w_full()
        .on_mouse_down_out(move |_, _, cx| {
            HostAsideInteractiveState::close_open_menu(input_owner, cx);
        })
        .child(el)
}

pub(super) fn login_method_hint(messages: netcatty_ui::i18n::Messages, method: &str) -> &'static str {
    messages.text(match method {
        "SSH Key" => "hostDetails.auth.key.desc",
        "Password" => "hostDetails.auth.password.desc",
        "Certificate" => "hostDetails.auth.certificate.desc",
        _ => "hostDetails.auth.auto.desc",
    })
}

pub(super) fn help_setting_row(
    ui: &UiTokens,
    label: &'static str,
    hint: Option<&'static str>,
    control: impl IntoElement,
) -> Div {
    netcatty_ui::card::host_setting_row(ui, label.into(), None, hint.map(Into::into), control)
}

pub(super) fn agent_warning(id:&'static str, title:&'static str,hint:&'static str,ui:&UiTokens)->Div {
    let yellow:Hsla=rgb(if ui.is_dark {0xfacc15}else{0xca8a04}).into();
    let surface:Hsla=rgb(netcatty_ui::tokens::YELLOW_500).into();
    div().debug_selector(move||id.into()).w_full().p(px(8.)).rounded(px(6.))
        .bg(surface.alpha(0.10)).border_1().border_color(surface.alpha(0.20)).flex().items_start().gap(px(8.))
        .child(div().mt(px(2.)).flex_shrink_0().child(Icon::new(IconName::TriangleAlert).size(px(14.)).text_color(surface)))
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
            .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(yellow).child(title))
            .child(div().text_size(px(12.)).text_color(ui.muted_foreground).child(hint)))
}

pub(super) fn subpanel_link_row<V: 'static>(
    id: &'static str,
    ui: &UiTokens,
    label: String,
    badge: Option<String>,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let hover_bg = ui.secondary.alpha(0.55);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let primary = ui.primary;
    let activate = std::rc::Rc::new(on_click);
    let activate_key = activate.clone();

    div()
        .id(id)
        .debug_selector(move||id.to_string())
        .role(Role::Button).aria_label(label.clone()).focusable().tab_index(0)
        .w_full()
        .min_h(px(36.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(RADIUS_MD))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .on_click(cx.listener(move |v, _, w, cx| activate(v, w, cx)))
        .on_key_down(cx.listener(move |view, event: &gpui_kit::KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                activate_key(view, window, cx);
            }
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(Icon::new(IconName::Plus).size(px(14.0)).text_color(muted))
                .child(label),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .when_some(badge, |this, text| {
                    this.child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(9999.0))
                            .bg(primary.alpha(0.12))
                            .text_color(primary)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(text),
                    )
                })
                .child(Icon::new(IconName::ChevronRight).size(px(14.0)).text_color(muted)),
        )
}

// ---------------------------------------------------------------------------
// 1. Official `HostDetailsPanel` (`420px`, ALL 24 NcSectionCard Sections)
// ---------------------------------------------------------------------------

pub(super) fn effective_host_form_theme(
    aside: &HostAsideView<'_>,
    draft: &HostAsideInteractiveState,
    cx: &App,
) -> String {
    if let Some(theme) = draft.terminal_theme.as_ref().filter(|id| !id.is_empty()) {
        return theme.clone();
    }
    let group = netcatty_domain::host_tree::ancestor_group_paths(aside.selected_group)
        .into_iter()
        .rev()
        .find_map(|path| {
            let group = aside.group_configs.iter().find(|group| {
                netcatty_domain::host_tree::normalize_group_path(&group.path) == path
            })?;
            if group.theme_override == Some(false) {
                None
            } else {
                group.theme.as_ref()
            }
        });
    group
        .filter(|id| !id.is_empty())
        .cloned()
        .unwrap_or_else(|| {
            // HostDetailsPanel receives the persisted theme ID. Following the UI
            // theme affects live terminals only, not the inherited form default.
            netcatty_terminal::themes::GlobalTerminalAppearance::current(cx).terminal_theme_id
        })
}

/// Official `HostDetailsPanel` inline aside (`420px`, `border-l border-border/60`).
pub fn render_host_details_aside<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    aside: &HostAsideView<'_>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tokens=&tokens.security_surface();
    let ui = to_ui_tokens(tokens);
    let draft = HostAsideInteractiveState::snapshot(input_owner, cx);

    if let Some(sub) = aside.sub_panel {
        return render_host_sub_panel(input_owner, tokens, &ui, sub, aside, &draft, None, on_action, cx)
            .into_any_element();
    }

    let messages = netcatty_ui::i18n::Messages::current(cx);
    let title = if aside.editing_host_id.is_some() {
        messages.text("hostDetails.title.details")
    } else {
        messages.text("hostDetails.title.new")
    };

    let on_close = on_action.clone();
    let on_test_conn = on_action.clone();
    let on_save_header = on_action.clone();
    let on_save_footer = on_action.clone();
    let on_select_proto = on_action.clone();

    let primary = HostAsideInteractiveState::editor_protocol(aside.protocol);
    let tab = draft.active_protocol_tab.unwrap_or(primary);
    let enabled = draft.enabled_host_protocols(primary);
    let tab_enabled = enabled.contains(&tab);
    let builtin = !aside.plugin.is_some_and(|d|d.read(cx).active);
    let is_ssh = builtin && tab_enabled && tab == HostProtocol::Ssh;
    let is_telnet = builtin && tab_enabled && tab == HostProtocol::Telnet;
    let is_remote_desktop = builtin && tab_enabled && matches!(tab, HostProtocol::Rdp | HostProtocol::Vnc);
    let companion = tab_enabled && tab != HostProtocol::Ssh && enabled.contains(&HostProtocol::Ssh);
    let port_row_label = match tab {
        HostProtocol::Rdp => messages.text("hostDetails.rdp.portLabel"),
        HostProtocol::Vnc => messages.text("hostDetails.vnc.portLabel"),
        HostProtocol::Telnet => messages.text("hostDetails.telnetOn"),
        _ => "SSH on",
    };
    let effective_primary = if draft.default_connect_action == "Telnet"
        || (draft.default_connect_action == "Ask every time"
            && draft.default_protocol_before_ask == Some(HostProtocol::Telnet))
    {
        HostProtocol::Telnet
    } else {
        primary
    };
    let test_protocol = if is_remote_desktop { Some(tab) } else { draft.legacy_primary_desktop };
    let header_actions = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .when(builtin && effective_primary != HostProtocol::Telnet, |this| {
            this.child(
                NcButton::new("host-aside-test-btn", &ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::IconSm)
                    .icon(IconName::PlugZap)
                    .accessibility_label(crate::chrome::i18n::Messages::current(cx).text("hostConnectionTest.title"))
                    .disabled(!aside.can_save)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        on_test_conn(
                            view,
                            VaultAction::TestHostConnection(test_protocol),
                            window,
                            cx,
                        );
                    })),
            )
        })
        .child(
            NcButton::new("host-aside-save-check", &ui)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::IconSm)
                .icon(IconName::Check)
                .accessibility_label(messages.text("hostDetails.saveAria"))
                .disabled(!aside.can_save)
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_save_header(view, VaultAction::SaveHostAside, window, cx);
                })),
        );

    let footer = NcButton::new("host-aside-save-footer", &ui)
        .variant(NcButtonVariant::Default)
        .size(NcButtonSize::Default)
        .label(messages.text("common.save"))
        .accessibility_label(messages.text("hostDetails.saveAria"))
        .full_width()
        .disabled(!aside.can_save)
        .on_click(cx.listener(move |view, _, window, cx| {
            on_save_footer(view, VaultAction::SaveHostAside, window, cx);
        }));

    let (card_general, card_address, card_credentials, card_connect_behavior, enabled_count, group_defaults) = build_host_top_cards(
        input_owner, ui, aside, &draft, primary, tab, &enabled, tab_enabled,
        is_ssh, is_remote_desktop, companion, port_row_label, effective_primary,
        on_action.clone(), cx,
    );
    // ----- Card 6: Color & Icon (HostIconPicker) -----
    let on_icon = on_action.clone();
    let card_color_icon = NcSectionCard::new(netcatty_ui::i18n::Messages::current(cx).text("hostDetails.icon.sectionTitle"), &ui)
        .icon(IconName::Shapes)
        .help_text(netcatty_ui::i18n::Messages::current(cx).text("hostDetails.icon.desc"))
        .child(render_host_icon_picker(
            tokens,
            aside.distro,
            aside.manual_brand,
            matches!(aside.protocol, HostProtocol::Rdp | HostProtocol::Vnc) && !draft.has_ssh_protocol,
            aside.icon_picker,
            move |v, icon_act, w, cx| on_icon(v, VaultAction::HostIcon(icon_act), w, cx),
            cx,
        ));

    // ----- Card 7: Remote Desktop Options -----
    let card_remote_desktop = NcSectionCard::new(messages.text("hostDetails.remoteDesktop.sectionTitle"), &ui)
        .icon(IconName::Monitor)
        .child(desktop_settings::render(input_owner, &draft.desktop, tab, true, &group_defaults, &ui, cx));

    // ----- Card 9: Notes -----
    let card_notes = host_notes::HostNotes {
        owner: input_owner, surface: host_notes::Surface::Host, ui, visible: draft.notes_visible, preview: draft.notes_preview,
    };

    // ----- Card 10: Appearance (matches `electron-new-host-aside-mid.png`!) -----
    let on_open_theme = on_action.clone();
    let global = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
    let telnet_theme = companion && tab == HostProtocol::Telnet;
    let theme_button = if telnet_theme {
        "host-aside-telnet-theme"
    } else {
        "host-aside-open-theme"
    };
    let theme_panel = if telnet_theme {
        HostAsideSubPanel::TelnetTheme
    } else {
        HostAsideSubPanel::TerminalTheme
    };
    let displayed_theme = telnet_theme
        .then(|| draft.companion_telnet_theme.clone())
        .flatten()
        .unwrap_or_else(|| effective_host_form_theme(aside, &draft, cx));
    let selected = global.find_theme(&displayed_theme);
    let selected_bg = selected.as_ref().and_then(|t| netcatty_terminal::themes::parse_hex_hsla(&t.background)).unwrap_or_else(|| rgb(0x100f0f).into());
    let prompt_color = selected.as_ref().and_then(|t| netcatty_terminal::themes::parse_hex_hsla(&t.ansi[2])).unwrap_or_else(|| rgb(0xcecdc3).into());
    let card_appearance = NcSectionCard::new(messages.text("hostDetails.section.appearance"), &ui)
        .icon(IconName::Palette)
        .child(div().flex().items_center().gap(px(4.0)).p(px(8.)).rounded(px(8.)).bg(ui.secondary.alpha(0.5)).hover(move |row| row.bg(ui.secondary))
            .child(div().id(theme_button).debug_selector(move || theme_button.into()).flex_1().flex().items_center().gap(px(12.0))
                .cursor_pointer().min_w_0()
                .child(div().w(px(48.)).h(px(32.)).flex_none().rounded(px(6.)).border_1().border_color(ui.border.alpha(0.6)).bg(selected_bg).flex().items_center().justify_center().font_family("monospace").text_size(px(6.)).text_color(prompt_color).child("$"))
                .child(div().debug_selector(|| format!("host-theme-{displayed_theme}")).truncate().flex_1().text_size(px(14.)).child(selected.map(|t| t.name).unwrap_or_else(||"Flexoki Dark".into())))
                .on_click(cx.listener(move |v, _, w, cx| on_open_theme(v, VaultAction::OpenHostAsideSubPanel(theme_panel), w, cx))))
            .when(if telnet_theme {draft.companion_telnet_theme.is_some()} else {draft.terminal_theme.is_some()}, |row| row.child(override_reset("host-theme-reset", messages.text("common.useGlobal"), NcButtonSize::IconSm, &ui).on_click(move |_, window, cx| {
                    HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| {if telnet_theme {s.companion_telnet_theme = None} else {s.terminal_theme = None; s.theme_edited = true;}});
                    window.refresh();
                }))))
        .child(help_setting_row(
            &ui,
            messages.text("vault.groups.details.fontSize"),
            None,
            font_size::FontSize { group: false, ui },
        ))
        .child(
            NcRegisteredInput::new(
                KEY_HOST_FONT_FAMILY,
                "",
                messages.text("vault.groups.details.fontFamily"),
                &ui,
            )
            .size(NcInputSize::Sm),
        );

    let mosh = draft.mosh_enabled.or(group_defaults.mosh_enabled).unwrap_or(false);
    let et = draft.et_enabled.or(group_defaults.et_enabled).unwrap_or(false);
    let plain_ssh = is_ssh && !matches!(aside.protocol, HostProtocol::Mosh | HostProtocol::Et) && !mosh && !et;
    let x11 = draft.x11_forwarding.or(group_defaults.x11_forwarding).unwrap_or(false);
    // ----- Card 11: Mosh (matches `electron-new-host-aside-mid.png`!) -----
    let card_mosh = NcSectionCard::new("Mosh", &ui)
        .icon(IconName::Wifi)
        .child(help_setting_row(
            &ui,
            "Mosh",
            None,
            roaming::toggle(input_owner, HostProtocol::Mosh, draft.mosh_enabled, group_defaults.mosh_enabled, &ui, messages),
        ))
        .when(mosh, |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        NcRegisteredInput::new(
                            KEY_HOST_MOSH_PORTS,
                            "60000:61000",
                            "UDP Port Range (e.g. 60000:61000)",
                            &ui,
                        )
                        .size(NcInputSize::Sm)
                        .monospace(true),
                    )
                    .child(
                        NcRegisteredInput::new(
                            KEY_HOST_MOSH_SERVER,
                            "",
                            "mosh-server path (default: mosh-server)",
                            &ui,
                        )
                        .size(NcInputSize::Sm)
                        .monospace(true),
                    ),
            )
        });

    // ----- Card 12: EternalTerminal (matches `electron-new-host-aside-mid.png`!) -----
    let card_et = NcSectionCard::new("EternalTerminal", &ui)
        .icon(IconName::Wifi)
        .child(help_setting_row(
            &ui,
            "EternalTerminal",
            None,
            roaming::toggle(input_owner, HostProtocol::Et, draft.et_enabled, group_defaults.et_enabled, &ui, messages),
        ))
        .when(et, move |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(help_setting_row(
                        &ui,
                        messages.text("hostDetails.et.port"),
                        Some(messages.text("hostDetails.et.port.desc")),
                        div().w(px(92.0)).child(
                            NcRegisteredInput::new(KEY_HOST_ET_PORT, "2022", "2022", &ui)
                                .size(NcInputSize::Sm)
                                .monospace(true),
                        ),
                    )),
            )
        });

    let agent_supported = matches!(draft.login_method, "Automatic" | "SSH Key");
    let agent_enabled = agent_supported && draft.use_system_ssh_agent;
    let card_sys_agent = NcSectionCard::new(messages.text("hostDetails.section.systemSshAgent"), &ui)
        .icon(IconName::Key)
        .child(help_setting_row(
            &ui, messages.text("hostDetails.systemSshAgent"),  Some(messages.text("hostDetails.systemSshAgent.desc")),
            NcSwitch::new("host-aside-sys-agent-toggle", agent_enabled, &ui)
                .size(NcSwitchSize::Compact).disabled(!agent_supported)
                .on_change(|next, w, cx| {
                    if next && netcatty_domain::ssh_auth::is_agent_none(Some(&UiInputRegistry::value(w.window_handle().window_id(), KEY_HOST_AGENT_SOCK,cx))) {
                        UiInputRegistry::set_value(KEY_HOST_AGENT_SOCK,"",w,cx);
                    }
                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                        s.use_system_ssh_agent = next;
                        s.agent_login_edit = AgentLoginEdit::Toggle;
                    });
                }),
        ))
        .when(agent_enabled, move |card| card
            .child(help_setting_row(
                &ui, messages.text("hostDetails.systemSshAgent.socket"),  Some(messages.text("hostDetails.systemSshAgent.socket.desc")),
                div().debug_selector(|| "host-agent-socket-input".into()).w(px(176.0)).child(NcRegisteredInput::new(KEY_HOST_AGENT_SOCK, "", "$SSH_AUTH_SOCK", &ui)
                    .size(NcInputSize::Sm).monospace(true)),
            ))
            .child(help_setting_row(
                &ui, messages.text("hostDetails.systemSshAgent.identitiesOnly"),  Some(messages.text("hostDetails.systemSshAgent.identitiesOnly.desc")),
                NcSwitch::new("host-aside-only-cfg-keys",draft.only_use_configured_keys,&ui)
                    .size(NcSwitchSize::Compact)
                    .on_change(move |next,_,cx| HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.only_use_configured_keys = next;
                        s.agent_login_edit = AgentLoginEdit::Directive;
                    })),
            ))
        );

    let card_sys_agent=card_sys_agent.when(agent_enabled && aside.login_agent_available==Some(false),|card|card.child(agent_warning(
        "host-login-agent-unavailable",messages.text("hostDetails.systemSshAgent.notRunning"),messages.text("hostDetails.systemSshAgent.notRunningHint"),&ui)));
    // ----- Card 14: SSH Agent (Agent Forwarding, matches `mid.png`!) -----
    let card_agent_fwd = NcSectionCard::new(messages.text("hostDetails.section.agentForwarding"), &ui)
        .icon(IconName::ArrowRight)
        .child(help_setting_row(
            &ui, messages.text("hostDetails.agentForwarding"),  Some(messages.text("hostDetails.agentForwarding.desc")),
            NcSwitch::new("host-aside-agent-fwd", draft.forward_ssh_agent, &ui)
                .size(NcSwitchSize::Compact)
                .on_change(move |next, _, cx| {
                    HostAsideInteractiveState::update(input_owner, cx, |s| s.forward_ssh_agent = next);
                }),
        ));

    let card_agent_fwd=card_agent_fwd.when(draft.forward_ssh_agent && aside.forwarding_agent_available==Some(false),|card|card.child(agent_warning(
        "host-forwarding-agent-unavailable",messages.text("hostDetails.agentForwarding.agentNotRunning"),messages.text("hostDetails.agentForwarding.agentNotRunningHint"),&ui)));
    // ----- Card 15: X11 Forwarding -----
    let card_x11 = NcSectionCard::new(messages.text("hostDetails.section.x11Forwarding"), &ui)
        .icon(IconName::Monitor)
        .child(help_setting_row(
            &ui,
            messages.text("hostDetails.x11Forwarding"),
            Some(messages.text("hostDetails.x11Forwarding.desc")),
            NcSwitch::new("host-aside-x11-toggle", x11, &ui)
                .size(NcSwitchSize::Compact)
                .on_change(move |next, _, cx| {
                    HostAsideInteractiveState::update(input_owner, cx, |s| s.x11_forwarding = Some(next));
                }),
        ))
        .when(x11, move |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        NcRegisteredInput::new(
                            KEY_HOST_X11_DISPLAY,
                            "",
                            messages.text("settings.terminal.connection.x11Display.placeholder"),
                            &ui,
                        )
                        .size(NcInputSize::Sm)
                        .monospace(true),
                    ),
            )
        });

    // ----- Card 17: SSH Algorithms -----
    let card_algorithms = ssh_algorithms::card(input_owner, &draft.ssh_algorithms, &group_defaults, false, &ui, cx);

    // ----- Card 18: Terminal Behavior -----
    let timestamps_label = messages.text("hostDetails.lineTimestamps");
    let mut timestamps = NcSwitch::new(
        "host-show-line-timestamps",
        draft.show_line_timestamps.unwrap_or(false),
        &ui,
    )
    .on_change(move |enabled, _, cx| HostAsideInteractiveState::update(input_owner, cx, |draft| {
        draft.show_line_timestamps = Some(enabled);
    }));
    if let Some(focus) = draft.show_line_timestamps_focus.clone() {
        timestamps = timestamps.labelled_focus(focus, timestamps_label);
    }
    let card_terminal_behavior = NcSectionCard::new(messages.text("hostDetails.section.terminalBehavior"), &ui)
        .icon(IconName::SquareTerminal)
        .child(help_setting_row(
            &ui,
            timestamps_label,
            Some(messages.text("hostDetails.lineTimestamps.desc")),
            timestamps,
        ));
    let card_device_type = host_device::card(input_owner, &draft, group_defaults.device_type.as_deref(), plain_ssh, &ui, messages);
    let card_terminal_behavior = card_terminal_behavior.when(is_ssh, |card| {
        card.child(host_device::external_editor(
            input_owner, draft.external_editor_shell_integration, aside.external_editor_global_setup, &ui, messages,
        ))
    });
    let card_terminal_behavior = card_terminal_behavior.when(plain_ssh, |card| {
        let label = messages.text("hostDetails.sshInputCompatibility");
        let mut input_mode = NcSwitch::new("host-ssh-input-compatibility", draft.ssh_input_compatibility, &ui)
            .on_change(move |enabled, _, cx| HostAsideInteractiveState::update(input_owner, cx, |draft| {
                draft.ssh_input_compatibility = enabled;
            }));
        if let Some(focus) = draft.ssh_input_compatibility_focus.clone() {
            input_mode = input_mode.labelled_focus(focus, label);
        }
        card.child(help_setting_row(
            &ui, label, Some(messages.text("hostDetails.sshInputCompatibility.desc")), input_mode,
        ))
        .child(div().text_size(px(12.)).line_height(px(16.)).text_color(ui.muted_foreground)
            .child(messages.text("hostDetails.sshInputCompatibility.reconnect")))
    });
    let card_terminal_behavior = host_device::backspace(
        card_terminal_behavior, input_owner, &draft, group_defaults.backspace_behavior.as_deref(), &ui, messages,
    );

    let timing_input = |key, label, range, width| {
        // Standalone subpanels may render before the host draft is hydrated.
        UiInputRegistry::input(input_owner, key, cx).map(|input| {
            crate::ui_bridge::bounded_integer_control(key, &input, range, messages.text(label), width,
                NcInputSize::Compact, &ui)
        })
    };
    let card_keepalive = NcSectionCard::new(messages.text("hostDetails.section.keepalive"), &ui)
        .icon(IconName::HeartPulse)
        .child(help_setting_row(&ui, messages.text("hostDetails.keepalive.override"),
            Some(messages.text("hostDetails.keepalive.desc")),
            NcSwitch::new("host-keepalive-override", draft.keepalive_override == Some(true), &ui)
                .size(NcSwitchSize::Standard)
                .on_change(move |on, _, cx| HostAsideInteractiveState::update(input_owner, cx, |draft| {
                    draft.keepalive_override = Some(on);
                    draft.keepalive_activated |= on;
                })),
        ))
        .when(draft.keepalive_override == Some(true), |card| {
            let interval = UiInputRegistry::value(input_owner, KEY_HOST_KEEPALIVE_SEC, cx);
            card.child(div().flex().flex_col().gap(px(8.)).pt(px(4.))
                .child(help_setting_row(&ui, messages.text("hostDetails.keepalive.interval"), None,
                    div().children(timing_input(KEY_HOST_KEEPALIVE_SEC, "hostDetails.keepalive.interval", 0..=3600, 96.))))
                .child(help_setting_row(&ui, messages.text("hostDetails.keepalive.countMax"), None,
                    div().children(timing_input(KEY_HOST_KEEPALIVE_COUNT, "hostDetails.keepalive.countMax", 1..=100, 96.))))
                .when(interval == "0", |body| body.child(div().debug_selector(|| "host-keepalive-disabled".into())
                    .pl(px(4.)).text_size(px(12.)).text_color(ui.muted_foreground)
                    .child(messages.text("hostDetails.keepalive.disabledHint")))))
        });
    let card_timeouts = NcSectionCard::new(messages.text("hostDetails.section.sshTimeouts"), &ui)
        .icon(IconName::Timer)
        .child(help_setting_row(&ui, messages.text("hostDetails.sshTimeouts.tcpConnect"),
            Some(messages.text("hostDetails.sshTimeouts.tcpConnect.desc")), div().children(timing_input(KEY_HOST_CONNECT_TIMEOUT, "hostDetails.sshTimeouts.tcpConnect", 1..=3600, 80.))))
        .child(help_setting_row(&ui, messages.text("hostDetails.sshTimeouts.authReady"),
            Some(messages.text("hostDetails.sshTimeouts.authReady.desc")), div().children(timing_input(KEY_HOST_AUTH_TIMEOUT, "hostDetails.sshTimeouts.authReady", 1..=3600, 80.))));

    // ----- Card 21: Proxy via Hosts (Jump Hosts, matches `bottom.png`!) -----
    let card_jump_hosts = jump_chain::section(input_owner, &draft, &ui, on_action.clone(), cx);

    // ----- Card 22: Proxy via HTTP/SOCKS5/Command (matches `bottom.png`!) -----
    let card_proxy = proxy::host::card(input_owner, &draft, &ui, on_action.clone(), cx);

    // ----- Card 23: Environment Variables (matches `bottom.png`!) -----
    let card_env = env_vars::section(
        "host-aside-open-env",
        input_owner,
        draft.env_vars.as_deref().unwrap_or_default(),
        &ui,
        on_action.clone(),
        cx,
    );

    // ----- Card 24: Startup Command (matches `bottom.png`!) -----
    use netcatty_domain::models::MultiLineRunMode;
    let inherited_mode = group_defaults.startup_command_run_mode.unwrap_or(MultiLineRunMode::Paste);
    let current_mode = draft.multiline_run_mode.unwrap_or(inherited_mode);
    let line_delay = messages.text("hostDetails.startupCommand.runMode.lineDelay");
    let paste = messages.text("hostDetails.startupCommand.runMode.paste");
    let card_startup = NcSectionCard::new(messages.text("hostDetails.startupCommand"), &ui)
        .icon(IconName::SquareTerminal)
        .help_text(messages.text("hostDetails.startupCommand.help"))
        .child(
            NcRegisteredTextarea::new(
                KEY_HOST_STARTUP_CMD,
                "",
                group_defaults.startup_command.clone().unwrap_or_else(|| messages.text("hostDetails.startupCommand.placeholder").to_owned()),
                &ui,
            )
            .monospace(true)
            .min_h(80.0),
        )
        .child(help_setting_row(
            &ui,
            messages.text("hostDetails.startupCommand.runMode"),
            Some(messages.text("hostDetails.startupCommand.runMode.help")),
            div().w(px(180.)).child(host_choice(
                "host-aside-multiline-run",
                32.,
                if current_mode == MultiLineRunMode::LineDelay { "lineDelay" } else { "paste" }.into(),
                vec![("lineDelay".into(), line_delay.into()), ("paste".into(), paste.into())],
                &ui,
                move |val, _, cx| {
                    let mode = if val == "lineDelay" { MultiLineRunMode::LineDelay } else { MultiLineRunMode::Paste };
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.multiline_run_mode = (mode != inherited_mode).then_some(mode);
                    });
                },
            ).menu_width(190.)),
        ));

    let live_aside_w = aside.width;
    let mut panel = NcAsidePanel::new("host-details-panel", title, &ui).layout(aside.layout).track_scroll(aside.content_scroll)
        .width(live_aside_w)
        .header_actions(header_actions)
        .footer(footer)
        .on_close(cx.listener(move |view, _, window, cx| {
            on_close(view, VaultAction::CloseAside, window, cx);
        }))
        // 1. General
        .child(card_general)
        .when_some(aside.plugin, |view, draft| view.child(plugin_connection::render(draft, &ui, cx)))
        // 2. Address
        .when(builtin, |view| view.child(card_address).child(card_credentials))
        // 4. Connect Behavior
        .when(builtin && enabled_count > 1,|view|view.child(card_connect_behavior));

    if is_ssh {
        panel = panel.child(sftp_options::section(
            input_owner, &ui, &draft, !aside.password_input.read(cx).value().is_empty(), messages,
        ));
    }

    // 6. Color & Icon
    if builtin { panel = panel.child(card_color_icon); }

    // 7. Remote Desktop Options (RDP / VNC)
    if is_remote_desktop && (primary.is_remote_desktop() || draft.legacy_primary_desktop.is_some()) {
        panel = panel.child(card_remote_desktop);
    }

    if (is_ssh || is_telnet) && connect_scripts::has_scripts(aside.scripts) {
        panel = panel.child(connect_scripts::section(input_owner, aside, &draft, &ui, cx));
    }
    // 9. Notes + 10. Appearance
    panel = panel.child(card_notes);
    if is_ssh || is_telnet {
        panel = panel.child(card_appearance);
    }

    // 11-24. Protocol-Aware Advanced Sections (`HostDetailsAdvancedSections.tsx:103-126`, `02c-126`)
    let (show_jump_hosts, show_proxy) =
        protocol_shows_jump_hosts_and_proxy(is_ssh, is_telnet, is_remote_desktop);
    if is_ssh {
        panel = panel
            .child(card_mosh)
            .child(card_et)
            .child(card_sys_agent)
            .child(card_agent_fwd)
            .when(plain_ssh && effective_primary == HostProtocol::Ssh, |panel| panel.child(card_x11))
            .child(card_device_type)
            .child(card_algorithms)
            .child(card_terminal_behavior)
            .child(card_keepalive)
            .child(card_timeouts)
            .when(show_jump_hosts, |panel| panel.child(card_jump_hosts))
            .when(show_proxy, |panel| panel.child(card_proxy))
            .child(card_env)
            .child(card_startup);
    } else if is_telnet {
        panel = panel
            .child(card_device_type)
            .child(card_terminal_behavior)
            .when(show_proxy, |panel| panel.child(card_proxy))
            .child(card_startup);
    } else if is_remote_desktop {
        panel = panel
            .when(show_jump_hosts, |panel| panel.child(card_jump_hosts))
            .when(show_proxy, |panel| panel.child(card_proxy));
    }

    panel.into_any_element()
}

/// Protocol visibility rules for Jump Hosts (`isSsh || isRemoteDesktop`) and Proxy
/// (`isSsh || isTelnet || isRemoteDesktop`) matching `HostDetailsAdvancedSections.tsx:103-126` (`02c-126`).
pub(super) const fn protocol_shows_jump_hosts_and_proxy(
    is_ssh: bool,
    is_telnet: bool,
    is_remote_desktop: bool,
) -> (bool, bool) {
    (
        is_ssh || is_remote_desktop,
        is_ssh || is_telnet || is_remote_desktop,
    )
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn host_details_jump_hosts_and_proxy_protocol_gating_matches_electron() {
    assert_eq!(protocol_shows_jump_hosts_and_proxy(true, false, false), (true, true));
    assert_eq!(protocol_shows_jump_hosts_and_proxy(false, false, true), (true, true));
    assert_eq!(protocol_shows_jump_hosts_and_proxy(false, true, false), (false, true));
    assert_eq!(protocol_shows_jump_hosts_and_proxy(false, false, false), (false, false));
}

// ---------------------------------------------------------------------------
// 2. All 7 Interactive Stacked Sub-Panels (`NcAsidePanel` with `show_back`)
// ---------------------------------------------------------------------------

