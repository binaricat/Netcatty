use super::*;

#[derive(Default)]
struct JumpCandidateScrollHandles(std::collections::HashMap<WindowId, UniformListScrollHandle>);
impl Global for JumpCandidateScrollHandles {}

pub(super) fn jump_candidate_scroll_handle(window_id: WindowId, cx: &mut App) -> UniformListScrollHandle {
    let handles = cx.default_global::<JumpCandidateScrollHandles>();
    if handles.0.len() > 32 && !handles.0.contains_key(&window_id) {
        handles.0.clear();
    }
    handles
        .0
        .entry(window_id)
        .or_insert_with(UniformListScrollHandle::new)
        .clone()
}

pub(super) fn restore_jump_button(
    id: &'static str, owner: WindowId, ui: &UiTokens, messages: netcatty_ui::i18n::Messages,
) -> impl IntoElement {
    override_reset(id, messages.text("common.useGroup"), NcButtonSize::IconXs, ui)
        .on_click(move |_, _, cx| {
            HostAsideInteractiveState::update(owner, cx, |s| {
                s.jump_overridden = false;
                s.jump_hops.clone_from(&s.group_jump_hops);
            });
        })
}

pub(super) fn render_host_sub_panel<V: 'static>(input_owner: gpui_kit::WindowId,
    _tokens: &NetcattyTokens,
    ui: &UiTokens,
    sub: HostAsideSubPanel,
    aside: &HostAsideView<'_>,
    draft: &HostAsideInteractiveState,
    group_path: Option<&str>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let on_back = on_action.clone();
    let on_close = on_action.clone();

    let m=netcatty_ui::i18n::Messages::current(cx);
    let body: AnyElement = match sub {
        HostAsideSubPanel::CreateGroup => {
            let on_pick_group = on_action.clone();
            let on_pop = on_action.clone();
            NcSectionCard::new(m.text("hostDetails.group.title"), ui)
                .icon(IconName::FolderPlus)
                .child(
                    NcRegisteredInput::new(
                        KEY_SUB_CREATE_GROUP_NAME,
                        "",
                        m.text("hostDetails.group.namePlaceholder"),
                        ui,
                    )
                    .size(NcInputSize::HostField),
                )
                .child(
                    NcButton::new("sub-create-group-apply", ui)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Sm)
                        .label(m.text("hostDetails.createGroup"))
                        .full_width()
                        .on_click(cx.listener(move |v, _, w, cx| {
                            let name = UiInputRegistry::value(w.window_handle().window_id(), KEY_SUB_CREATE_GROUP_NAME, cx)
                                .trim()
                                .to_string();
                            if !name.is_empty() {
                                on_pick_group(v, VaultAction::SelectAsideGroup(name), w, cx);
                                UiInputRegistry::set_value(KEY_SUB_CREATE_GROUP_NAME, "", w, cx);
                            }
                            on_pop(v, VaultAction::PopHostAsideSubPanel, w, cx);
                        })),
                )
                .into_any_element()
        }

        HostAsideSubPanel::Proxy => proxy::render(input_owner, draft, ui, aside.width, group_path.is_some(), on_action.clone(), cx),

        HostAsideSubPanel::JumpChain => jump_chain::panel(input_owner, draft, aside, group_path, ui, cx),

        HostAsideSubPanel::EnvVars => {
            let target = if let Some(path) = group_path {
                let name = UiInputRegistry::value(input_owner, KEY_GROUP_NAME, cx);
                if name.is_empty() { path.to_owned() } else { name }
            } else {
                let value = aside.label_input.read(cx).value();
                if value.is_empty() {
                    aside.hostname_input.read(cx).value().to_string()
                } else {
                    value.to_string()
                }
            };
            env_vars::body(
                input_owner,
                draft.env_vars.as_deref().unwrap_or_default(),
                &target,
                group_path.is_some(),
                ui,
                cx,
            ).into_any_element()
        }

        HostAsideSubPanel::TerminalTheme | HostAsideSubPanel::TelnetTheme => {
            let group = group_path.is_some();
            let companion = sub == HostAsideSubPanel::TelnetTheme;
            let store = cx.try_global::<crate::theme::AppearanceStoreHandle>().map(|h| h.0.read(cx));
            let props = crate::theme::ThemeListProps {
                selected_theme_id: if group {Some(group_appearance::theme(input_owner,draft,cx))} else if companion { draft.companion_telnet_theme.clone() } else { None }.unwrap_or_else(|| effective_host_form_theme(aside, draft, cx)),
                custom_themes: store.map(|s| s.custom_themes().to_vec()).unwrap_or_default(),
                ..Default::default()
            };
            let view = cx.entity().downgrade();
            let on_pop = on_action.clone();
            let inherited = (group || draft.terminal_theme.is_none()).then(|| props.selected_theme_id.clone());
            let select = std::rc::Rc::new(move |id: String, window: &mut Window, cx: &mut App| {
                if group {
                    if inherited.as_deref() != Some(id.as_str()) {
                        UiInputRegistry::set_value(KEY_GROUP_THEME,&id,window,cx);
                    }
                } else if companion {
                    HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| s.companion_telnet_theme = Some(id));
                } else if inherited.as_deref() != Some(id.as_str()) {
                    HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| {
                        s.terminal_theme = Some(id);
                        s.theme_edited = true;
                    });
                }
                let _ = view.update(cx, |v, cx| on_pop(v, VaultAction::PopHostAsideSubPanel, window, cx));
            });
            let messages = crate::chrome::i18n::Messages::current(cx);
            let scroll_key = if companion {
                "host-telnet-theme"
            } else {
                "host-color-theme"
            };
            let theme_list = crate::theme::theme_list::with_window_theme_list_state(
                input_owner,
                scroll_key,
                cx,
                |scroll_state| {
                    crate::theme::render_theme_list(
                        "host-color-theme",
                        _tokens,
                        &props,
                        scroll_state,
                        select,
                        None,
                        None,
                        messages,
                    )
                },
            );
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .h_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(theme_list)
                .into_any_element()
        }


    };

    let live_aside_w = aside.width;
    let proxy_rules = (sub==HostAsideSubPanel::Proxy).then(||proxy::validation(input_owner, draft,cx));
    let can_back = proxy_rules.as_ref().is_none_or(|rules|rules.can_back);
    let save = on_action.clone();
    let title = match sub {
        HostAsideSubPanel::JumpChain => m.text("hostDetails.chain.title"),
        HostAsideSubPanel::Proxy => m.text("hostDetails.proxyPanel.title"),
        HostAsideSubPanel::EnvVars => m.text("hostDetails.envVars.title"),
        HostAsideSubPanel::CreateGroup => m.text("hostDetails.group.title"),
        HostAsideSubPanel::TerminalTheme | HostAsideSubPanel::TelnetTheme => m.text("settings.terminal.themeModal.title"),
    };
    let mut panel = NcAsidePanel::new("host-details-sub-panel", title, ui).layout(aside.layout).track_scroll(aside.content_scroll);
    if let Some(rules)=proxy_rules {
        panel=panel.header_actions(NcButton::new("host-proxy-save",ui).size(NcButtonSize::Sm)
            .label(m.text("common.save")).disabled(!rules.can_save)
            .on_click(cx.listener(move |v,_,w,cx|save(v,VaultAction::PopHostAsideSubPanel,w,cx))));
    } else if sub == HostAsideSubPanel::JumpChain {
        panel = panel.header_actions(NcButton::new("host-jump-save", ui).size(NcButtonSize::Sm)
            .label(m.text("common.save"))
            .on_click(cx.listener(move |v, _, w, cx| save(v, VaultAction::PopHostAsideSubPanel, w, cx))));
    } else if sub == HostAsideSubPanel::EnvVars {
        let label = m.text("common.save");
        panel = panel.header_actions(
            NcButton::new("host-env-save", ui).size(NcButtonSize::Sm)
                .label(label).accessibility_label(label)
                .on_click(cx.listener(move |view, _, window, cx| {
                    env_vars::add_pending(window, cx);
                    save(view, VaultAction::PopHostAsideSubPanel, window, cx);
                })),
        );
    }
    panel
        .content_padding(if matches!(sub, HostAsideSubPanel::TerminalTheme | HostAsideSubPanel::TelnetTheme) { (0., 8.) } else { (16., 16.) })
        .width(live_aside_w)
        .show_back(true)
        .on_back(cx.listener(move |v, _, w, cx| {
            if can_back { on_back(v, VaultAction::PopHostAsideSubPanel, w, cx); }
        }))
        .on_close(cx.listener(move |v, _, w, cx| {
            on_close(v, VaultAction::CloseAside, w, cx);
        }))
        .child(body)
}

