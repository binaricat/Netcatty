use super::*;
use crate::chrome::vault::aside::proxy::section;

pub(super) fn proxy_aside_title(draft_label: &str, new_title: &str) -> String {
    if draft_label.is_empty() {
        new_title.to_owned()
    } else {
        draft_label.to_owned()
    }
}

pub(super) fn render_proxy_aside<V: 'static>(
    input_owner: WindowId,
    ui: &UiTokens,
    state: &ProxiesState,
    editing_profile: Option<&ProxyProfileItem>,
    aside_w: f32,
    on_action: impl Fn(&mut V, ProxiesAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let rev = state.form_rev;
    let key_name = format!("{PROXIES_FORM_PREFIX}{rev}.name");
    let key_host = format!("{PROXIES_FORM_PREFIX}{rev}.host");
    let key_vpn = format!("{PROXIES_FORM_PREFIX}{rev}.ovpn");
    let key_port = format!("{PROXIES_FORM_PREFIX}{rev}.port");
    let key_user = format!("{PROXIES_FORM_PREFIX}{rev}.user");
    let key_pass = format!("{PROXIES_FORM_PREFIX}{rev}.pass");
    let key_cmd = format!("{PROXIES_FORM_PREFIX}{rev}.cmd");

    let initial_name = editing_profile
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let (initial_host, initial_port) = editing_profile
        .filter(|p| matches!(p.kind, ProxyKind::Http | ProxyKind::Socks5))
        .map(|p| split_host_port(&p.endpoint, state.draft_kind.default_port()))
        .unwrap_or_else(|| {
            (
                String::new(),
                if editing_profile.is_some() { String::new() } else { "8080".into() },
            )
        });
    let initial_cmd = editing_profile
        .filter(|p| p.kind == ProxyKind::ProxyCommand)
        .map(|p| p.endpoint.clone())
        .unwrap_or_default();
    let initial_user = editing_profile
        .and_then(|p| state.profile_usernames.get(&p.id).cloned())
        .unwrap_or_default();
    let initial_pass = editing_profile
        .and_then(|p| state.profile_passwords.get(&p.id).cloned())
        .unwrap_or_default();

    let draft_label = live_input_value(input_owner, &key_name, &initial_name, cx);
    let title = proxy_aside_title(&draft_label, messages.text("proxyProfiles.panel.newTitle"));

    let weak_close = cx.entity().downgrade();
    let on_close = on_action.clone();
    let weak_kind = cx.entity().downgrade();
    let on_kind = on_action.clone();
    let weak_save = cx.entity().downgrade();
    let on_save = on_action.clone();

    let k_name_save = key_name.clone();
    let k_host_save = if state.draft_kind == ProxyKind::OpenVpn { key_vpn.clone() } else { key_host.clone() };
    let k_port_save = key_port.clone();
    let k_user_save = key_user.clone();
    let k_pass_save = key_pass.clone();
    let k_cmd_save = key_cmd.clone();
    // Only the Terminal settings page assigns the global route. Editing
    // an existing proxy must preserve the latest selection, not a stale draft.
    let draft_global = editing_profile.is_some_and(|p| p.is_global_default);

    let mut panel = NcAsidePanel::new("proxies-aside", title, ui)
        .width(aside_w)
        .on_close(move |_, window, cx| {
            UiInputRegistry::remove_prefix(window.window_handle().window_id(), PROXIES_FORM_PREFIX, cx);
            if let Some(view) = weak_close.upgrade() {
                let cb = on_close.clone();
                view.update(cx, |v, cx| {
                    cb(v, ProxiesAction::CloseAside, window, cx);
                });
            }
        });

    panel = panel.footer(
        NcButton::new("proxies-aside-save", ui)
            .variant(NcButtonVariant::Default)
            .size(NcButtonSize::Default)
            .full_width()
            .label(messages.text("common.save"))
            .on_click(move |_, window, cx| {
                let name = live_input_value(window.window_handle().window_id(), &k_name_save, "", cx);
                let host = live_input_value(window.window_handle().window_id(), &k_host_save, "", cx);
                let port = live_input_value(window.window_handle().window_id(), &k_port_save, "", cx);
                let username = live_input_value(window.window_handle().window_id(), &k_user_save, "", cx);
                let password = live_input_value(window.window_handle().window_id(), &k_pass_save, "", cx);
                let command = live_input_value(window.window_handle().window_id(), &k_cmd_save, "", cx);
                if let Some(view) = weak_save.upgrade() {
                    let cb = on_save.clone();
                    view.update(cx, |v, cx| {
                        cb(
                            v,
                            ProxiesAction::SaveDraftWith {
                                name,
                                host,
                                port,
                                username,
                                password,
                                command,
                                is_global_default: draft_global,
                            },
                            window,
                            cx,
                        );
                    });
                }
            }),
    );

    panel = panel.child(
        section(messages.text("proxyProfiles.field.name"), IconName::Settings2, None, ui)
            .child(VaultLiveInput::new(key_name, initial_name,
                messages.text("proxyProfiles.field.name"), ui).size(NcInputSize::HostField)),
    );

    // Card 2: Protocol & Endpoint
    let mut conn_card = section(messages.text("field.type"), IconName::Globe, None, ui)
        .child(div().mt(px(-4.)).child(
            crate::chrome::vault::aside::choice::host_choice(
                "proxies-kind-select",
                40.,
                state.draft_kind.seg_id().to_owned(),
                ProxyKind::ALL
                    .iter()
                    .map(|k| (k.seg_id().to_owned(), k.label().to_owned()))
                    .collect(),
                &ui,
                move |sel, window, cx| {
                    let kind = ProxyKind::from_seg_id(sel);
                    if kind == ProxyKind::ProxyCommand {
                        clear_manual_credentials(rev,window,cx);
                    } else {
                        UiInputRegistry::set_value(&format!("{PROXIES_FORM_PREFIX}{rev}.cmd"), "", window,cx);
                    }
                    if let Some(view) = weak_kind.upgrade() {
                        let cb = on_kind.clone();
                        view.update(cx, |v, cx| {
                            cb(v, ProxiesAction::SelectDraftKind(kind), window, cx);
                        });
                    }
                },
            ).menu_width(aside_w - 58.)),
        );

    if state.draft_kind == ProxyKind::ProxyCommand {
        conn_card = conn_card.child(
            div().w_full().flex().flex_col().gap(px(8.))
                .child(div().w_full().text_size(px(12.)).line_height(px(16.))
                    .whitespace_normal().text_color(ui.muted_foreground)
                    .child(messages.text("hostDetails.proxyPanel.commandHelp")))
                .child(VaultLiveInput::new(key_cmd, initial_cmd,
                    messages.text("hostDetails.proxyPanel.commandPlaceholder"), ui)
                    .size(NcInputSize::HostField).monospace(true).typography(12., 12.)),
        );
    } else if state.draft_kind == ProxyKind::OpenVpn {
        let path = editing_profile.filter(|p| p.kind == ProxyKind::OpenVpn)
            .map(|p| p.endpoint.clone()).unwrap_or_default();
        let picker_key = key_vpn.clone();
        let view = cx.entity().downgrade();
        conn_card = conn_card.child(
            div().w_full().flex().flex_col().gap(px(8.))
                .child(div().text_size(px(12.)).line_height(px(16.)).whitespace_normal()
                    .text_color(ui.muted_foreground).child(messages.text("proxyProfiles.openvpn.file")))
                .child(VaultLiveInput::new(key_vpn, path, "client.ovpn", ui).size(NcInputSize::HostField))
                .child(NcButton::new("openvpn-browse", ui)
                    .label(messages.text("settings.externalEditor.browse"))
                    .on_click(move |_, window, cx| {
                        let picker = cx.prompt_for_paths(PathPromptOptions {
                            files: true, directories: false, multiple: false, prompt: Some("OpenVPN (.ovpn)".into()),
                        });
                        let key = picker_key.clone();
                        let view = view.clone();
                        window.spawn(cx, async move |cx| {
                            let Ok(Ok(Some(paths))) = picker.await else { return };
                            let Some(path) = paths.first().and_then(|p| p.to_str()) else { return };
                            let _ = view.update_in(cx, |_, w, cx| {
                                UiInputRegistry::set_value(&key, path, w, cx);
                                cx.notify();
                            });
                        }).detach();
                    })),
        );
    } else {
        // Chromium centers digits in the space left by its number stepper.
        let port = live_input_value(input_owner, &key_port, &initial_port, cx);
        let digits = if port.is_empty() { 4 } else { port.chars().count() };
        let inset = (40. - digits as f32 * 4.).max(12.);
        conn_card = conn_card.child(
            div().w_full().flex().flex_row().gap(px(8.))
                .child(div().flex_1().min_w_0().child(
                    VaultLiveInput::new(key_host, initial_host, messages.text("hostDetails.proxyPanel.hostPlaceholder"), ui)
                        .size(NcInputSize::HostField)))
                .child(div().w(px(96.)).flex_shrink_0().child(
                    VaultLiveInput::new(key_port, initial_port, "3128", ui)
                        .size(NcInputSize::HostField).typography(14., inset))),
        );
    }
    panel = panel.child(conn_card);

    // Card 3: Credentials (HTTP / SOCKS5 — `ProxyProfilesManager.tsx:611-702`)
    if state.draft_kind != ProxyKind::ProxyCommand {
        let selected_ident_id = state.draft_identity_id.as_deref();
        let selected_ident = selected_ident_id
            .and_then(|id| state.available_identities.iter().find(|i| i.id == id));
        let is_missing_ident =
            has_missing_proxy_identity(selected_ident_id, &state.available_identities);
        let is_incomplete_ident =
            has_incomplete_proxy_identity(selected_ident_id, &state.available_identities);
        let is_unreadable_ident = has_unreadable_proxy_credential(
            selected_ident_id,
            None,
            None,
            &state.available_identities,
        );

        let mut auth_card = section(messages.text("hostDetails.proxyPanel.credentials"), IconName::KeyRound,
            Some(NcBadge::new(messages.text("common.optional"), ui).variant(NcBadgeVariant::Secondary).into_any_element()), ui);

        if !state.available_identities.is_empty() || selected_ident_id.is_some() {
            let mut identities = vec![(String::new(), messages.text("hostDetails.proxyPanel.manualCredentials").to_owned())];
            if let Some(id) = selected_ident_id.filter(|_| is_missing_ident) {
                identities.push((id.to_owned(), messages.text("hostDetails.proxyPanel.missingIdentity").to_owned()));
            }
            identities.extend(state.available_identities.iter().map(|i| (i.id.clone(), i.label.clone())));
            let weak = cx.entity().downgrade();
            let callback = on_action.clone();
            auth_card = auth_card.child(
                div().w_full().flex().flex_col().gap(px(8.))
                    .child(div().text_size(px(12.)).line_height(px(16.)).text_color(ui.muted_foreground)
                        .child(messages.text("hostDetails.proxyPanel.keychainIdentity")))
                    .child(
                    crate::chrome::vault::aside::choice::host_choice(
                        "proxy-identity-select", 40., selected_ident_id.unwrap_or_default().to_owned(),
                        identities, ui, move |id, window, cx| {
                            clear_manual_credentials(rev,window,cx);
                            if let Some(view) = weak.upgrade() {
                                view.update(cx, |v,cx| callback(v,ProxiesAction::SelectDraftIdentity(
                                    (!id.is_empty()).then(||id.to_owned())),window,cx));
                            }
                        }).menu_width(aside_w - 58.)
                )
            );
        }

        if is_missing_ident {
            auth_card = auth_card.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .bg(ui.destructive.alpha(0.10))
                    .border_1()
                    .border_color(ui.destructive.alpha(0.30))
                    .text_size(px(11.5))
                    .text_color(ui.destructive)
                    .child(ProxyValidationError::MissingIdentity.localized(messages)),
            );
        } else if is_incomplete_ident {
            auth_card = auth_card.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .bg(ui.destructive.alpha(0.10))
                    .border_1()
                    .border_color(ui.destructive.alpha(0.30))
                    .text_size(px(11.5))
                    .text_color(ui.destructive)
                    .child(ProxyValidationError::IncompleteIdentity.localized(messages)),
            );
        } else if is_unreadable_ident {
            auth_card = auth_card.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .bg(ui.destructive.alpha(0.10))
                    .border_1()
                    .border_color(ui.destructive.alpha(0.30))
                    .text_size(px(11.5))
                    .text_color(ui.destructive)
                    .child(ProxyValidationError::UnreadableIdentity.localized(messages)),
            );
        }

        if let Some(ident) = selected_ident {
            auth_card = auth_card.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .bg(ui.secondary.alpha(0.50))
                    .border_1()
                    .border_color(ui.border.alpha(0.60))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(NcBadge::new(messages.text("hostDetails.proxyPanel.keychainIdentity"), ui).variant(NcBadgeVariant::Secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(ui.foreground)
                            .child(format!("{} - {}", ident.label, ident.username)),
                    ),
            );
        } else if selected_ident_id.is_none() {
            auth_card = auth_card
                .child(VaultLiveInput::new(key_user, initial_user, messages.text("hostDetails.proxyPanel.usernamePlaceholder"), ui)
                    .size(NcInputSize::HostField))
                .child(VaultLiveInput::new(key_pass, initial_pass, messages.text("hostDetails.proxyPanel.passwordPlaceholder"), ui)
                    .size(NcInputSize::HostField).masked(true));
        }

        panel = panel.child(auth_card);
    }

    panel
}

/// Identity and manual credentials are mutually exclusive. Clear the live
/// controls too, so switching back cannot silently restore the old password.
fn clear_manual_credentials(rev:u64, w:&mut Window, cx:&mut App) {
    for field in ["user","pass"] {
        UiInputRegistry::set_value(&format!("{PROXIES_FORM_PREFIX}{rev}.{field}"), "", w, cx);
    }
}
