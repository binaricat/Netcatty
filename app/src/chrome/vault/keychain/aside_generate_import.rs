use super::*;
use netcatty_domain::credentials::key_padding;

fn submitted_field(mut value: String) -> String {
    // Reuse the submitted buffer, including for large private keys.
    value.truncate(value.trim_end_matches(key_padding).len());
    let start = value.len() - value.trim_start_matches(key_padding).len();
    if start > 0 {
        value.drain(..start);
    }
    value
}

// These are plain form fields in Electron. GPUI multiline editors otherwise
// consume Tab for indentation, trapping keyboard users in pasted key material.
pub(super) fn material_tab(el: Div) -> Div {
    use gpui_kit::base::input::{IndentInline, OutdentInline};
    el.capture_action(|_: &IndentInline, w, cx| {
        cx.stop_propagation();
        w.focus_next(cx);
    })
    .capture_action(|_: &OutdentInline, w, cx| {
        cx.stop_propagation();
        w.focus_prev(cx);
    })
}

pub(super) fn populate_keychain_aside_generate_import<V: 'static>(
    mut panel: NcAsidePanel,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    state: &KeychainState,
    aside: KeychainAside,
    rev: u64,
    on_action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcAsidePanel {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let field = |label: &'static str, optional: bool| {
        // Only GenerateStandardPanel links these labels to their editable inputs.
        // Keep the label out of the tab order and never focus a disabled field.
        let target = match (aside, label) {
            (KeychainAside::Generate, "keychain.field.label") => Some(("generate-key-label", "label")),
            (KeychainAside::Generate, "terminal.auth.passphrase") => Some(("generate-key-passphrase", "pass")),
            _ => None,
        };
        let text = messages.text(label);
        let caption = if let Some((id, suffix)) = target {
            let key = format!("{KEYCHAIN_FORM_PREFIX}{rev}.gen.{suffix}");
            div()
                .id(id)
                .debug_selector(move || id.into())
                .when(!state.is_generating, |el| {
                    el.on_click(move |_, window, cx| UiInputRegistry::focus(&key, window, cx))
                })
                .child(text)
                .into_any_element()
        } else {
            text.into_any_element()
        };
        div()
            .debug_selector(move || label.into())
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(24.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(if matches!(aside, KeychainAside::Generate | KeychainAside::Import) {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(ui.foreground)
                    .child(caption)
                    .when(optional, |row| {
                        row.child(
                            div()
                                .rounded_full()
                                .px(px(8.))
                                .py(px(2.))
                                .bg(ui.muted)
                                .text_size(px(10.))
                                .line_height(px(20.))
                                .text_color(ui.muted_foreground)
                                .child(messages.text("common.optional")),
                        )
                    }),
            )
            .when(optional, |field| field.gap(px(8.)))
    };
    match aside {
        KeychainAside::Generate => {
            return super::aside_generate::generate_panel(
                panel,
                input_owner,
                ui,
                state,
                field,
                rev,
                on_action,
                cx,
            );
        }
        KeychainAside::Import => {
            let k_label = format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.label");
            let k_pem = format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.pem");
            let k_pub = format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.pub");
            let k_cert = format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.cert");
            let k_path = format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.path");
            let k_pass = format!("{KEYCHAIN_FORM_PREFIX}{rev}.imp.pass");

            let live_label = live_input_value(input_owner, &k_label, &state.draft_import_label, cx);
            let live_pem =
                live_input_value(input_owner, &k_pem, &state.draft_import_private_key, cx);
            let live_cert =
                live_input_value(input_owner, &k_cert, &state.draft_import_certificate, cx);
            let pristine = live_label.is_empty()
                && live_pem.is_empty()
                && live_cert.is_empty()
                && live_input_value(input_owner, &k_pub, &state.draft_import_public_key, cx)
                    .is_empty()
                && live_input_value(input_owner, &k_path, "", cx)
                    .is_empty()
                && live_input_value(input_owner, &k_pass, "", cx).is_empty();
            // Electron's ordinary Save Key action requires a private key.
            // Keep standalone certificates available in the advanced form.
            let advanced_import = state.import_advanced;
            let can_save = move |label: &str, pem: &str, cert: &str| {
                !trim_key_field(label).is_empty()
                    && (!trim_key_field(pem).is_empty() || (advanced_import && !trim_key_field(cert).is_empty()))
            };
            let save_disabled = !can_save(&live_label, &live_pem, &live_cert);

            let weak_confirm = cx.entity().downgrade();
            let on_confirm = on_action.clone();
            let weak_save_pass = cx.entity().downgrade();
            let on_save_pass = on_action.clone();
            let weak_pick = cx.entity().downgrade();
            let on_pick = on_action.clone();
            let pick_sequence = state.import_sequence.clone();
            let drop_sequence = pick_sequence.clone();
            let weak_drop = weak_pick.clone();
            let on_drop = on_action.clone();
            let highlight = ui.primary.alpha(0.12);
            let drop_hover = ui.primary.alpha(0.5);
            let k_l_s = k_label.clone();
            let k_pem_s = k_pem.clone();
            let k_pub_s = k_pub.clone();
            let k_cert_s = k_cert.clone();
            let k_path_s = k_path.clone();
            let k_pass_s = k_pass.clone();
            let save_pass_flag = state.draft_import_save_passphrase;
            let weak_ca = cx.entity().downgrade();
            let open_ca = on_action.clone();

            let advanced = on_action.clone();
            panel = panel
                .reveal_focused_rows(rev)
                .inline_shadow(false)
                .header_actions(
                    NcButton::new("keychain-import-advanced", ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .accessibility_label(messages.text("common.advanced"))
                        .icon(IconName::Ellipsis)
                        .active(state.import_advanced)
                        .reveal_on_group_hover(NcAsidePanel::HEADER_GROUP)
                        .on_click(cx.listener(move |v, _, w, cx| {
                            advanced(v, KeychainAction::ToggleImportAdvanced, w, cx)
                        })),
                )
                .when(state.import_advanced, |panel| {
                    panel.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_none()
                            .child(
                                div().flex_1().min_w_0().child(
                                    VaultLiveInput::new(
                                        k_path,
                                        String::new(),
                                        messages.text("keychain.edit.filePath"),
                                        ui,
                                    )
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                                ),
                            )
                            .child(
                                NcButton::new("keychain-ca-principals", ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::Compact)
                                    .label("CA / Principals")
                                    .disabled(!pristine)
                                    .on_click(move |_, w, cx| {
                                        if let Some(view) = weak_ca.upgrade() {
                                            view.update(cx, |v, cx| {
                                                open_ca(
                                                    v,
                                                    KeychainAction::OpenAside(
                                                        KeychainAside::ImportCertificate,
                                                    ),
                                                    w,
                                                    cx,
                                                )
                                            });
                                        }
                                    }),
                            ),
                    )
                })
                .child(
                    field("keychain.field.label", false).child(
                        VaultLiveInput::new(
                            k_label,
                            state.draft_import_label.clone(),
                            messages.text("keychain.field.labelPlaceholder"),
                            ui,
                        )
                        .size(NcInputSize::HostField),
                    ),
                )
                .child(
                    material_tab(field("keychain.field.privateKeyRequired", false)).child(
                        VaultLiveTextarea::new(
                            k_pem,
                            state.draft_import_private_key.clone(),
                            "-----BEGIN OPENSSH PRIVATE KEY-----",
                            ui,
                        )
                        .resize_vertical("keychain-private-resize", 120.)
                        .monospace(true),
                    ),
                )
                .child(
                    material_tab(field("keychain.field.publicKey", false)).child(
                        VaultLiveTextarea::new(
                            k_pub,
                            state.draft_import_public_key.clone(),
                            "ssh-ed25519 AAAAC3... user@host",
                            ui,
                        )
                        .resize_vertical("keychain-public-resize", 80.)
                        .monospace(true),
                    ),
                )
                .child(
                    material_tab(field("terminal.auth.certificate", true)).child(
                        VaultLiveTextarea::new(
                            k_cert,
                            state.draft_import_certificate.clone(),
                            messages.text("keychain.field.certificatePlaceholder"),
                            ui,
                        )
                        .resize_vertical("keychain-cert-resize", 80.)
                        .monospace(true),
                    ),
                )
                .child(
                    field("terminal.auth.passphrase", false).child(passphrase::Passphrase {
                        key: k_pass,
                        tokens: *ui,
                        kind: passphrase::SecretKind::Key,
                    }),
                )
                .child(
                    passphrase::Remember(NcCheckbox::new(
                        "import-save-passphrase",
                        state.draft_import_save_passphrase,
                        ui,
                    )
                    .native_checkbox(16., ui.primary)
                    .label_metrics(px(14.), px(20.))
                    .on_change(move |_, window, cx| {
                        if let Some(view) = weak_save_pass.upgrade() {
                            let cb = on_save_pass.clone();
                            view.update(cx, |v, cx| {
                                cb(v, KeychainAction::ToggleImportSavePassphrase, window, cx);
                            });
                        }
                    })),
                )
                .child(
                    div()
                        .w_full()
                        .id("keychain-import-drop")
                        .debug_selector(|| "keychain-import-drop".into())
                        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(highlight))
                        .on_drop(move |files: &ExternalPaths, w, cx| {
                            cx.stop_propagation();
                            if let Some(path) = files.0.first() {
                                import_file::read_into_import(
                                    path.clone(),
                                    import_file::PendingImport::begin(rev, &drop_sequence, w, cx),
                                    weak_drop.clone(),
                                    on_drop.clone(),
                                    w,
                                    cx,
                                );
                            }
                        })
                        .flex_none()
                        .p(px(16.0))
                        .rounded(px(RADIUS_XL))
                        .border_1()
                        .border_dashed()
                        .border_color(ui.border.alpha(0.8))
                        .hover(move |style| style.border_color(drop_hover))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .child(Icon::new(IconName::Upload).size(px(16.)))
                                .text_color(ui.muted_foreground)
                                .child(messages.text("keychain.import.dropHint")),
                        )
                        .child(
                            NcButton::new("keychain-import-from-file", ui)
                                .variant(NcButtonVariant::Secondary)
                                .size(NcButtonSize::Default)
                                .full_width()
                                .label(messages.text("keychain.import.importFromFile"))
                                .accessibility_label(messages.text("keychain.import.importFromFile"))
                                .on_click(move |_, window, cx| {
                                    let pending = import_file::PendingImport::begin(rev, &pick_sequence, window, cx);
                                    let receiver = cx.prompt_for_paths(PathPromptOptions {
                                        files: true,
                                        directories: false,
                                        multiple: false,
                                        prompt: None,
                                    });
                                    let weak = weak_pick.clone();
                                    let cb = on_pick.clone();
                                    let window_handle = window.window_handle();
                                    cx.spawn(async move |cx| {
                                        let Ok(Ok(Some(paths))) = receiver.await else {
                                            return;
                                        };
                                        let Some(path) = paths.into_iter().next() else {
                                            return;
                                        };
                                        let _ = cx.update_window(window_handle, |_, w, cx| {
                                            import_file::read_into_import(
                                                path, pending, weak, cb, w, cx,
                                            );
                                        });
                                    })
                                    .detach();
                                }),
                        ),
                )
                .child(
                    div().w_full().flex_none().child(
                        NcButton::new("keychain-confirm-import", ui)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Default)
                            .full_width()
                            .height(px(44.))
                            .disabled(save_disabled)
                            .accessibility_label(messages.text("keychain.import.saveKey"))
                            .label(messages.text("keychain.import.saveKey"))
                            .on_click(move |_, window, cx| {
                                let label = live_input_value(
                                    window.window_handle().window_id(),
                                    &k_l_s,
                                    "",
                                    cx,
                                );
                                let private_key = live_input_value(
                                    window.window_handle().window_id(),
                                    &k_pem_s,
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
                                // Keep the path draft for reopening Advanced, but a
                                // regular New Key import only submits visible fields.
                                let file_path = if advanced_import {
                                    live_input_value(window.window_handle().window_id(), &k_path_s, "", cx)
                                } else {
                                    String::new()
                                };
                                let passphrase = live_input_value(
                                    window.window_handle().window_id(),
                                    &k_pass_s,
                                    "",
                                    cx,
                                );
                                if !can_save(&label, &private_key, &certificate) {
                                    return;
                                }
                                if let Some(view) = weak_confirm.upgrade() {
                                    let cb = on_confirm.clone();
                                    view.update(cx, |v, cx| {
                                        cb(
                                            v,
                                            KeychainAction::ConfirmImportKeyFull {
                                                label: submitted_field(label),
                                                private_key: submitted_field(private_key),
                                                public_key: submitted_field(public_key),
                                                certificate: submitted_field(certificate),
                                                file_path,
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
        KeychainAside::ImportCertificate => {
            let k_label = format!("{KEYCHAIN_FORM_PREFIX}{rev}.cert.label");
            let k_ca = format!("{KEYCHAIN_FORM_PREFIX}{rev}.cert.ca");
            let k_prin = format!("{KEYCHAIN_FORM_PREFIX}{rev}.cert.principal");
            let k_pem = format!("{KEYCHAIN_FORM_PREFIX}{rev}.cert.pem");

            let live_cert_label = live_input_value(input_owner, &k_label, "", cx);
            let cert_disabled = live_cert_label.trim().is_empty()
                || live_input_value(input_owner, &k_pem, "", cx)
                    .trim()
                    .is_empty();

            let weak_confirm = cx.entity().downgrade();
            let on_confirm = on_action.clone();
            let k_l_s = k_label.clone();
            let k_ca_s = k_ca.clone();
            let k_pr_s = k_prin.clone();
            let k_pem_s = k_pem.clone();

            panel = panel
                .child(
                    NcSectionCard::new("SSH Certificate", ui)
                        .icon(IconName::BadgeCheck)
                        .child(
                            NcField::new("Certificate Label", ui)
                                .required(true)
                                .control(
                                    VaultLiveInput::new(k_label, "", "e.g. SSH User Cert", ui)
                                        .size(NcInputSize::Sm),
                                ),
                        )
                        .child(NcField::new("Signing CA", ui).control(
                            VaultLiveInput::new(k_ca, "", "SSH CA", ui).size(NcInputSize::Sm),
                        ))
                        .child(
                            NcField::new("Principals", ui).control(
                                VaultLiveInput::new(k_prin, "", "user, admin", ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        )
                        .child(
                            NcField::new("Certificate Content (-cert.pub)", ui)
                                .required(true)
                                .control(
                                    VaultLiveTextarea::new(
                                        k_pem,
                                        "",
                                        "ssh-ed25519-cert-v01@openssh.com AAAA...",
                                        ui,
                                    )
                                    .min_h(100.0)
                                    .monospace(true),
                                ),
                        ),
                )
                .footer(
                    NcButton::new("keychain-confirm-import-cert", ui)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Default)
                        .full_width()
                        .disabled(cert_disabled)
                        .accessibility_label(messages.text("keychain.action.importCertificate"))
                        .label(messages.text("keychain.action.importCertificate"))
                        .on_click(move |_, window, cx| {
                            let label = live_input_value(
                                window.window_handle().window_id(),
                                &k_l_s,
                                "",
                                cx,
                            );
                            if label.trim().is_empty() {
                                return;
                            }
                            let ca_name = live_input_value(
                                window.window_handle().window_id(),
                                &k_ca_s,
                                "",
                                cx,
                            );
                            let principal = live_input_value(
                                window.window_handle().window_id(),
                                &k_pr_s,
                                "",
                                cx,
                            );
                            let cert_pem = live_input_value(
                                window.window_handle().window_id(),
                                &k_pem_s,
                                "",
                                cx,
                            );
                            if let Some(view) = weak_confirm.upgrade() {
                                let cb = on_confirm.clone();
                                view.update(cx, |v, cx| {
                                    cb(
                                        v,
                                        KeychainAction::ConfirmImportCertificate {
                                            label,
                                            ca_name,
                                            principal,
                                            cert_pem,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }),
                );
        }
        _ => {}
    }
    panel
}