// ---------------------------------------------------------------------------
// 3. Upgraded `GroupDetailsPanel` (`NcAsidePanel` + `NcSectionCard`s)
// ---------------------------------------------------------------------------

pub(super) fn vnc_display_badge(ui: &UiTokens, display: String) -> Div {
    div().px(px(6.)).py(px(2.)).rounded_sm().border_1()
        .border_color(ui.border.alpha(0.6)).text_xs()
        .text_color(ui.muted_foreground).child(display)
}

pub(super) fn group_choice_field(input_owner: gpui_kit::WindowId,
    ui:&UiTokens,draft:&HostAsideInteractiveState,_menu:AsideOpenMenu,key:&'static str,
    title:&'static str,mut choices:Vec<(String,String)>,cx:&App,
)->Div {
    let current = if key == group_protocols::AUTH {
        group_login::method(input_owner, &draft.group_protocols, cx)
    } else {
        UiInputRegistry::value(input_owner, key, cx)
    };
    if !choices.iter().any(|(id,_)| id == &current) {
        let label = if current.is_empty() { title.into() }
            else { current.clone() };
        choices.insert(0, (current.clone(), label));
    }
    div().w_full().child(host_choice(key,32.,current,choices,ui,move|id,window,cx|{
                let next=id.to_string();
                if key==group_protocols::AUTH{
                    if group_login::linked(input_owner, &HostAsideInteractiveState::snapshot(input_owner,cx).group_protocols, cx) {
                        UiInputRegistry::set_value(KEY_GROUP_IDENTITY,group_protocols::MANUAL,window,cx);
                    }
                    if matches!(next.as_str(),"Automatic"|"Password"){UiInputRegistry::set_value(group_protocols::KEY_FILE,"",window,cx);UiInputRegistry::set_value(group_protocols::KEY_PATHS,"[]",window,cx);}
                }else if key==group_protocols::KEY_FILE && !next.is_empty(){
                    let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
                    let method = group_login::method(input_owner, &draft.group_protocols, cx);
                    UiInputRegistry::set_value(group_protocols::AUTH, &method, window, cx);
                    UiInputRegistry::set_value(group_protocols::KEY_PATHS,"[]",window,cx);
                }
                UiInputRegistry::set_value(key,&next,window,cx);
                HostAsideInteractiveState::update(window.window_handle().window_id(), cx,|s|s.open_menu=None);
    }))
}

