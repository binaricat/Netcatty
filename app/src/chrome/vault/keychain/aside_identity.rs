use super::*;

pub(super) fn export_note(message: String, ui: &UiTokens) -> impl IntoElement {
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_start()
        .gap(px(8.))
        .p(px(12.))
        .rounded(px(8.))
        .bg(ui.muted.alpha(0.5))
        .border_1()
        .border_color(ui.border.alpha(0.6))
        .text_color(ui.muted_foreground)
        .child(
            div()
                .mt(px(2.))
                .flex_shrink_0()
                .child(Icon::new(IconName::Info).size(px(14.))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(11.5))
                .line_height(px(16.))
                .child(message),
        )
}

pub(super) fn render_keychain_aside<V: 'static>(
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    state: &KeychainState,
    host_groups: &[crate::model::HostGroup],
    ungrouped_hosts: &[crate::model::HostEntry],
    aside: KeychainAside,
    aside_w: f32,
    on_action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let rev = state.input_revision();
    let title = match aside {
        KeychainAside::Generate => messages.text("keychain.panel.generateKey"),
        KeychainAside::Import => messages.text("keychain.panel.newKey"),
        KeychainAside::ImportCertificate => messages.text("keychain.action.importCertificate"),
        KeychainAside::ViewPublic(_) => messages.text("keychain.panel.keyDetails"),
        KeychainAside::Edit(_) => messages.text("keychain.panel.editKey"),
        KeychainAside::ExportToHost(_) => messages.text("keychain.panel.keyExport"),
        KeychainAside::Identity(Some(_)) => messages.text("keychain.panel.editIdentity"),
        KeychainAside::Identity(None) => messages.text("keychain.panel.newIdentity"),
    };

    let back_target = state.export_back_action();

    let weak_close = cx.entity().downgrade();
    let on_close = on_action.clone();
    let weak_back = cx.entity().downgrade();
    let on_back = on_action.clone();

    let mut panel = NcAsidePanel::new("keychain-aside", title, ui)
        .width(aside_w)
        .show_back(back_target.is_some())
        .on_close(move |_, window, cx| {
            remove_vault_editor_prefix(
                window.window_handle().window_id(),
                KEYCHAIN_FORM_PREFIX,
                cx,
            );
            if let Some(view) = weak_close.upgrade() {
                let cb = on_close.clone();
                view.update(cx, |v, cx| {
                    cb(v, KeychainAction::CloseAside, window, cx);
                });
            }
        });

    if let Some(target) = back_target {
        panel = panel.on_back(move |_, window, cx| {
            let export = format!("{KEYCHAIN_FORM_PREFIX}{rev}.export.");
            remove_vault_editor_prefix(window.window_handle().window_id(), &export, cx);
            if let Some(view) = weak_back.upgrade() {
                let cb = on_back.clone();
                view.update(cx, |v, cx| {
                    cb(v, target.clone(), window, cx);
                });
            }
        });
    }

    let weak = cx.entity().downgrade();
    let dispatch = on_action.clone();
    let send = move |action: KeychainAction, w: &mut Window, cx: &mut App| {
        if let Some(view) = weak.upgrade() {
            view.update(cx, |v, cx| dispatch(v, action, w, cx));
        }
    };
    let menu = |items| {
        let toggle = send.clone();
        let close = send.clone();
        NcAsideActionMenu::new("keychain-actions", state.aside_menu_open, items, ui)
            .on_toggle(move |w, cx| toggle(KeychainAction::ToggleAsideMenu, w, cx))
            .on_close(move |w, cx| close(KeychainAction::ClosePopovers, w, cx))
    };
    let item = |id: &'static str, label, icon, action: KeychainAction| {
        let run = send.clone();
        NcAsideActionMenuItem::new(id, messages.text(label))
            .icon(icon)
            .on_click(move |_, w, cx| run(action.clone(), w, cx))
    };
    match aside {
        KeychainAside::ViewPublic(idx) => {
            if let Some(key) = state.keys.get(idx) {
                let mut items = Vec::new();
                if has_exportable_public_key(Some(&key.public_key)) {
                    items.push(item(
                        "keychain-aside-copy-key",
                        "action.copyPublicKey",
                        IconName::Copy,
                        KeychainAction::CopyPublicKey(key.id.clone()),
                    ));
                }
                items.push(item(
                    "keychain-aside-export-key",
                    "action.keyExport",
                    IconName::ExternalLink,
                    KeychainAction::OpenAside(KeychainAside::ExportToHost(idx)),
                ));
                items.push(item(
                    "keychain-aside-edit-key",
                    "action.edit",
                    IconName::Pencil,
                    KeychainAction::OpenAside(KeychainAside::Edit(idx)),
                ));
                items.push(
                    item(
                        "keychain-aside-delete-key",
                        "action.delete",
                        IconName::Trash,
                        KeychainAction::RequestDeleteKey(key.id.clone()),
                    )
                    .destructive(),
                );
                panel = panel.header_actions(menu(items));
            }
        }
        KeychainAside::Identity(Some(idx)) => {
            if let Some(ident) = state.identities.get(idx) {
                let delete = item(
                    "keychain-aside-delete-ident",
                    "common.delete",
                    IconName::Trash,
                    KeychainAction::RequestDeleteIdentity(ident.id.clone()),
                )
                .destructive();
                panel = panel.header_actions(menu(vec![delete]));
            }
        }
        _ => {}
    }

    match aside {
        KeychainAside::Generate | KeychainAside::Import | KeychainAside::ImportCertificate => {
            panel = populate_keychain_aside_generate_import(
                panel,
                input_owner,
                ui,
                state,
                aside,
                rev,
                on_action,
                cx,
            );
        }
        KeychainAside::ViewPublic(_)
        | KeychainAside::Edit(_)
        | KeychainAside::ExportToHost(_) => {
            panel = populate_keychain_aside_details_export(
                panel,
                input_owner,
                ui,
                state,
                host_groups,
                ungrouped_hosts,
                aside,
                rev,
                messages,
                on_action,
                cx,
            );
        }
        KeychainAside::Identity(opt_idx) => {
            let existing = opt_idx.and_then(|i| state.identities.get(i));
            let is_new = existing.is_none();
            let save_label = if is_new {
                messages.text("keychain.identity.save")
            } else {
                messages.text("keychain.identity.update")
            };
            let k_name = format!("{KEYCHAIN_FORM_PREFIX}{rev}.ident.name");
            let k_user = format!("{KEYCHAIN_FORM_PREFIX}{rev}.ident.user");
            let k_domain = format!("{KEYCHAIN_FORM_PREFIX}{rev}.ident.domain");
            let k_pass = format!("{KEYCHAIN_FORM_PREFIX}{rev}.ident.pass");

            let initial_name = existing.map(|i| i.label.clone()).unwrap_or_default();
            let initial_user = existing.map(|i| i.username.clone()).unwrap_or_default();
            let initial_domain = existing
                .and_then(|i| state.identity_domains.get(&i.id).cloned())
                .unwrap_or_default();
            let initial_pass = existing
                .and_then(|i| state.identity_passwords.get(&i.id).cloned())
                .unwrap_or_default();

            let live_name = live_input_value(input_owner, &k_name, &initial_name, cx);
            let live_user = live_input_value(input_owner, &k_user, &initial_user, cx);
            let save_disabled = trim_key_field(&live_name).is_empty() || trim_key_field(&live_user).is_empty();

            let selected_key_id = state.draft_identity_linked_key_id.clone();
            let selected_cred_label = selected_key_id.as_deref().map(|kid| {
                state
                    .keys
                    .iter()
                    .find(|k| k.id == kid)
                    .map(|k| k.label.clone())
                    .filter(|label| !label.is_empty())
                    .unwrap_or_else(|| messages.text("hostDetails.credential.missing").to_string())
            });

            let weak_save = cx.entity().downgrade();
            let on_save = on_action.clone();
            let credential_button = |id: &'static str, hint_id: &'static str, label: &'static str,
                                     size: f32, icon_size: f32, action: KeychainAction| {
                let run = send.clone();
                div()
                    .id(hint_id)
                    .flex_none()
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx)
                    })
                    .child(
                        NcButton::new(id, ui)
                            .accessibility_label(label)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconSm)
                            .height(px(size))
                            .icon_size(px(icon_size))
                            .icon(IconName::X)
                            .on_click(move |_, w, cx| run(action.clone(), w, cx)),
                    )
            };

            let k_n_s = k_name.clone();
            let k_u_s = k_user.clone();
            let k_d_s = k_domain.clone();
            let k_p_s = k_pass.clone();
            let auth_kind_save = state.draft_identity_auth_kind.clone();
            let linked_key_id_save = selected_key_id.clone();

            let mut cred_card = div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    super::aside_details_export::key_field(
                        messages.text("terminal.auth.passwordLabel"),
                        ui.foreground,
                    )
                    .child(
                        passphrase::Passphrase {
                            key: k_pass,
                            tokens: *ui,
                            kind: passphrase::SecretKind::Identity(initial_pass),
                        },
                    ),
                );

            if let Some(cred_label) = selected_cred_label {
                let is_cert = state
                    .draft_identity_auth_kind
                    .eq_ignore_ascii_case("certificate");
                cred_card = cred_card.child(
                    div()
                        .w_full()
                        .px(px(8.0))
                        .h(px(42.0))
                        .rounded(px(RADIUS_MD))
                        .bg(ui.secondary.alpha(0.50))
                        .border_1()
                        .border_color(ui.border.alpha(0.60))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Icon::new(if is_cert {
                                IconName::Shield
                            } else {
                                IconName::Key
                            })
                            .size(px(14.0))
                            .text_color(ui.primary),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .text_color(ui.foreground)
                                .child(cred_label),
                        )
                        .child(credential_button(
                            "kc-ident-clear-cred", "kc-ident-clear-cred-hint",
                            messages.text("common.clear"), 24., 12.,
                            KeychainAction::SetDraftIdentityLinkedCredential {
                                key_id: None,
                                auth_kind: "Password".into(),
                            },
                        )),
                );
            } else if let Some(picker_kind) = state.draft_identity_cred_picker_kind {
                let picker = credential_picker::CredentialPicker::new(
                    state,
                    ui,
                    picker_kind,
                    on_action.clone(),
                    cx,
                );
                cred_card = cred_card.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(div().flex_1().min_w_0().child(picker))
                        .child(credential_button(
                            "kc-ident-cancel-pick", "kc-ident-cancel-pick-hint",
                            messages.text("common.cancel"), 32., 14.,
                            KeychainAction::SelectIdentityCredPickerKind(None),
                        )),
                );
            } else {
                cred_card = cred_card.child(credential_picker::CredentialMenu {
                    ui: *ui,
                    expanded: state.draft_identity_cred_popover_open,
                    send: std::rc::Rc::new(send.clone()),
                });
            }

            panel = panel
                .reveal_focused_rows(rev)
                .inline_shadow(false)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .flex_none()
                        .child(
                            div()
                                .size(px(40.))
                                .flex_shrink_0()
                                .rounded(px(8.))
                                .bg(rgb(if ui.is_dark { 0x34d399 } else { 0x059669 }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(if ui.is_dark { 0x020617 } else { 0xffffff }))
                                .child(Icon::new(IconName::User).size(px(20.))),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                VaultLiveInput::new(
                                    k_name,
                                    initial_name,
                                    messages.text("keychain.field.label"),
                                    ui,
                                )
                                .size(NcInputSize::HostField),
                            ),
                        ),
                )
                .child(
                    super::aside_details_export::key_field(
                        messages.text("keychain.identity.usernameRequired"),
                        ui.foreground,
                    )
                    .child(
                        VaultLiveInput::new(
                            k_user,
                            initial_user,
                            messages.text("terminal.auth.username"),
                            ui,
                        )
                        .leading_icon(IconName::User)
                        .size(NcInputSize::HostField),
                    ),
                )
                .child(
                    super::aside_details_export::key_field(
                        messages.text("keychain.identity.domain"),
                        ui.foreground,
                    )
                    .child(
                        VaultLiveInput::new(
                            k_domain,
                            initial_domain,
                            messages.text("keychain.identity.domainPlaceholder"),
                            ui,
                        )
                        .size(NcInputSize::HostField),
                    ),
                )
                .child(cred_card)
                .child(
                    NcButton::new("keychain-ident-save", ui)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Default)
                        .height(px(44.))
                        .full_width()
                        .disabled(save_disabled)
                        .label(save_label)
                        .accessibility_label(save_label)
                        .on_click(move |_, window, cx| {
                            let label = live_input_value(
                                window.window_handle().window_id(),
                                &k_n_s,
                                "",
                                cx,
                            );
                            let username = live_input_value(
                                window.window_handle().window_id(),
                                &k_u_s,
                                "",
                                cx,
                            );
                            if trim_key_field(&label).is_empty() || trim_key_field(&username).is_empty() {
                                return;
                            }
                            let domain = live_input_value(
                                window.window_handle().window_id(),
                                &k_d_s,
                                "",
                                cx,
                            );
                            let password = live_input_value(
                                window.window_handle().window_id(),
                                &k_p_s,
                                "",
                                cx,
                            );
                            if let Some(view) = weak_save.upgrade() {
                                let cb = on_save.clone();
                                view.update(cx, |v, cx| {
                                    cb(
                                        v,
                                        KeychainAction::ConfirmSaveIdentityFull {
                                            edit_idx: opt_idx,
                                            label,
                                            username,
                                            domain,
                                            password,
                                            auth_kind: auth_kind_save.clone(),
                                            linked_key_id: linked_key_id_save.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }),
                );
        }
    }

    panel
}
