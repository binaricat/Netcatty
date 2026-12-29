use super::*;

pub(super) fn key_field(label: &'static str, color: Hsla) -> Div {
    div().w_full().flex_none().flex().flex_col().child(
        div()
            .flex()
            .items_center()
            .h(px(24.))
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::NORMAL)
            .text_color(color)
            .child(label),
    )
}

/// ViewKeyPanel uses CSS break-all. These optional breaks are limited to
/// the read-only label. Copy and export use the original key by ID.
fn public_key_display(value: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut text = String::with_capacity(value.len());
    for cluster in value.graphemes(true) {
        if !text.is_empty() {
            text.push('\u{200b}');
        }
        text.push_str(cluster);
    }
    text
}

fn key_export_section(ui: &UiTokens, title: &'static str, button: NcButton) -> impl IntoElement {
    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(ui.border.alpha(0.60))
        .pt(px(16.))
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.foreground)
                .child(title)
                .child(
                    div()
                        .size(px(16.))
                        .rounded_full()
                        .bg(ui.muted)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Info)
                                .size(px(10.))
                                .text_color(ui.muted_foreground),
                        ),
                ),
        )
        .child(
            button
                .variant(NcButtonVariant::Default)
                .size(NcButtonSize::Default)
                .height(px(44.))
                .full_width(),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn populate_keychain_aside_details_export<V: 'static>(
    mut panel: NcAsidePanel,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    state: &KeychainState,
    host_groups: &[crate::model::HostGroup],
    ungrouped_hosts: &[crate::model::HostEntry],
    aside: KeychainAside,
    rev: u64,
    messages: crate::chrome::i18n::Messages,
    on_action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcAsidePanel {
    match aside {
        KeychainAside::ViewPublic(idx) => {
            if let Some(k) = state.keys.get(idx) {
                let weak_export = cx.entity().downgrade();
                let on_export = on_action.clone();
                let weak_copy = cx.entity().downgrade();
                let on_copy = on_action.clone();
                let key_id_copy = k.id.clone();
                let has_pub = has_exportable_public_key(Some(k.public_key.as_str()));
                let is_copied = state.copied_key_id.as_deref() == Some(k.id.as_str());
                // Keep native metadata available without shifting Electron's
                // public key, type and export rows.
                let mut type_hint = k.key_type.clone();
                if k.has_passphrase {
                    type_hint.push_str(" · ");
                    type_hint.push_str(messages.text("terminal.auth.passphrase"));
                }
                if has_pub && !k.fingerprint.trim().is_empty() && k.fingerprint != "SHA256:unknown" {
                    type_hint.push('\n');
                    type_hint.push_str(&k.fingerprint);
                }
                let copy_hint = messages.text(if is_copied {
                    "cloudSync.githubFlow.copied"
                } else {
                    "action.copyPublicKey"
                });

                panel = panel
                    .inline_shadow(false)
                    .child(
                        key_field(messages.text("keychain.field.label"), ui.muted_foreground)
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(ui.foreground)
                                    .child(k.label.clone()),
                            ),
                    )
                    .when(has_pub, |p| {
                        p.child(
                            key_field(
                                messages.text("keychain.field.publicKey"),
                                ui.muted_foreground,
                            )
                            .child(
                                div()
                                    .w_full()
                                    .rounded(px(RADIUS_MD))
                                    .bg(ui.card)
                                    .border_1()
                                    .border_color(ui.border.alpha(0.80))
                                    .overflow_hidden()
                                    .flex()
                                    .flex_row()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .max_h(px(128.0))
                                            .id("keychain-public-value")
                                            .overflow_y_scroll()
                                            .p(px(12.0))
                                            .font_family(MONO_FONT_FAMILY)
                                            .text_size(px(12.0))
                                            .line_height(px(16.))
                                            .text_color(ui.foreground)
                                            .child(public_key_display(&k.public_key)),
                                    )
                                    .child(
                                        div()
                                            .id("keychain-public-copy-hint")
                                            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(copy_hint).build(w, cx))
                                            .flex_shrink_0()
                                            .border_l_1()
                                            .border_color(ui.border.alpha(0.60))
                                            .p(px(4.0))
                                            .child(
                                                NcButton::new("keychain-view-copy-pubkey", ui)
                                                    .variant(NcButtonVariant::Ghost)
                                                    .size(NcButtonSize::IconXs)
                                                    .accessibility_label(copy_hint)
                                                    .icon(if is_copied {
                                                        IconName::Check
                                                    } else {
                                                        IconName::Copy
                                                    })
                                                    .on_click(move |_, window, cx| {
                                                        if let Some(view) = weak_copy.upgrade() {
                                                            let cb = on_copy.clone();
                                                            let id = key_id_copy.clone();
                                                            view.update(cx, |v, cx| {
                                                                cb(
                                                                    v,
                                                                    KeychainAction::CopyPublicKeyInline(
                                                                        id,
                                                                    ),
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                        }
                                                    }),
                                            ),
                                    ),
                            ),
                        )
                    })
                    .child(
                        key_field(messages.text("field.type"), ui.muted_foreground).child(
                            div()
                                .id("keychain-details-type")
                                .debug_selector(|| "keychain-details-type".into())
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .text_color(ui.foreground)
                                .child(k.key_type.clone())
                                .when(type_hint != k.key_type, |row| {
                                    row.aria_label(type_hint.clone())
                                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(type_hint.clone()).build(w, cx))
                                }),
                        ),
                    )
                    .child(key_export_section(
                        ui,
                        messages.text("keychain.export.title"),
                        NcButton::new("keychain-open-export", ui)
                            .label(messages.text("keychain.export.exportToHost"))
                            .accessibility_label(messages.text("keychain.export.exportToHost"))
                            .on_click(move |_, window, cx| {
                                UiInputRegistry::remove_prefix(
                                    window.window_handle().window_id(),
                                    KEYCHAIN_FORM_PREFIX,
                                    cx,
                                );
                                if let Some(view) = weak_export.upgrade() {
                                    let cb = on_export.clone();
                                    view.update(cx, |v, cx| {
                                        cb(
                                            v,
                                            KeychainAction::OpenAside(KeychainAside::ExportToHost(
                                                idx,
                                            )),
                                            window,
                                            cx,
                                        );
                                    });
                                }
                            }),
                    ));
            }
        }
        KeychainAside::Edit(idx) => {
            if let Some(k) = state.keys.get(idx) {
                let rev = state.edit_origin.as_ref().filter(|(id, _)| *id == k.id)
                    .map_or(rev, |(_, revision)| *revision);
                let k_label = format!("{KEYCHAIN_FORM_PREFIX}{rev}.edit.label");
                let k_priv = format!("{KEYCHAIN_FORM_PREFIX}{rev}.edit.priv");
                let k_pub = format!("{KEYCHAIN_FORM_PREFIX}{rev}.edit.pub");
                let k_cert = format!("{KEYCHAIN_FORM_PREFIX}{rev}.edit.cert");
                let k_pass = format!("{KEYCHAIN_FORM_PREFIX}{rev}.edit.pass");

                let initial_priv = state
                    .key_private_pems
                    .get(&k.id)
                    .cloned()
                    .unwrap_or_default();
                let initial_cert = state
                    .key_certificates
                    .get(&k.id)
                    .cloned()
                    .unwrap_or_default();
                let file_path = state.key_file_paths.get(&k.id).cloned();
                let is_reference = file_path.is_some() && initial_priv.is_empty();

                let live_label = live_input_value(input_owner, &k_label, &k.label, cx);
                let live_priv = live_input_value(input_owner, &k_priv, &initial_priv, cx);
                let save_disabled =
                    trim_key_field(&live_label).is_empty() || (!is_reference && trim_key_field(&live_priv).is_empty());

                let weak_save = cx.entity().downgrade();
                let on_save = on_action.clone();
                let weak_sp = cx.entity().downgrade();
                let on_sp = on_action.clone();
                let weak_exp = cx.entity().downgrade();
                let on_exp = on_action.clone();
                let k_l_s = k_label.clone();
                let k_priv_s = k_priv.clone();
                let k_pub_s = k_pub.clone();
                let k_cert_s = k_cert.clone();
                let k_p_s = k_pass.clone();
                let save_pass_flag = state.draft_edit_save_passphrase;

                panel = panel.reveal_focused_rows(rev).inline_shadow(false).child(
                    key_field(messages.text("keychain.edit.labelRequired"), ui.foreground).child(
                        VaultLiveInput::new(
                            k_label,
                            k.label.clone(),
                            messages.text("keychain.edit.keyLabelPlaceholder"),
                            ui,
                        )
                        .size(NcInputSize::HostField),
                    ),
                );
                if is_reference {
                    if let Some(fp) = file_path.filter(|path| !path.is_empty()) {
                        panel = panel.child(
                            key_field(messages.text("keychain.edit.filePath"), ui.muted_foreground)
                                .child(
                                    div()
                                        .debug_selector(|| "keychain-reference-row".into())
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .p(px(8.))
                                        .rounded(px(RADIUS_MD))
                                        .bg(ui.secondary.alpha(0.50))
                                        .border_1()
                                        .border_color(ui.border.alpha(0.60))
                                        .child(
                                            Icon::new(IconName::FileKey)
                                                .size(px(14.))
                                                .flex_none()
                                                .text_color(ui.primary),
                                        )
                                        .child(
                                            div()
                                                .id("keychain-reference-path")
                                                .debug_selector(|| "keychain-reference-path".into())
                                                .min_w_0()
                                                .truncate()
                                                .font_family(MONO_FONT_FAMILY)
                                                .text_size(px(12.))
                                                .line_height(px(16.))
                                                .text_color(ui.foreground)
                                                .child(fp.clone())
                                                .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(fp.clone()).build(w, cx)),
                                        ),
                                ),
                        );
                    }
                } else {
                    panel = panel
                        .child(
                            super::aside_generate_import::material_tab(key_field(
                                messages.text("keychain.edit.privateKeyRequired"),
                                ui.destructive,
                            )
                            .debug_selector(|| "keychain-edit-private".into()))
                            .child(
                                VaultLiveTextarea::new(
                                    k_priv,
                                    initial_priv,
                                    "-----BEGIN OPENSSH PRIVATE KEY-----",
                                    ui,
                                )
                                .resize_vertical("keychain-edit-private-resize", 180.)
                                .monospace(true),
                            ),
                        )
                        .child(
                            super::aside_generate_import::material_tab(key_field(
                                messages.text("keychain.edit.publicKey"),
                                ui.muted_foreground,
                            ))
                            .child(
                                VaultLiveTextarea::new(
                                    k_pub,
                                    k.public_key.clone(),
                                    "ssh-ed25519 AAAA...",
                                    ui,
                                )
                                .resize_vertical("keychain-edit-public-resize", 80.)
                                .monospace(true),
                            ),
                        )
                        .child(
                            super::aside_generate_import::material_tab(key_field(
                                messages.text("keychain.edit.certificate"),
                                ui.muted_foreground,
                            ))
                            .child(
                                VaultLiveTextarea::new(
                                    k_cert,
                                    initial_cert,
                                    messages.text("keychain.edit.certificatePlaceholder"),
                                    ui,
                                )
                                .resize_vertical("keychain-edit-cert-resize", 60.)
                                .monospace(true),
                            ),
                        );
                }

                panel =
                    panel
                        .child(
                            key_field(messages.text("terminal.auth.passphrase"), ui.foreground)
                                .child(
                                    passphrase::Passphrase {
                                        key: k_pass,
                                        tokens: *ui,
                                        kind: state.edit_passphrase.clone()
                                                .map(passphrase::SecretKind::Edit)
                                                .unwrap_or(passphrase::SecretKind::Key),
                                    },
                                )
                                .child(
                                    div().mt(px(8.)).child(
                                        passphrase::Remember(NcCheckbox::new(
                                            "edit-save-passphrase",
                                            state.draft_edit_save_passphrase,
                                            ui,
                                        )
                                        .native_checkbox(16., ui.primary)
                                        .on_change(move |_, window, cx| {
                                            if let Some(view) = weak_sp.upgrade() {
                                                let cb = on_sp.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(v, KeychainAction::ToggleEditSavePassphrase, window, cx);
                                                });
                                            }
                                        })),
                                    ),
                                ),
                        )
                        .when(!is_reference, |p| {
                            p.child(key_export_section(
                                ui,
                                messages.text("keychain.edit.keyExport"),
                                NcButton::new("keychain-edit-export", ui)
                                    .label(messages.text("keychain.edit.exportToHost"))
                                    .accessibility_label(messages.text("keychain.edit.exportToHost"))
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_exp.upgrade() {
                                            let cb = on_exp.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    KeychainAction::OpenAside(
                                                        KeychainAside::ExportToHost(idx),
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            ))
                        })
                        .child(
                            div().w_full().flex_none().mt(px(16.)).child(
                                NcButton::new("keychain-edit-save", ui)
                                    .variant(NcButtonVariant::Default)
                                    .size(NcButtonSize::Default)
                                    .height(px(44.))
                                    .full_width()
                                    .disabled(save_disabled)
                                    .accessibility_label(messages.text("common.saveChanges"))
                                    .label(messages.text("common.saveChanges"))
                                    .on_click(move |_, window, cx| {
                                        let label = live_input_value(
                                            window.window_handle().window_id(),
                                            &k_l_s,
                                            "",
                                            cx,
                                        );
                                        let private_key = live_input_value(
                                            window.window_handle().window_id(),
                                            &k_priv_s,
                                            "",
                                            cx,
                                        );
                                        let public_key = live_input_value(
                                            window.window_handle().window_id(),
                                            &k_pub_s,
                                            "",
                                            cx,
                                        );
                                        let certificate = live_input_value(
                                            window.window_handle().window_id(),
                                            &k_cert_s,
                                            "",
                                            cx,
                                        );
                                        let passphrase = live_input_value(
                                            window.window_handle().window_id(),
                                            &k_p_s,
                                            "",
                                            cx,
                                        );
                                        if trim_key_field(&label).is_empty()
                                            || (!is_reference && trim_key_field(&private_key).is_empty())
                                        {
                                            return;
                                        }
                                        if let Some(view) = weak_save.upgrade() {
                                            let cb = on_save.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    KeychainAction::ConfirmEditKeyFull {
                                                        idx,
                                                        label,
                                                        private_key,
                                                        public_key,
                                                        certificate,
                                                        passphrase,
                                                        save_passphrase: save_pass_flag,
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            ),
                        );
            }
        }
        KeychainAside::ExportToHost(idx) => return super::aside_export::populate_export(
            panel, input_owner, ui, state, host_groups, ungrouped_hosts, idx, rev, messages, on_action, cx,
        ),
        _ => {}
    }
    panel
}