pub fn render_group_details_aside<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    group_name: &str,
    aside:&HostAsideView,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
    if let Some(sub @ (HostAsideSubPanel::Proxy | HostAsideSubPanel::EnvVars | HostAsideSubPanel::JumpChain | HostAsideSubPanel::TerminalTheme))=aside.sub_panel{
        return render_host_sub_panel(input_owner, tokens, &ui, sub, aside, &draft, Some(group_name), on_action, cx)
            .into_any_element();
    }
    let m=crate::chrome::i18n::Messages::current(cx);
    let checked = |key| group_login::checked(input_owner, key, &draft.group_protocols, cx);
    let active=draft.group_protocols.enabled[draft.group_protocols.tab as usize];
    let terminal_view=active && matches!(draft.group_protocols.tab,group_protocols::Protocol::Ssh|group_protocols::Protocol::Telnet);
    let jump_view=active && draft.group_protocols.tab!=group_protocols::Protocol::Telnet;
    let ssh_identity = group_login::linked(input_owner, &draft.group_protocols, cx);
    let method = group_login::method(input_owner, &draft.group_protocols, cx);
    let mut ssh=NcSectionCard::new("SSH",&ui).icon(IconName::Terminal);
    for (key,label) in [(KEY_GROUP_MOSH,"Mosh"),(KEY_GROUP_ET,"Eternal Terminal"),(KEY_GROUP_AGENT,m.text("hostDetails.agentForwarding")),(KEY_GROUP_X11,m.text("hostDetails.x11Forwarding")),(KEY_GROUP_NETWORK,m.text("hostDetails.deviceType"))]{
        if matches!(key, KEY_GROUP_X11 | KEY_GROUP_NETWORK) && (checked(KEY_GROUP_MOSH) || checked(KEY_GROUP_ET)) {
            continue;
        }
        let hint = match key {
            KEY_GROUP_AGENT => Some("hostDetails.agentForwarding.desc"),
            KEY_GROUP_X11 => Some("hostDetails.x11Forwarding.desc"),
            KEY_GROUP_NETWORK => Some("hostDetails.deviceType.desc"),
            KEY_GROUP_LEGACY => Some("hostDetails.legacyAlgorithms.desc"),
            KEY_GROUP_SKIP_ECDSA => Some("hostDetails.skipEcdsaHostKey.desc"),
            _ => None,
        };
        ssh=ssh.child(help_setting_row(&ui,label,hint.map(|key| m.text(key)),NcSwitch::new(key,checked(key),&ui).on_change(move |value,w,cx|{
            UiInputRegistry::set_value(key,if value{"true"}else{"false"},w,cx);
            if value && (key==KEY_GROUP_ET || key==KEY_GROUP_MOSH){
                UiInputRegistry::set_value(KEY_GROUP_X11, "", w, cx);
                UiInputRegistry::set_value(if key==KEY_GROUP_ET{KEY_GROUP_MOSH}else{KEY_GROUP_ET},"false",w,cx);
            }
            cx.refresh_windows();
        })));
        if key==KEY_GROUP_MOSH && checked(key){ssh=ssh.child(NcRegisteredInput::new(KEY_GROUP_MOSH_SERVER,"","mosh-server path",&ui).size(NcInputSize::Sm));}
        if key==KEY_GROUP_ET && checked(key){ssh=ssh.child(help_setting_row(&ui, m.text("hostDetails.et.port"), Some(m.text("hostDetails.et.port.desc")), div().w(px(112.)).child(NcRegisteredInput::new(KEY_GROUP_ET_PORT,"","2022",&ui).size(NcInputSize::Sm))));}
    }
    let behavior = NcSectionCard::new(m.text("hostDetails.section.terminalBehavior"), &ui)
        .icon(IconName::Terminal)
        .child(choice::group_encoding(input_owner, &draft, &ui, cx))
        .child(help_setting_row(
            &ui,
            m.text("hostDetails.backspaceBehavior"),
            None,
            div().w(px(144.)).child(group_choice_field(
                input_owner,
                &ui,
                &draft,
                AsideOpenMenu::GroupSshOption(KEY_GROUP_BACKSPACE),
                KEY_GROUP_BACKSPACE,
                m.text("hostDetails.backspaceBehavior"),
                vec![
                    (
                        String::new(),
                        m.text("hostDetails.backspaceBehavior.default").into(),
                    ),
                    ("ctrl-h".into(), "^H (0x08)".into()),
                ],
                cx,
            )),
        ));
    let environment = env_vars::section(
        "group-aside-env",
        input_owner,
        draft.env_vars.as_deref().unwrap_or_default(),
        &ui,
        on_action.clone(),
        cx,
    );
    let parent = UiInputRegistry::value(input_owner, KEY_GROUP_PARENT, cx);
    let inherited = netcatty_domain::host_tree::inherited_group_config(&parent, aside.group_configs);
    let algorithms = ssh_algorithms::card(input_owner, &draft.ssh_algorithms, &inherited, true, &ui, cx);
    let on_close = on_action.clone();
    let on_save = on_action.clone();

    let live_aside_w = aside.width;
    let save_header = on_action.clone();
    let name = UiInputRegistry::value(input_owner, KEY_GROUP_NAME, cx);
    let missing_name = name.trim().is_empty();
    let name_error = draft.group_protocols.name_error.as_ref()
        .filter(|(failed, parent, _)| failed == &name
            && parent == &UiInputRegistry::value(input_owner, KEY_GROUP_PARENT, cx))
        .map(|(_, _, key)| *key);
    NcAsidePanel::new("group-details-panel", m.text("vault.groups.details"), &ui)
        .layout(aside.layout).track_scroll(aside.content_scroll)
        .header_actions(NcButton::new("group-aside-save-check", &ui)
            .variant(NcButtonVariant::Ghost)
            .size(NcButtonSize::IconSm)
            .icon(IconName::Check)
            .accessibility_label(m.text("hostDetails.saveAria"))
            .disabled(missing_name)
            .on_click(cx.listener(move |v,_,w,cx| save_header(v, VaultAction::SaveGroupAside,w,cx))))
        .width(live_aside_w)
        .on_close(cx.listener(move |v, _, w, cx| {
            on_close(v, VaultAction::CloseAside, w, cx);
        }))
        .footer(
            NcButton::new("group-details-save-btn", &ui)
                .variant(NcButtonVariant::Default)
                .size(NcButtonSize::Default)
                .label(m.text("common.save"))
                .accessibility_label(m.text("common.save"))
                .disabled(missing_name)
                .full_width()
                .on_click(cx.listener(move |v, _, w, cx| {
                    on_save(v, VaultAction::SaveGroupAside, w, cx);
                })),
        )
        .child(
            NcSectionCard::new(m.text("vault.groups.details.general"), &ui)
                .icon(IconName::Settings2)
                .child(
                    NcRegisteredInput::new(KEY_GROUP_NAME, group_name, m.text("vault.groups.field.name"), &ui)
                        .size(NcInputSize::HostField),
                )
                .when_some(name_error, |card, key| card.child(
                    div().debug_selector(|| "group-aside-name-error".into())
                        .text_xs().text_color(ui.destructive).child(m.text(key))
                ))
                .child(div().flex().items_center().gap(px(8.))
                    .child(div().size(px(40.)).flex_shrink_0().flex().items_center().justify_center()
                        .rounded(px(8.)).border_1().border_color(ui.border.alpha(0.6))
                        .child(Icon::new(IconName::FolderPlus).size(px(16.)).text_color(ui.muted_foreground)))
                    .child(div().flex_1().min_w_0().child(
                        group_picker::GroupPicker::parent(parent, draft.group_parent_choices.clone(), ui)
                    ))),
        )
        .child(group_protocols::card(input_owner, &ui,&draft,div().flex().flex_col().gap(px(10.))
                .child(netcatty_ui::card::host_setting_row(&ui, "SSH on".into(), Some(IconName::Plug), None,
                    div().w(px(174.)).flex().items_center().gap(px(8.))
                        .child(div().debug_selector(|| "group-ssh-port".into()).flex_1().min_w_0().child(NcRegisteredInput::new(KEY_GROUP_PORT, "", "22", &ui).size(NcInputSize::HostPort).monospace(true)))
                        .child(div().text_size(px(12.)).text_color(ui.muted_foreground).child(m.text("hostDetails.port")))))
                .child(help_setting_row(&ui, m.text("hostDetails.auth.method"), Some(login_method_hint(m,&method)), div().w(px(128.)).child(group_choice_field(input_owner, &ui,&draft,AsideOpenMenu::GroupSshOption(group_protocols::AUTH),group_protocols::AUTH,m.text("hostDetails.auth.method"),[
                    ("Automatic","hostDetails.auth.auto"),("Password","hostDetails.auth.passwordOnly"),("SSH Key","hostDetails.auth.key"),("Certificate","hostDetails.auth.certificate")
                ].into_iter().map(|(id,key)|(id.into(),m.text(key).to_owned())).collect(),cx))))
                .when(ssh_identity || !draft.ssh_login_identities.is_empty(),|el|el.child(group_login::picker(
                    input_owner, &ui, &draft, KEY_GROUP_IDENTITY, draft.group_protocols.inherited.identity_id.as_deref(), ssh_identity, cx)))
                .when(!ssh_identity,|el|el.child(group_protocols::username_field(input_owner, group_protocols::Protocol::Ssh,KEY_GROUP_USER,KEY_GROUP_IDENTITY,&ui,&draft,cx)))
                .when(!ssh_identity && group_protocols::show_key_fields(input_owner, &method, cx),|el|el.child(group_protocols::key_fields(input_owner, &ui,&draft,cx)))
                .when(!ssh_identity,|el|el.child(NcRegisteredInput::new(group_protocols::SSH_PASS,"",m.text("hostDetails.password.placeholder"),&ui).size(NcInputSize::HostField).masked(true).mask_toggle(true)))
                .when(!ssh_identity && !UiInputRegistry::value(input_owner, group_protocols::SSH_PASS,cx).is_empty(),|el|el.child(help_setting_row(&ui,m.text("hostDetails.password.save"),None,
                    NcSwitch::new(group_protocols::SSH_SAVE,UiInputRegistry::value(input_owner, group_protocols::SSH_SAVE,cx)!="false",&ui).on_change(|v,w,cx|{
                        UiInputRegistry::set_value(group_protocols::SSH_SAVE,if v{"true"}else{"false"},w,cx);HostAsideInteractiveState::update(w.window_handle().window_id(), cx,|_|{});
                    }))))
                .when(!ssh_identity && !matches!(method.as_str(),"SSH Key"|"Certificate"),|el|el.child(
                    host_choice("group-credential-type",24.,String::new(),vec![
                        ("SSH Key".into(),m.text("hostDetails.credential.key").into()),
                        ("Certificate".into(),m.text("hostDetails.credential.certificate").into()),
                        ("file".into(),m.text("hostDetails.credential.localKeyFile").into()),
                    ],&ui,|kind,w,cx|{
                        UiInputRegistry::set_value(group_protocols::AUTH, if kind=="file" {"SSH Key"} else {kind},w,cx);
                        HostAsideInteractiveState::update(w.window_handle().window_id(),cx,|_|{});
                    }).trigger_title(Some(format!("+  {}",m.text("hostDetails.credential.keyCertificate"))))
                )),cx))
        .when(terminal_view, |el| el.child(group_appearance::card(input_owner, &draft, &ui, on_action.clone(), cx)))
        .when(draft.group_protocols.tab==group_protocols::Protocol::Ssh && draft.group_protocols.enabled[0],|el|el.child(ssh).child(algorithms).child(behavior))
        .when(matches!(draft.group_protocols.tab,group_protocols::Protocol::Rdp|group_protocols::Protocol::Vnc) && draft.group_protocols.enabled[draft.group_protocols.tab as usize],|el|el.child(group_desktop::render(input_owner, draft.group_protocols.tab,&ui,&draft,cx)))
        .when(jump_view, |el| el.child(jump_chain::section(input_owner, &draft, &ui, on_action.clone(), cx)))
        .when(active, |el| el.child(proxy::group::card(input_owner, &draft, &ui, on_action.clone(), cx)))
        .when(active && draft.group_protocols.tab == group_protocols::Protocol::Ssh, |el| el.child(environment))
        .when(terminal_view, |el| {
            use netcatty_domain::models::MultiLineRunMode;
            let inherited_mode = match draft.group_protocols.inherited.startup_command_run_mode {
                Some(MultiLineRunMode::LineDelay) => "lineDelay",
                _ => "paste",
            };
            let mode = UiInputRegistry::value(input_owner, KEY_GROUP_START_MODE, cx);
            let selected = if mode.is_empty() { inherited_mode.to_owned() } else { mode };
            let choice = host_choice(
                KEY_GROUP_START_MODE, 32., selected,
                vec![
                    ("lineDelay".into(), m.text("hostDetails.startupCommand.runMode.lineDelay").into()),
                    ("paste".into(), m.text("hostDetails.startupCommand.runMode.paste").into()),
                ],
                &ui,
                move |value, w, cx| {
                    UiInputRegistry::set_value(KEY_GROUP_START_MODE, if value == inherited_mode { "" } else { value }, w, cx);
                    HostAsideInteractiveState::update(input_owner, cx, |_| {});
                },
            ).menu_width(180.);
            el.child(NcSectionCard::new(m.text("hostDetails.startupCommand"), &ui)
                .icon(IconName::SquareTerminal)
                .help_text(m.text("hostDetails.startupCommand.help"))
                .child(NcRegisteredTextarea::new(KEY_GROUP_START,"",m.text("hostDetails.startupCommand.placeholder"),&ui).monospace(true).min_h(80.))
                .child(help_setting_row(&ui, m.text("hostDetails.startupCommand.runMode"),
                    Some(m.text("hostDetails.startupCommand.runMode.help")), div().w(px(180.)).child(choice))))
        })
        .child(host_notes::HostNotes { owner: input_owner, ui, surface: host_notes::Surface::Group, visible: true, preview: draft.notes_preview }).into_any_element()
}

// ---------------------------------------------------------------------------
// 4. Upgraded `SerialHostDetailsPanel` (LIVE `list_serial_port_infos()`)
// ---------------------------------------------------------------------------

