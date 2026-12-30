use super::*;

/// Render dedicated modal overlays matching `PassphraseModal.tsx` (500px),
/// `KeyboardInteractiveModal.tsx` (425px, non-dismissable by Esc/outside click),
/// `FidoPromptModal.tsx` (400px, all 4 modes: pin/touch/confirm/recovery), and
/// `MultilinePasteConfirmDialog.tsx` (520px, editable monospace textarea + 3 footer actions).
#[allow(clippy::too_many_arguments)]
pub fn render_prompt_modal<F>(
    messages: netcatty_ui::i18n::Messages,
    viewport_width: gpui_kit::Pixels,
    prompt: &TerminalPrompt,
    prompt_inputs: &[Entity<InputState>],
    prompt_textarea: Option<&Entity<TextareaState>>,
    prompt_revealed: &[bool],
    remember: bool,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let is_non_dismissable = matches!(prompt, TerminalPrompt::KeyboardInteractive { .. });
    let on_esc = on_action.clone();
    let on_backdrop = on_action.clone();
    let paste_dialog=matches!(prompt, TerminalPrompt::MultilinePasteConfirm{..});
    let card_width = match prompt {
        TerminalPrompt::Passphrase { .. } => 500.0,
        TerminalPrompt::KeyboardInteractive { .. } => 425.0,
        TerminalPrompt::FidoTouch { .. } | TerminalPrompt::FidoPrompt { .. } => 400.0,
        TerminalPrompt::MultilinePasteConfirm { .. } => 520.0,
        _ => 440.0,
    };

    let mut card = div()
        .w(px(card_width).min((viewport_width-px(32.)).max(px(1.))))
        .rounded(px(12.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_lg()
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, window, cx| {
            // `KeyboardInteractiveModal` is intentionally non-dismissable by Escape (`04b-090`).
            if !is_non_dismissable && ev.keystroke.key.eq_ignore_ascii_case("escape") {
                cx.stop_propagation();
                on_esc(TerminalChromeAction::DismissPrompt, window, cx);
            }
        });

    match prompt {
        TerminalPrompt::Passphrase {
            key_label,
            allow_remember,
            ..
        } => {
            // 1:1 `PassphraseModal.tsx:92-183`
            let on_cancel = on_action.clone();
            let on_submit = on_action.clone();
            let on_remember = on_action.clone();
            let on_mask = on_action;
            let revealed = prompt_revealed.first().copied().unwrap_or(false);

            let mut body = div()
                .p(px(24.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .h(px(40.0))
                                .w(px(40.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(colors.accent.opacity(0.12))
                                .text_color(colors.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::KeyRound).size(px(20.0))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.surface_fg)
                                        .child("Unlock SSH Key"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_fg)
                                        .child(SharedString::from(format!(
                                            "Enter the passphrase for {key_label}"
                                        ))),
                                ),
                        ),
                );
            let mut field_col = div().flex().flex_col().gap(px(8.0)).child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.surface_fg)
                    .child("Passphrase"),
            );
            if let Some(input) = prompt_inputs.first() {
                field_col = field_col.child(render_modal_password_field(
                    input,
                    revealed,
                    colors,
                    move |w, cx| on_mask(TerminalChromeAction::TogglePromptMask(0), w, cx),
                ));
            }
            if *allow_remember {
                field_col = field_col.child(render_remember_checkbox(remember, colors, move |w, cx| {
                    on_remember(TerminalChromeAction::TogglePromptRemember, w, cx);
                }));
            }
            body = body.child(field_col).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(4.0))
                    .child(modal_btn("Cancel", false, colors, move |window, cx| {
                        on_cancel(TerminalChromeAction::DismissPrompt, window, cx)
                    }))
                    .child(modal_btn("Unlock", true, colors, move |window, cx| {
                        on_submit(TerminalChromeAction::SubmitPrompt, window, cx)
                    })),
            );
            card = card.child(body);
        }
        TerminalPrompt::KeyboardInteractive {
            name,
            instructions,
            prompts,
            totp_suggestion,
            save_password,
            ..
        } => {
            // 1:1 `KeyboardInteractiveModal.tsx:270-388` (`04b-088..096`)
            let on_cancel = on_action.clone();
            let on_submit = on_action.clone();
            let guidance = keyboard_interactive_guidance(name, None, instructions, prompts);
            let placements = if totp_suggestion.is_some() {
                visible_totp_fill_placements(prompts)
            } else {
                vec![TotpFillPlacement::Hidden; prompts.len()]
            };
            let password_prompt_idx = first_password_prompt_index(prompts);
            let can_save_password = save_password.is_some();

            let mut body = div()
                .p(px(24.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .h(px(40.0))
                                .w(px(40.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(colors.accent.opacity(0.12))
                                .text_color(colors.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::KeyRound).size(px(20.0))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.surface_fg)
                                        .child("Authentication Required"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_fg)
                                        .child("Respond to the server authentication challenge."),
                                ),
                        ),
                );
            if !guidance.is_empty() {
                body = body.child(
                    div()
                        .max_h(px(144.0))
                        .overflow_hidden()
                        .text_xs()
                        .text_color(colors.muted_fg)
                        .child(SharedString::from(guidance)),
                );
            }
            for (idx, (p_text, echo)) in prompts.iter().enumerate() {
                let clean_label = keyboard_interactive_field_label(p_text, "Verification code");
                let mut label_row = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.surface_fg)
                            .child(SharedString::from(clean_label)),
                    );
                let placement = placements.get(idx).copied().unwrap_or(TotpFillPlacement::Hidden);
                if placement != TotpFillPlacement::Hidden {
                    if let Some(code) = totp_suggestion {
                        let generator = code.clone();
                        let on_totp = on_action.clone();
                        label_row = label_row.child(
                            div()
                                .debug_selector(move||format!("keyboard-interactive-fill-{idx}"))
                                .h(px(28.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .bg(colors.toolbar_btn_hover)
                                .text_size(px(11.0))
                                .text_color(colors.surface_fg)
                                .font_weight(FontWeight::NORMAL)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    let Some(code) = generator.current() else { return; };
                                    on_totp(
                                        TerminalChromeAction::ApplyTotpSuggestionAt {
                                            index: idx,
                                            code,
                                        },
                                        w,
                                        cx,
                                    );
                                })
                                .child("Fill TOTP"),
                        );
                    }
                }
                let mut field = div().flex().flex_col().gap(px(6.0)).child(label_row);
                if let Some(input) = prompt_inputs.get(idx) {
                    if *echo {
                        field = field.child(render_modal_input_field(Input::new(input), colors));
                    } else {
                        let revealed = prompt_revealed.get(idx).copied().unwrap_or(false);
                        let on_mask = on_action.clone();
                        field = field.child(render_modal_password_field(
                            input,
                            revealed,
                            colors,
                            move |w, cx| on_mask(TerminalChromeAction::TogglePromptMask(idx), w, cx),
                        ));
                    }
                }
                // Save password checkbox — first-factor password prompt ONLY (`04b-088`, `04b-095`, `04b-096`).
                if can_save_password && password_prompt_idx == Some(idx) {
                    let on_rem = on_action.clone();
                    field = field.child(render_remember_checkbox(remember, colors, move |w, cx| {
                        on_rem(TerminalChromeAction::TogglePromptRemember, w, cx);
                    }));
                }
                body = body.child(field);
            }
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(4.0))
                    .child(modal_btn("Cancel", false, colors, move |window, cx| {
                        on_cancel(TerminalChromeAction::DismissPrompt, window, cx)
                    }))
                    .child(modal_btn("Submit", true, colors, move |window, cx| {
                        on_submit(TerminalChromeAction::SubmitPrompt, window, cx)
                    })),
            );
            card = card.child(body);
        }
        TerminalPrompt::FidoTouch { message, .. } => {
            // 1:1 `FidoPromptModal.tsx:83-149` — 2 concentric animated expanding pulse rings
            // + breathing 64x64 Hand badge + animated pulsing status dot + full-bleed footer bar!
            let on_cancel = on_action;
            let accent = colors.accent;

            let pulse_ring_1 = div()
                .absolute()
                .rounded_full()
                .border_2()
                .with_animation(
                    "fido-ring-1",
                    Animation::new(Duration::from_millis(1800)).repeat(),
                    move |ring, delta| {
                        let size_px = 56.0 + 40.0 * delta;
                        let inset = (96.0 - size_px) * 0.5;
                        let alpha = (1.0 - delta).powi(2) * 0.40;
                        ring.left(px(inset))
                            .top(px(inset))
                            .w(px(size_px))
                            .h(px(size_px))
                            .bg(accent.opacity(alpha * 0.25))
                            .border_color(accent.opacity(alpha))
                    },
                );

            let pulse_ring_2 = div()
                .absolute()
                .rounded_full()
                .border_2()
                .with_animation(
                    "fido-ring-2",
                    Animation::new(Duration::from_millis(1800)).repeat(),
                    move |ring, delta| {
                        let shifted = (delta + 0.5) % 1.0;
                        let size_px = 56.0 + 40.0 * shifted;
                        let inset = (96.0 - size_px) * 0.5;
                        let alpha = (1.0 - shifted).powi(2) * 0.40;
                        ring.left(px(inset))
                            .top(px(inset))
                            .w(px(size_px))
                            .h(px(size_px))
                            .bg(accent.opacity(alpha * 0.25))
                            .border_color(accent.opacity(alpha))
                    },
                );

            let hand_badge = div()
                .relative()
                .h(px(64.0))
                .w(px(64.0))
                .rounded_full()
                .bg(accent.opacity(0.12))
                .text_color(accent)
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::Hand).size(px(30.0)))
                .with_animation(
                    "fido-hand-breathe",
                    Animation::new(Duration::from_millis(1800))
                        .repeat()
                        .with_easing(ease_in_out),
                    move |el, delta| {
                        let wave = (delta * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                        el.bg(accent.opacity(0.08 + 0.10 * wave))
                    },
                );

            let status_dot = div()
                .h(px(6.0))
                .w(px(6.0))
                .rounded_full()
                .bg(accent)
                .with_animation(
                    "fido-status-dot",
                    Animation::new(Duration::from_millis(1200))
                        .repeat()
                        .with_easing(ease_in_out),
                    |dot, delta| {
                        let wave = (delta * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                        dot.opacity(0.35 + 0.65 * wave)
                    },
                );

            card = card
                .child(
                    div()
                        .px(px(24.0))
                        .pt(px(28.0))
                        .pb(px(20.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .relative()
                                .mb(px(20.0))
                                .h(px(96.0))
                                .w(px(96.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(pulse_ring_1)
                                .child(pulse_ring_2)
                                .child(hand_badge),
                        )
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.surface_fg)
                                .child("Touch Your Security Key"),
                        )
                        .child(
                            div()
                                .mt(px(8.0))
                                .text_xs()
                                .text_color(colors.muted_fg)
                                .child(SharedString::from(message.clone())),
                        )
                        .child(
                            div()
                                .mt(px(18.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(8.0))
                                .text_xs()
                                .text_color(colors.muted_fg)
                                .child(status_dot)
                                .child("Waiting for security key touch..."),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(24.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(colors.border.opacity(0.55))
                        .bg(colors.toolbar_btn_hover.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(render_ghost_small_btn("Cancel", colors, move |w, cx| {
                            on_cancel(TerminalChromeAction::DismissPrompt, w, cx)
                        })),
                );
        }
        TerminalPrompt::FidoPrompt {
            kind,
            title,
            message,
            key_name,
            notification_only,
            reason,
            allow_password_fallback,
            ..
        } => {
            // 1:1 `FidoPromptModal.tsx:42-150` covering ALL 4 modes (`pin`, `touch`, `confirm`, `recovery`)
            let accent = colors.accent;
            let on_cancel = on_action.clone();
            let on_submit = on_action.clone();
            let on_fallback = on_action.clone();
            let on_mask = on_action;
            let is_touch = matches!(kind, FidoPromptKind::Touch | FidoPromptKind::Confirm);
            let is_recovery = *kind == FidoPromptKind::Recovery;
            let key_display = key_name.as_deref().unwrap_or("FIDO2");
            let msg_trimmed = message.as_deref().map(str::trim).filter(|m| !m.is_empty());
            let is_err_msg = fido_is_error_prompt(msg_trimmed);

            let mut content = div().px(px(24.0)).pt(px(24.0)).pb(px(16.0)).flex().flex_col();

            if is_recovery {
                let (rec_icon, rec_title, rec_desc) = match reason {
                    FidoRecoveryReason::DeviceUnavailable => (
                        IconName::Usb,
                        "Security Key Not Detected",
                        "Insert or reconnect your FIDO2 security key and try again.",
                    ),
                    FidoRecoveryReason::Timeout => (
                        IconName::Clock3,
                        "Security Key Timed Out",
                        "No response was received from your security key in time.",
                    ),
                    FidoRecoveryReason::PinFailed => (
                        IconName::ShieldAlert,
                        "Security Key PIN Failed",
                        "PIN verification failed. Check your PIN and try again.",
                    ),
                    FidoRecoveryReason::Failed => (
                        IconName::ShieldAlert,
                        "Security Key Authentication Failed",
                        "Authentication with the security key did not succeed.",
                    ),
                };
                let mut rec_body = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .mb(px(18.0))
                            .h(px(64.0))
                            .w(px(64.0))
                            .rounded_full()
                            .bg(accent.opacity(0.10))
                            .text_color(accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(rec_icon).size(px(28.0))),
                    )
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.surface_fg)
                            .child(rec_title),
                    );
                if let Some(kn) = key_name.as_deref().filter(|s| !s.is_empty()) {
                    rec_body = rec_body.child(
                        div()
                            .mt(px(6.0))
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.surface_fg)
                            .truncate()
                            .child(SharedString::from(kn.to_string())),
                    );
                }
                rec_body = rec_body.child(
                    div()
                        .mt(px(6.0))
                        .text_xs()
                        .text_color(colors.muted_fg)
                        .child(rec_desc),
                );
                content = content.child(rec_body);
            } else if is_touch {
                let pulse_ring_1 = div()
                    .absolute()
                    .rounded_full()
                    .border_2()
                    .with_animation(
                        "fido-p-ring-1",
                        Animation::new(Duration::from_millis(1800)).repeat(),
                        move |ring, delta| {
                            let size_px = 56.0 + 40.0 * delta;
                            let inset = (96.0 - size_px) * 0.5;
                            let alpha = (1.0 - delta).powi(2) * 0.40;
                            ring.left(px(inset))
                                .top(px(inset))
                                .w(px(size_px))
                                .h(px(size_px))
                                .border_color(accent.opacity(alpha))
                                .bg(accent.opacity(alpha * 0.14))
                        },
                    );
                let hand_badge = div()
                    .h(px(64.0))
                    .w(px(64.0))
                    .rounded_full()
                    .bg(accent.opacity(0.12))
                    .text_color(accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Hand).size(px(28.0)));
                let status_dot = div()
                    .h(px(6.0))
                    .w(px(6.0))
                    .rounded_full()
                    .bg(accent)
                    .with_animation(
                        "fido-p-status-dot",
                        Animation::new(Duration::from_millis(1200))
                            .repeat()
                            .with_easing(ease_in_out),
                        |dot, delta| {
                            let wave = (delta * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                            dot.opacity(0.35 + 0.65 * wave)
                        },
                    );
                let mut touch_body = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .mb(px(18.0))
                            .h(px(96.0))
                            .w(px(96.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(pulse_ring_1)
                            .child(hand_badge),
                    )
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.surface_fg)
                            .child(SharedString::from(
                                title
                                    .clone()
                                    .unwrap_or_else(|| "Touch Your Security Key".to_string()),
                            )),
                    );
                if let Some(kn) = key_name.as_deref().filter(|s| !s.is_empty()) {
                    touch_body = touch_body.child(
                        div()
                            .mt(px(6.0))
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.surface_fg)
                            .truncate()
                            .child(SharedString::from(kn.to_string())),
                    );
                }
                touch_body = touch_body
                    .child(
                        div()
                            .mt(px(6.0))
                            .text_xs()
                            .text_color(colors.muted_fg)
                            .child(SharedString::from(format!(
                                "Confirm user presence on {key_display}."
                            ))),
                    )
                    .child(
                        div()
                            .mt(px(14.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_xs()
                            .text_color(colors.muted_fg)
                            .child(status_dot)
                            .child(if *notification_only {
                                "This prompt will close automatically once confirmed."
                            } else {
                                "Waiting for security key touch..."
                            }),
                    );
                content = content.child(touch_body);
            } else {
                // PIN mode (`04b-081`)
                let has_pin_and_touch = fido_has_pin_and_touch(*kind, msg_trimmed);
                let desc = if has_pin_and_touch {
                    format!("Enter the PIN for {key_display}, then touch your security key.")
                } else {
                    format!("Enter the PIN for {key_display} to continue.")
                };
                let revealed = prompt_revealed.first().copied().unwrap_or(false);
                let mut pin_body = div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .h(px(40.0))
                                    .w(px(40.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(accent.opacity(0.10))
                                    .text_color(accent)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(IconName::KeyRound).size(px(20.0))),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colors.surface_fg)
                                            .child(SharedString::from(
                                                title
                                                    .clone()
                                                    .unwrap_or_else(|| "Security Key PIN".to_string()),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_fg)
                                            .child(SharedString::from(desc)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.surface_fg)
                            .child("PIN"),
                    );
                if let Some(pin_inp) = prompt_inputs.first() {
                    pin_body = pin_body.child(render_modal_password_field(
                        pin_inp,
                        revealed,
                        colors,
                        move |w, cx| on_mask(TerminalChromeAction::TogglePromptMask(0), w, cx),
                    ));
                }
                content = content.child(pin_body);
            }

            if let Some(m) = msg_trimmed {
                content = content.child(
                    div()
                        .mt(px(10.0))
                        .text_xs()
                        .text_color(if is_err_msg {
                            colors.status_disconnected
                        } else {
                            colors.muted_fg
                        })
                        .child(SharedString::from(m.to_string())),
                );
            }

            let mut footer = div()
                .w_full()
                .px(px(24.0))
                .py(px(12.0))
                .border_t_1()
                .border_color(colors.border.opacity(0.55))
                .bg(colors.toolbar_btn_hover.opacity(0.35))
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(render_ghost_small_btn(
                    if *notification_only { "Close" } else { "Cancel" },
                    colors,
                    move |w, cx| on_cancel(TerminalChromeAction::DismissPrompt, w, cx),
                ));
            if is_recovery && *allow_password_fallback {
                footer = footer.child(render_outline_small_btn(
                    "Use Password",
                    colors,
                    move |w, cx| {
                        on_fallback(
                            TerminalChromeAction::SubmitFidoResponse("fallback".to_string()),
                            w,
                            cx,
                        )
                    },
                ));
            }
            if !*notification_only {
                let cta_label = if is_recovery { "Retry" } else { "Continue" };
                footer = footer.child(modal_btn(cta_label, true, colors, move |w, cx| {
                    if is_recovery {
                        on_submit(
                            TerminalChromeAction::SubmitFidoResponse("retry".to_string()),
                            w,
                            cx,
                        )
                    } else if is_touch {
                        on_submit(
                            TerminalChromeAction::SubmitFidoResponse(String::new()),
                            w,
                            cx,
                        )
                    } else {
                        on_submit(TerminalChromeAction::SubmitPrompt, w, cx)
                    }
                }));
            }
            card = card.child(content).child(footer);
        }
        TerminalPrompt::MultilinePasteConfirm {
            text,
            line_count,
            char_count,
            ..
        } => {
            card = card.child(paste_confirm::body(
                messages, text, *line_count, *char_count, prompt_textarea, colors, on_action,
            ));
        }
        // HostKeyVerify & Password are rendered inline inside `render_connection_dialog`,
        // but keep a safe fallback here if `render_prompt_modal` is ever invoked directly.
        TerminalPrompt::HostKeyVerify { .. } | TerminalPrompt::Password { .. } => {
            return render_connection_dialog(
                messages,
                viewport_width,
                "Remote Host",
                None,
                None,
                "",
                "ssh",
                SessionStatus::Connecting,
                50,
                false,
                Some(TerminalConnectionStage::Authenticating),
                None,
                None,
                None,
                true,
                false,
                false,
                None,
                true,
                None,
                false,
                &[],
                Some(prompt),
                &AuthDialogUiProps::default(),
                prompt_inputs,
                prompt_revealed,
                remember,
                colors,
                on_action,
            );
        }
    }

    let animated_card = card.with_animation(
        "prompt-modal-enter",
        Animation::new(Duration::from_millis(160)).with_easing(ease_in_out),
        |el, delta| el.opacity(0.25 + 0.75 * delta).mt(px((1.0 - delta) * 6.0)),
    );

    let mut backdrop = hex_rgb(0x000000);
    backdrop.a = 0.45;

    deferred(
        div()
            .absolute()
            .inset_0()
            .when(paste_dialog,|e|e.debug_selector(||"terminal-paste-backdrop".into()).occlude())
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                if paste_dialog {on_backdrop(TerminalChromeAction::DismissPrompt,w,cx);}
            })
            .child(animated_card),
    )
    .with_priority(20)
    .into_any_element()
}

