use super::*;

pub(super) fn generate_panel<V: 'static>(
    panel: NcAsidePanel,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    state: &KeychainState,
    field: impl Fn(&'static str, bool) -> Div,
    rev: u64,
    on_action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcAsidePanel {
    let messages = crate::chrome::i18n::Messages::current(cx);

    let k_label = format!("{KEYCHAIN_FORM_PREFIX}{rev}.gen.label");
    let k_pass = format!("{KEYCHAIN_FORM_PREFIX}{rev}.gen.pass");
    let is_fido = state.generate_algo == "ED25519-SK"
        || state.generate_algo == "ECDSA-SK"
        || state.generate_algo.contains("FIDO2")
        || state.generate_algo.contains("-SK");
    let is_rsa = state.generate_algo.starts_with("RSA");
    let is_ecdsa = state.generate_algo == "ECDSA" || state.generate_algo == "ECDSA P-256";
    let current_label = live_input_value(input_owner, &k_label, "", cx);
    let generate_disabled = state.is_generating || trim_key_field(&current_label).is_empty();

    let weak_res = cx.entity().downgrade();
    let on_res = on_action.clone();
    let weak_ver = cx.entity().downgrade();
    let on_ver = on_action.clone();
    let weak_save_p = cx.entity().downgrade();
    let on_save_p = on_action.clone();
    let weak_confirm = cx.entity().downgrade();
    let on_confirm = on_action.clone();
    let k_l_s = k_label.clone();
    let k_p_s = k_pass.clone();

    use crate::chrome::vault::aside::choice::host_choice;
    const ALGORITHMS: [&str; 5] = ["ED25519", "ECDSA", "RSA", "ED25519-SK", "ECDSA-SK"];
    let weak_algo = cx.entity().downgrade();
    let cb_algo = on_action.clone();
    let weak_size = weak_algo.clone();
    let cb_size = on_action.clone();
    let busy = state.is_generating;
    let menu_width = ResizeLayoutGlobal::snapshot(input_owner, cx)
        .dims
        .vault_utility_aside_width
        - 34.;
    let mut key_details = panel
        .inline_shadow(false)
        .reveal_focused_rows(rev)
        .content_gap(20.)
        .form_row(24, 0,
            field("keychain.field.label", false).child(
                VaultLiveInput::new(
                    k_label,
                    "",
                    messages.text("keychain.generate.labelPlaceholder"),
                    ui,
                )
                .size(NcInputSize::HostField)
                .disabled(busy),
            ),
        )
        .child(
            host_choice(
                "gen-algo",
                40.,
                state.generate_algo.to_string(),
                ALGORITHMS
                    .iter()
                    .map(|k| (k.to_string(), k.to_string()))
                    .collect(),
                ui,
                move |selected, w, cx| {
                    if busy {
                        return;
                    }
                    let Some(&algo) = ALGORITHMS.iter().find(|a| **a == selected)
                    else {
                        return;
                    };
                    if let Some(view) = weak_algo.upgrade() {
                        view.update(cx, |v, cx| {
                            cb_algo(v, KeychainAction::SelectGenerateAlgo(algo), w, cx)
                        });
                    }
                },
            )
            .labelled("generate-key-type", "keychain.generate.keyType")
            .disabled(busy).menu_width(menu_width)
            .grouped(vec![
                (0, messages.text("keychain.generate.standardKeys").into()),
                (3, messages.text("keychain.generate.securityKeys").into()),
            ]),
        );
    if is_rsa || is_ecdsa {
        let sizes = if is_rsa {
            [4096, 2048, 1024]
        } else {
            [256, 384, 521]
        };
        let selected = state.generate_key_size.unwrap_or(sizes[0]);
        let options = sizes
            .into_iter()
            .map(|bits| {
                (
                    bits.to_string(),
                    if is_rsa {
                        format!("{bits} bits")
                    } else {
                        format!("P-{bits}")
                    },
                )
            })
            .collect();
        key_details = key_details.child(
            host_choice(
                "gen-size",
                40.,
                selected.to_string(),
                options,
                ui,
                move |selected, w, cx| {
                    if busy {
                        return;
                    }
                    if let (Some(view), Ok(bits)) =
                        (weak_size.upgrade(), selected.parse())
                    {
                        view.update(cx, |v, cx| {
                            cb_size(
                                v,
                                KeychainAction::SelectGenerateKeySize(bits),
                                w,
                                cx,
                            )
                        });
                    }
                },
            )
            .labelled("generate-key-size", "keychain.generate.keySize")
            .disabled(busy).menu_width(menu_width),
        );
    }
    if !is_fido {
        key_details = key_details.child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(16.))
                .child(
                    field("terminal.auth.passphrase", false).child(passphrase::Passphrase {
                        key: k_pass,
                        tokens: *ui,
                        kind: passphrase::SecretKind::Generate {
                            busy: state.is_generating,
                        },
                    }),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(messages.text("keychain.generate.savePassphrase")),
                        )
                        .child({
                            let control = NcSwitch::new(
                                "gen-save-passphrase",
                                state.generate_save_passphrase,
                                ui,
                            )
                            .size(NcSwitchSize::Standard)
                            .disabled(busy)
                            .on_change(move |_, window, cx| {
                                if let Some(view) = weak_save_p.upgrade() {
                                    let cb = on_save_p.clone();
                                    view.update(cx, |v, cx| {
                                        cb(
                                            v,
                                            KeychainAction::ToggleGenerateSavePassphrase,
                                            window,
                                            cx,
                                        );
                                    });
                                }
                            });
                            match &state.generate_save_passphrase_focus {
                                Some(focus) => control.labelled_focus(
                                    focus.clone(),
                                    messages.text("keychain.generate.savePassphrase"),
                                ),
                                None => control,
                            }
                        }),
                ),
        );
    }

    key_details = key_details.when(is_fido, |card| {
        // The final option has 14px of padding and a 1px bottom border.
        card.form_row(0, 15,
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(16.))
                .child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(12.))
                        .rounded(px(RADIUS_MD))
                        .bg(ui.muted.alpha(0.4))
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(10.))
                        .child(
                            Icon::new(IconName::Usb)
                                .size(px(15.))
                                .mt(px(2.))
                                .flex_none()
                                .text_color(ui.muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(12.))
                                .line_height(px(19.5))
                                .text_color(ui.muted_foreground)
                                .child(messages.text("keychain.generate.fidoHint")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .border_t_1()
                        .border_b_1()
                        .border_color(ui.border.alpha(0.5))
                        .child(
                            hardware_option(
                                messages.text("keychain.generate.resident"),
                                messages.text("keychain.generate.residentDesc"),
                                ui,
                            )
                            .child({
                                let control = NcSwitch::new(
                                    "gen-fido2-resident",
                                    state.generate_fido2_resident,
                                    ui,
                                )
                                .size(NcSwitchSize::Standard)
                                .disabled(state.is_generating)
                                .on_change(move |_, window, cx| {
                                    if let Some(view) = weak_res.upgrade() {
                                        let cb = on_res.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, KeychainAction::ToggleFido2Resident, window, cx);
                                        });
                                    }
                                });
                                match &state.fido_option_focus {
                                    Some(focus) => control.labelled_focus(
                                        focus[0].clone(),
                                        messages.text("keychain.generate.resident"),
                                    ),
                                    None => control,
                                }
                            }),
                        )
                        .child(
                            hardware_option(
                                messages.text("keychain.generate.verifyRequired"),
                                messages.text("keychain.generate.verifyRequiredDesc"),
                                ui,
                            )
                            .border_t_1()
                            .border_color(ui.border.alpha(0.5))
                            .child({
                                let control = NcSwitch::new(
                                    "gen-fido2-verify",
                                    state.generate_fido2_verify_required,
                                    ui,
                                )
                                .size(NcSwitchSize::Standard)
                                .disabled(state.is_generating)
                                .on_change(move |_, window, cx| {
                                    if let Some(view) = weak_ver.upgrade() {
                                        let cb = on_ver.clone();
                                        view.update(cx, |v, cx| {
                                            cb(
                                                v,
                                                KeychainAction::ToggleFido2VerifyRequired,
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                });
                                match &state.fido_option_focus {
                                    Some(focus) => control.labelled_focus(
                                        focus[1].clone(),
                                        messages.text("keychain.generate.verifyRequired"),
                                    ),
                                    None => control,
                                }
                            }),
                        ),
                ),
        )
    });
    key_details.child(
        NcButton::new("keychain-confirm-generate", ui)
            .variant(NcButtonVariant::Default)
            .size(NcButtonSize::Default)
            .full_width()
            .disabled(generate_disabled)
            .loading(busy)
            .accessibility_label(messages.text(if busy {
                "keychain.generate.generating"
            } else {
                "keychain.generate.generateSave"
            }))
            .label(if state.is_generating {
                messages.text("keychain.generate.generating")
            } else {
                messages.text("keychain.generate.generateSave")
            })
            .on_click(move |_, window, cx| {
                let label =
                    live_input_value(window.window_handle().window_id(), &k_l_s, "", cx);
                let passphrase =
                    live_input_value(window.window_handle().window_id(), &k_p_s, "", cx);
                let label = trim_key_field(&label);
                let comment = format!("{label}@netcatty");
                if label.is_empty() {
                    return;
                }
                if let Some(view) = weak_confirm.upgrade() {
                    let cb = on_confirm.clone();
                    view.update(cx, |v, cx| {
                        cb(
                            v,
                            KeychainAction::ConfirmGenerateKeyWith {
                                label: label.to_owned(),
                                passphrase,
                                comment,
                            },
                            window,
                            cx,
                        );
                    });
                }
            }),
    )
}

fn hardware_option(label: &'static str, description: &'static str, ui: &UiTokens) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .py(px(14.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).child(label))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(19.5))
                        .whitespace_normal()
                        .text_color(ui.muted_foreground)
                        .child(description),
                ),
        )
}
