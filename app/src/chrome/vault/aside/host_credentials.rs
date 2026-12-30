use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn build_host_top_cards<V: 'static>(
    input_owner: gpui_kit::WindowId,
    ui: UiTokens,
    aside: &HostAsideView<'_>,
    draft: &HostAsideInteractiveState,
    _primary: HostProtocol,
    tab: HostProtocol,
    enabled: &[HostProtocol],
    tab_enabled: bool,
    is_ssh: bool,
    is_remote_desktop: bool,
    companion: bool,
    port_row_label: &'static str,
    _effective_primary: HostProtocol,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> (NcSectionCard, NcSectionCard, NcSectionCard, NcSectionCard, usize, netcatty_domain::models::GroupConfig) {
    let on_select_proto = on_action.clone();
    let messages = netcatty_ui::i18n::Messages::current(cx);
    // ----- Card 1: General -----
    let card_general = NcSectionCard::new(messages.text("hostDetails.section.general"), &ui)
        .icon(IconName::Settings2)
        .child(NcInput::new(aside.label_input, &ui).size(NcInputSize::HostField))
        .child(div().w_full().flex().items_center().gap(px(8.))
            .child(icon_square_box(&ui, IconName::FolderPlus).debug_selector(|| "host-group-icon".into()))
            .child(div().flex_1().min_w_0().child(group_picker::GroupPicker::new(
                group_picker::GroupField::Host, aside.selected_group, aside.available_groups, &ui, on_action.clone(), cx))))
        .child(div().w_full().flex().items_center().gap(px(8.))
            .child(icon_square_box(&ui, IconName::Tag).debug_selector(|| "host-tags-icon".into()))
            .child(div().flex_1().min_w_0().child(tag_picker::TagPicker {
                id: "host-aside-tags-combo", placeholder: messages.text("hostDetails.addTag"), create_text: messages.text("hostDetails.createTag"), tags: draft.tags.clone(), known_tags: draft.known_tags.clone(), ui,
            })));

    // ----- Card 2: Address -----
    let card_address = NcSectionCard::new(messages.text("hostDetails.section.address"), &ui)
        .icon(IconName::MapPin)
        .child(
            NcInput::new(aside.hostname_input, &ui).size(NcInputSize::HostField),
        );

    // ----- Card 3: Port & Credentials -----
    let enabled_count = enabled.len();
    let group_defaults = netcatty_domain::host_tree::inherited_group_config(aside.selected_group, aside.group_configs);
    let protocol_bar = div()
        .id("host-aside-protocol-bar")
        .role(Role::RadioGroup)
        .aria_label(messages.text("hostDetails.protocol.label"))
        .debug_selector(|| "host-aside-protocol-bar".into())
        .w_full()
        .flex()
        .p(px(4.))
        .gap(px(4.))
        .rounded(px(netcatty_ui::tokens::RADIUS_LG))
        .bg(ui.secondary.alpha(0.6))
        .children(
            [
                HostProtocol::Ssh,
                HostProtocol::Rdp,
                HostProtocol::Vnc,
                HostProtocol::Telnet,
            ]
            .map(|protocol| {
                let id = protocol.as_str();
                let label = protocol.badge_label();
                let active = protocol == tab;
                let enabled = enabled.contains(&protocol);
                let color = if active || enabled {
                    crate::chrome::protocol_visuals::protocol_colors(protocol).accent
                } else {
                    ui.muted_foreground.alpha(0.6)
                };
                let action = on_select_proto.clone();
                div()
                    .id(SharedString::from(format!("host-aside-protocol-bar-{id}")))
                    .debug_selector(move || format!("host-aside-protocol-bar-{id}"))
                    .focusable()
                    .tab_index(0)
                    .role(Role::RadioButton)
                    .aria_toggled(active.into())
                    .aria_label(label)
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .rounded(px(RADIUS_MD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .text_size(px(12.))
                    .line_height(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .text_color(ui.muted_foreground)
                    .when(active, |el| el.bg(ui.background).text_color(ui.foreground))
                    .when(!active, |el| el.hover(|st| st.text_color(ui.foreground)))
                    .child(crate::chrome::protocol_visuals::render_protocol_icon(
                        protocol, 13., color,
                    ))
                    .child(div().truncate().child(label))
                    .when(enabled && enabled_count > 1, |el| {
                        el.child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(
                            if draft.default_connect_action.eq_ignore_ascii_case(label) {
                                ui.primary
                            } else {
                                ui.muted_foreground.alpha(0.45)
                            },
                        ))
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        action(view, VaultAction::SelectAsideProtocol(protocol), window, cx)
                    }))
            }),
        );
    let mut card_credentials =
        NcSectionCard::new(messages.text("hostDetails.section.portCredentials"), &ui)
            .icon(IconName::KeyRound)
            .child(protocol_bar);
    if tab_enabled {
        let port_key = match tab {
            HostProtocol::Telnet => Some(KEY_TELNET_PORT),
            HostProtocol::Rdp if companion => Some(KEY_RDP_PORT),
            HostProtocol::Vnc if companion => Some(KEY_VNC_PORT),
            _ => None,
        };
        let port_input = match port_key {
            Some(key) => NcRegisteredInput::new(key, "", tab.default_port().to_string(), &ui)
                .size(NcInputSize::HostPort)
                .monospace(true)
                .into_any_element(),
            None => NcInput::new(aside.port_input, &ui)
                .size(NcInputSize::HostPort)
                .monospace(!is_ssh)
                .into_any_element(),
        };
        let display = (tab == HostProtocol::Vnc)
            .then(|| {
                let value = port_key
                    .map(|key| UiInputRegistry::value(input_owner, key, cx))
                    .unwrap_or_else(|| aside.port_input.read(cx).value().to_string());
                let port = netcatty_domain::remote_desktop::parse_vnc_port_or_display(&value)
                    .or_else(|| (!value.trim().is_empty()).then_some(draft.desktop.vnc.port).flatten())
                    .or_else(|| group_defaults.vnc_config.as_ref().and_then(|v| v.port))
                    .unwrap_or(netcatty_domain::remote_desktop::DEFAULT_VNC_PORT);
                netcatty_domain::remote_desktop::format_vnc_display_number(port)
            })
            .flatten();
        let port_control = div()
            .when(is_remote_desktop, |el| el.w(px(176.)))
            .when(!is_remote_desktop, |el| el.w(relative(0.5)))
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(if is_remote_desktop { 6. } else { 8. }))
            .child(
                div()
                    .debug_selector(|| "host-port-input".into())
                    .flex_1()
                    .min_w_0()
                    .child(port_input),
            )
            .when_some(display, |row, display| {
                row.child(vnc_display_badge(&ui, display))
            })
            .when(!is_remote_desktop, |el| {
                el.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui.muted_foreground)
                        .child(messages.text("hostDetails.port")),
                )
            });
        let row = if is_remote_desktop {
            netcatty_ui::card::host_setting_row(&ui, port_row_label.into(), Some(IconName::Plug), None, port_control)
        } else {
            div()
                .w_full()
                .h(px(40.0))
                .px(px(4.))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Icon::new(IconName::Plug)
                                .size(px(14.0))
                                .text_color(ui.muted_foreground),
                        )
                        .child(
                            div()
                                .debug_selector(|| "host-port-label".into())
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui.foreground)
                                .child(port_row_label),
                        ),
                )

                .child(port_control)
        };
        card_credentials = card_credentials.child(row.debug_selector(|| "host-port-row".into()));
    }
    if is_ssh {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let authenticator_uri = UiInputRegistry::value(input_owner, KEY_HOST_TOTP_SECRET, cx);
        let has_authenticator = !authenticator_uri.trim().is_empty();
        let username_entity = aside.username_input.clone();
        let login_messages=netcatty_ui::i18n::Messages::current(cx);
        let login_hint = login_method_hint(login_messages, draft.login_method);
        let login_username = username_entity.clone();
        let clear_username = username_entity.clone();
        let clear_password = aside.password_input.clone();

        card_credentials = card_credentials
            .child(div().w_full().flex().flex_col().gap(px(8.)).child(help_setting_row(
                &ui, login_messages.text("hostDetails.auth.method"), Some(login_hint),
                div().w(px(128.)).child(host_choice("host-aside-login-method", 32.,draft.login_method.into(),
                    [("Automatic","hostDetails.auth.auto"),("Password","hostDetails.auth.passwordOnly"),("SSH Key","hostDetails.auth.key"),("Certificate","hostDetails.auth.certificate")]
                        .into_iter().map(|(k,label)|(k.to_string(),netcatty_ui::i18n::Messages::current(cx).text(label).to_string())).collect(),
                    &ui, move |val, window, cx| {
                            let chosen: &'static str = match val {
                                "Password" => "Password",
                                "SSH Key" => "SSH Key",
                                "Certificate" => "Certificate",
                                _ => "Automatic",
                            };
                            let prior = HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx);
                            if prior.login_method != chosen && login_username.read(cx).value().trim().is_empty() && !prior.effective_login_username.is_empty() {
                                login_username.update(cx, |s,cx| s.set_value(prior.effective_login_username.clone(), window, cx));
                            }
                            HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| {
                                if s.login_method != chosen {
                                    s.selected_identity_label = None;
                                    s.selected_identity_id = Some(String::new());
                                    s.selected_key_label = None;
                                    s.credential_picker.selected_key_id = None;
                                    s.credential_picker.selected_key_label = None;
                                    s.credential_picker.local_key_file_paths.clear();
                                    s.credential_picker.pending_reference = None;
                                    s.credential_picker.browse_request = None;
                                    s.use_system_ssh_agent = chosen == "Automatic";
                                    s.agent_login_edit = AgentLoginEdit::Toggle;
                                    if chosen == "Automatic" { s.only_use_configured_keys = false; }
                                }
                                match chosen {
                                    "SSH Key" => s.credential_picker.choose_type(SshCredentialType::Key),
                                    "Certificate" => s.credential_picker.choose_type(SshCredentialType::Certificate),
                                    _ => {s.credential_picker.selected_type=None;s.credential_picker.popover_open=false;s.credential_picker.new_key_file_path.clear();}
                                }
                                s.login_method = chosen;
                                s.open_menu = None;
                            });
                    })),
            ))
            .when(!draft.et_enabled.or(group_defaults.et_enabled).unwrap_or(false) && aside.protocol != HostProtocol::Et, move |section| section.child(help_setting_row(
                &ui, login_messages.text("hostDetails.auth.mfaFirst"),
                Some(login_messages.text("hostDetails.auth.mfaFirst.desc")),
                NcSwitch::new(
                    "host-aside-prefer-interactive",
                    draft.prefer_interactive_auth,
                    &ui,
                )
                .size(NcSwitchSize::Standard)
                .on_change(move |next, _, cx| {
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.prefer_interactive_auth = next;
                    });
                }),
            ))))
            .child(
                div().w_full().flex().flex_col().gap(px(8.)).mt(px(-2.))
                .child(login_identity::render(input_owner, aside,&draft,&ui,cx))
            .when(draft.selected_identity_id.as_deref().is_none_or(str::is_empty), |section|section.child(
                NcInput::new(aside.password_input, &ui)
                    .size(NcInputSize::HostField)
                    .mask_toggle(true),
            )
            .when(!aside.password_input.read(cx).value().is_empty(), move |section|section.child(help_setting_row(
                &ui,
                messages.text("hostDetails.password.save"),
                None,
                NcSwitch::new("host-aside-save-password", draft.save_password, &ui)
                    .size(NcSwitchSize::Compact)
                    .on_change(move |next, _, cx| {
                        HostAsideInteractiveState::update(input_owner, cx, |s| {
                            s.save_password = next;
                        });
                    }),
            ))))
            // Attached local key file path chips + selected Keychain key/cert pill
            .children(draft.credential_picker.local_key_file_paths.iter().filter(|_| draft.selected_identity_id.as_deref().is_none_or(str::is_empty) && draft.credential_picker.selected_key_id.is_none()).map(|path| {
                let p_remove = path.clone();
                div()
                    .w_full()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_MD))
                    .bg(ui.secondary.alpha(0.5))
                    .border_1()
                    .border_color(ui.border.alpha(0.60))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .overflow_hidden()
                    .child(
                        Icon::new(IconName::FileKey)
                            .size(px(14.0))
                            .text_color(ui.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.5))
                            .text_color(ui.foreground)
                            .child(path.clone()),
                    )
                    .child(
                        NcButton::new(
                            SharedString::from(format!("host-aside-rm-local-key-{path}")),
                            &ui,
                        )
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(IconName::Trash)
                        .on_click(move |_, _, cx| {
                            HostAsideInteractiveState::update(input_owner, cx, |s| {
                                s.credential_picker.remove_local_key_file(&p_remove);
                            });
                        }),
                    )
            }))
            .when_some(
                draft.credential_picker.selected_key_label.clone().or_else(|| draft.selected_key_label.clone())
                    .filter(|_| draft.selected_identity_id.as_deref().is_none_or(str::is_empty)),
                |this, key_label| {
                    this.child(
                        div()
                            .w_full()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(RADIUS_MD))
                            .bg(ui.secondary.alpha(0.5))
                            .border_1()
                            .border_color(ui.border.alpha(0.60))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .overflow_hidden()
                            .child(
                                Icon::new(IconName::Key)
                                    .size(px(14.0))
                                    .text_color(ui.muted_foreground),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ui.foreground)
                                    .child(key_label),
                            )
                            .child(
                                NcButton::new("host-aside-clear-selected-key", &ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::IconXs)
                                    .icon(IconName::X)
                                    .on_click(move |_, window, cx| {
                                        let prior=HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx);
                                        if clear_username.read(cx).value().trim().is_empty() && !prior.effective_login_username.is_empty() {
                                            clear_username.update(cx, |s,cx| s.set_value(prior.effective_login_username.clone(),window,cx));
                                        }
                                        let fallback=if clear_password.read(cx).value().is_empty() { "Automatic" } else { "Password" };
                                        HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| {
                                            if fallback != s.login_method {
                                                s.selected_identity_id = Some(String::new());
                                                s.selected_identity_label = None;
                                                s.credential_picker.local_key_file_paths.clear();
                                                s.use_system_ssh_agent = fallback == "Automatic";
                                                s.agent_login_edit = AgentLoginEdit::Toggle;
                                                if fallback == "Automatic" {s.only_use_configured_keys=false;}
                                            }
                                            s.login_method = fallback;
                                            s.credential_picker.clear_selected_key();
                                            s.credential_picker.cancel_local_key_file(true);
                                            s.selected_key_label = None;
                                        });
                                    }),
                            ),
                    )
                },
            )
            // 3-way SshCredentialPickerSection (`components/vault/SshCredentialPickerSection.tsx`, `02a-135..139`)
            .when(draft.selected_identity_id.as_deref().is_none_or(str::is_empty)
                && (draft.credential_picker.selected_key_id.is_none() || draft.credential_picker.selected_type.is_some()),
                |section|section.child(render_ssh_credential_picker_section(input_owner, &draft, &ui, cx)))
            )
            // TOTP / 2FA Set up row
            .child(help_setting_row(
                &ui,
                messages.text("hostDetails.totp.title"),

                Some(messages.text("hostDetails.totp.warning")),
                div().flex().items_center().gap(px(8.))
                    .when(has_authenticator, |row| row.child(authenticator::Preview { source: authenticator_uri, detailed: false, ui }))
                    .child(NcButton::new("host-aside-totp-setup", &ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Xs)
                    .label(messages.text(if has_authenticator { "hostDetails.totp.edit" } else { "hostDetails.totp.setup" }))
                    .on_click(|_, window, cx| authenticator::open(window, cx))),
            ));
    } else if is_remote_desktop && !companion {
        let (identity,user,password) = if tab == HostProtocol::Rdp {
            (KEY_RDP_IDENTITY,KEY_RDP_USER,KEY_RDP_PASSWORD)
        } else { (KEY_VNC_IDENTITY,KEY_VNC_USER,KEY_VNC_PASSWORD) };
        card_credentials = card_credentials.child(protocol_login::render(input_owner, identity,user,password, Some(aside),&draft,&ui,cx));
        if tab == HostProtocol::Rdp && draft.selected_identity_id.as_deref().is_none_or(str::is_empty) {
            card_credentials = card_credentials.child(netcatty_ui::card::host_setting_row(
                &ui, messages.text("hostDetails.rdp.domainLabel").into(), Some(IconName::Building2), None,
                div().w(px(176.)).child(NcInput::new(aside.domain_input,&ui).size(NcInputSize::HostField).height(px(32.))),
            ));
        }
    }

    if !tab_enabled {
        let can_add = enabled.contains(&HostProtocol::Ssh) || tab == HostProtocol::Ssh;
        let params = [("protocol", tab.badge_label())];
        let add = on_action.clone();
        let switch = on_action.clone();
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .when(can_add, |row| {
                row.child(
                    NcButton::new("host-protocol-add", &ui)
                        .size(NcButtonSize::Sm)
                        .variant(NcButtonVariant::Outline)
                        .icon(IconName::Plus)
                        .accessibility_label(
                            messages.format("hostDetails.protocol.addProtocol", &params),
                        )
                        .label(messages.format("hostDetails.protocol.addProtocol", &params))
                        .on_click(cx.listener(move |view, _, w, cx| {
                            add(view, VaultAction::EnableAsideProtocol(tab), w, cx)
                        })),
                )
            })
            .child(
                NcButton::new("host-protocol-only", &ui)
                    .size(NcButtonSize::Sm)
                    .variant(if can_add {
                        NcButtonVariant::Ghost
                    } else {
                        NcButtonVariant::Outline
                    })
                    .when(!can_add, |button| button.icon(IconName::Plus))
                    .accessibility_label(
                        messages.format("hostDetails.protocol.switchOnly", &params),
                    )
                    .label(messages.format("hostDetails.protocol.switchOnly", &params))
                    .on_click(cx.listener(move |view, _, w, cx| {
                        switch(view, VaultAction::SwitchOnlyAsideProtocol(tab), w, cx)
                    })),
            );
        card_credentials = card_credentials.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .rounded_lg()
                .border_1()
                .border_dashed()
                .border_color(ui.border.alpha(0.6))
                .px(px(12.))
                .py(px(20.))
                .gap(px(12.))
                .text_xs()
                .text_color(ui.muted_foreground)
                .child(messages.format("hostDetails.protocol.notEnabledDesc", &params))
                .child(actions),
        );
    }
    if companion || (tab_enabled && tab == HostProtocol::Telnet) {
        let (identity, user, password, target, share, tunnel) = match tab {
            HostProtocol::Rdp => (
                KEY_RDP_IDENTITY,
                KEY_RDP_USER,
                KEY_RDP_PASSWORD,
                Some(KEY_RDP_TARGET),
                draft.rdp_share_login,
                draft.rdp_tunnel,
            ),
            HostProtocol::Vnc => (
                KEY_VNC_IDENTITY,
                KEY_VNC_USER,
                KEY_VNC_PASSWORD,
                Some(KEY_VNC_TARGET),
                draft.vnc_share_login,
                draft.vnc_tunnel,
            ),
            _ => (
                KEY_TELNET_IDENTITY,
                KEY_TELNET_USER,
                KEY_TELNET_PASSWORD,
                None,
                false,
                false,
            ),
        };
        let mut fields = div().w_full().flex().flex_col().gap(px(8.));
        if let Some(target) = target {
            fields = fields.child(netcatty_ui::card::host_setting_row(
                &ui, messages.text("hostDetails.companion.tunnelViaSsh").into(), Some(IconName::Route), Some(messages.text("hostDetails.companion.tunnelViaSshDesc").into()),
                NcSwitch::new(
                    SharedString::from(format!("{}-tunnel", tab.as_str())),
                    tunnel,
                    &ui,
                )
                .on_change(move |next, _, cx| {
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        if tab == HostProtocol::Rdp {
                            s.rdp_tunnel = next
                        } else {
                            s.vnc_tunnel = next
                        }
                    })
                }),
            ));
            if tunnel {
                fields = fields.child(netcatty_ui::card::host_setting_row(
                    &ui, messages.text("hostDetails.companion.tunnelTargetHost").into(), Some(IconName::Globe), None,
                    group_protocols::desktop_text_input(input_owner, target, &ui, cx),
                ));
            }
            let inherited_login = if tab == HostProtocol::Rdp {
                group_defaults.rdp_config.as_ref().and_then(|r| r.identity_id.clone())
            } else {
                group_defaults.vnc_config.as_ref().and_then(|r| r.identity_id.clone())
            }.unwrap_or_default();
            fields = fields.child(netcatty_ui::card::host_setting_row(
                &ui,
                messages.text("hostDetails.companion.credentials.host").into(),
                Some(IconName::KeyRound), None,
                NcSwitch::new(
                    SharedString::from(format!("{}-host-credentials", tab.as_str())),
                    share,
                    &ui,
                )
                .on_change(move |next, w, cx| {
                    let preview = if next { "" } else { &inherited_login };
                    UiInputRegistry::set_value(identity, preview, w, cx);
                    UiInputRegistry::set_value(user, "", w, cx);
                    UiInputRegistry::set_value(password, "", w, cx);
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.reset_login_previews.insert(identity, preview.to_owned());
                        if tab == HostProtocol::Rdp {
                            s.rdp_share_login = next
                        } else {
                            s.vnc_share_login = next
                        }
                    })
                }),
            ));
        }
        if !share {
            fields = fields.child(protocol_login::render(input_owner,
                identity, user, password, None, &draft, &ui, cx,
            ));
        }
        if tab == HostProtocol::Telnet {
            fields = fields.child(choice::terminal_encoding(input_owner,
                draft.charset.as_deref(),
                group_defaults.charset.as_deref(),
                &ui,
                messages,
            ));
        }
        if tab == HostProtocol::Rdp {
            fields = fields.child(netcatty_ui::card::host_setting_row(
                &ui, messages.text("hostDetails.rdp.domainLabel").into(), Some(IconName::Building2), None,
                group_protocols::desktop_text_input(input_owner, KEY_RDP_DOMAIN, &ui, cx),
            ));
        }
        if is_remote_desktop {
            fields = fields.child(desktop_settings::render(input_owner,
                &draft.desktop,
                tab,
                false,
                &group_defaults,
                &ui,
                cx,
            ));
        }
        card_credentials = card_credentials.child(fields);
    }
    if enabled_count > 1 && tab_enabled {
        let remove = on_action.clone();
        card_credentials = card_credentials.child(
            div()
                .w_full()
                .flex()
                .justify_end()
                .border_t_1()
                .border_color(ui.border.alpha(0.4))
                .pt(px(8.))
                .child(
                    NcButton::new("host-protocol-remove", &ui)
                        .size(NcButtonSize::Xs)
                        .variant(NcButtonVariant::Ghost)
                        .icon(IconName::Trash)
                        .accessibility_label(messages.format(
                            "hostDetails.protocol.removeProtocol",
                            &[("protocol", tab.badge_label())],
                        ))
                        .label(messages.format(
                            "hostDetails.protocol.removeProtocol",
                            &[("protocol", tab.badge_label())],
                        ))
                        .on_click(cx.listener(move |view, _, w, cx| {
                            remove(view, VaultAction::RemoveAsideProtocol(tab), w, cx)
                        })),
                ),
        );
    }
    let mut connect_options: Vec<_> = enabled
        .iter()
        .map(|p| {
            (
                p.badge_label().to_owned(),
                messages.format(
                    "hostDetails.protocol.connectOptionDefault",
                    &[("protocol", p.badge_label())],
                ),
            )
        })
        .collect();
    connect_options.push((
        "Ask every time".into(),
        messages
            .text("hostDetails.protocol.connectOptionAsk")
            .to_owned(),
    ));
    let card_connect_behavior =
        NcSectionCard::new(messages.text("hostDetails.section.connectBehavior"), &ui)
            .icon(IconName::Plug)
            .child(help_setting_row(
                &ui,
                messages.text("hostDetails.protocol.doubleClick"),

                None,
                div().w(px(176.)).child(host_choice(
                    "host-aside-connect-action",
                    32.,
                    draft.default_connect_action.into(),
                    connect_options,
                    &ui,
                    move |val, _, cx| {
                        HostAsideInteractiveState::update(input_owner, cx, |s| {
                            if s.default_connect_action == val {
                                return;
                            }
                            s.connect_behavior_explicit = true;
                            if let Some(protocol) =
                                HostProtocol::from_name(&val.to_ascii_lowercase())
                            {
                                s.default_protocol_before_ask = Some(protocol);
                            s.legacy_primary_desktop = None;
                            }
                            s.default_connect_action = match val {
                                "SSH" => "SSH",
                                "RDP" => "RDP",
                                "VNC" => "VNC",
                                "Telnet" => "Telnet",
                                _ => "Ask every time",
                            };
                        })
                    },
                )),
            ));
    (card_general, card_address, card_credentials, card_connect_behavior, enabled_count, group_defaults)
}
