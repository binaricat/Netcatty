use super::*;

/// Render the full 1:1 540px `TerminalConnectionDialog` overlay (`TerminalConnectionDialog.tsx`)
/// with real `DistroAvatar` SVG badge (never initials), animated 3-stage connection stepper
/// (`Plug -> Fingerprint -> Spinner/Terminal`) driven by real transport progress/stages,
/// collapsible 300-line `TerminalConnectionLogList`, inline `TerminalHostKeyVerification`,
/// inline `TerminalAuthDialog` (Password / SSH Key / Certificate / Saved Identities / Split CTA),
/// and `TerminalConnectionProgress`!
#[allow(clippy::too_many_arguments)]
pub fn render_connection_dialog<F>(
    messages: netcatty_ui::i18n::Messages,
    viewport_width: gpui_kit::Pixels,
    host_label: &str,
    distro: Option<&str>,
    avatar_override: Option<HostAvatarOverride>,
    address: &str,
    protocol: &str,
    status: SessionStatus,
    progress_value: impl Into<f64>,
    second_segment_unlocked:bool,
    connection_stage: Option<TerminalConnectionStage>,
    connection_detail: Option<&str>,
    chain_progress: Option<&ChainProgress>,
    time_left_secs: Option<u32>,
    is_awaiting_user_input: bool,
    restore_disconnected: bool,
    host_probe: bool,
    probe_summary: Option<AnyElement>,
    can_retry: bool,
    error: Option<&str>,
    show_logs: bool,
    logs: &[String],
    prompt: Option<&TerminalPrompt>,
    auth_ui: &AuthDialogUiProps<'_>,
    prompt_inputs: &[Entity<InputState>],
    prompt_revealed: &[bool],
    remember: bool,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let progress_value = progress_value.into() as f32;
    let is_connecting = matches!(status, SessionStatus::Connecting | SessionStatus::Reconnecting);
    let is_host_key = matches!(prompt, Some(TerminalPrompt::HostKeyVerify { .. }));
    let is_host_key_changed = matches!(
        prompt,
        Some(TerminalPrompt::HostKeyVerify { disputed: true, .. }
            | TerminalPrompt::HostKeyVerify { previous_fingerprint: Some(_), .. })
    );
    let needs_auth = matches!(prompt, Some(TerminalPrompt::Password { .. }));
    let has_error = error.is_some() || status == SessionStatus::Error;
    let can_dismiss = !host_probe && matches!(status, SessionStatus::Disconnected | SessionStatus::Error)
        && !needs_auth
        && !is_host_key;

    let display_title = if let Some(cp) = chain_progress {
        let hop_label = cp
            .current_host_label
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(host_label);
        let chain = messages.format("terminal.connection.chainOf", &[("current", &cp.current_hop.to_string()), ("total", &cp.total_hops.to_string())]);
        format!("{chain}: {hop_label}")
    } else {
        host_label.to_string()
    };

    let (display_protocol, display_address) = chain_progress
        .filter(|hop| hop.current_hop < hop.total_hops)
        .and_then(|hop| hop.current_host_address.as_deref())
        .filter(|address| !address.trim().is_empty())
        .map_or((protocol, address), |hop| ("ssh", hop));
    let protocol_label = match display_protocol {
        "rdp" => "RDP",
        "vnc" => "VNC",
        p if p.starts_with("plugin:") => messages.text("terminal.connection.protocol.plugin"),
        "mosh" => messages.text("terminal.connection.protocol.mosh"),
        "et" => messages.text("terminal.connection.protocol.et"),
        "telnet" => messages.text("terminal.connection.protocol.telnet"),
        "local" => messages.text("terminal.connection.protocol.local"),
        "serial" => messages.text("terminal.connection.protocol.serial"),
        _ => messages.text("terminal.connection.protocol.ssh"),
    };
    let addr_line = format!("{protocol_label} {display_address}").trim_end().to_owned();

    let amber = hex_rgb(0xf59e0b);
    let destructive = colors.status_disconnected;
    let accent = colors.accent;
    let muted_bg = colors.toolbar_btn_hover;

    // 1. Header row (`TerminalConnectionDialog.tsx:338-413`)
    let mut header_actions = div().flex().items_center().gap(px(8.0)).flex_shrink_0();
    if !needs_auth {
        let on_logs = on_action.clone();
        header_actions = header_actions.child(render_outline_small_btn(
            messages.text(if show_logs { "terminal.connection.hideLogs" } else { "terminal.connection.showLogs" }),
            colors,
            move |w, cx| on_logs(TerminalChromeAction::ToggleConnectionLogs, w, cx),
        ));
    }
    if is_connecting && !needs_auth && !is_host_key {
        let on_cancel = on_action.clone();
        header_actions = header_actions.child(render_outline_small_btn(
            messages.text("common.close"),
            colors,
            move |w, cx| on_cancel(TerminalChromeAction::CancelConnection, w, cx),
        ));
    }
    if can_dismiss {
        let on_dismiss = on_action.clone();
        let hover_bg = colors.toolbar_btn_hover;
        let fg = colors.surface_fg;
        header_actions = header_actions.child(
            div()
                .h(px(28.0))
                .w(px(28.0))
                .rounded(px(6.4))
                .flex()
                .items_center()
                .justify_center()
                .text_color(colors.muted_fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_dismiss(TerminalChromeAction::DismissConnectionDialog, w, cx);
                })
                .child(Icon::new(IconName::X).size(px(14.0))),
        );
    }

    let header = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .min_w_0()
                .flex_1()
                .child(render_host_distro_badge_with_override(
                    effective_session_distro(distro, protocol),
                    Some(protocol),
                    avatar_override,
                    AvatarSize::Md,
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(if chain_progress.is_some() { 12. } else { 16. }))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.surface_fg)
                                .truncate()
                                .child(SharedString::from(display_title)),
                        )
                        .child(
                            div()
                                .font_family("monospace")
                                .text_size(px(10.))
                                .text_color(colors.surface_fg.opacity(0.58))
                                .truncate()
                                .child(SharedString::from(addr_line)),
                        ),
                ),
        )
        .child(header_actions);

    // 2. Iconic 3-stage stepper driven by real progress_value (`TerminalConnectionDialog.tsx:415-472`)
    let (seg1_real, seg2_real) = connection_stepper_segment_widths_from_progress(
        status,
        prompt,
        progress_value,
        second_segment_unlocked,
    );
    let track_fill_color = if has_error { destructive } else { accent };
    let track_bg = colors.border.opacity(0.60);

    // Stage 1 icon: Plug
    let (s1_bg, s1_fg) = if needs_auth || is_host_key {
        (accent, hex_rgb(0xffffff))
    } else if has_error {
        (destructive.opacity(0.20), destructive)
    } else if is_connecting {
        (accent.opacity(0.15), accent)
    } else {
        (muted_bg, colors.muted_fg)
    };
    let stage1_node = div()
        .h(px(28.0))
        .w(px(28.0))
        .flex_shrink_0()
        .rounded(px(6.4))
        .bg(s1_bg)
        .text_color(s1_fg)
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(IconName::Plug).size(px(13.0)));

    // Track 1: follows real progress_value with gentle breathing pulse when connecting
    let track1_fill=connection_track::Track{id:"connection-progress-first",target:seg1_real,color:track_fill_color};
    let track1 = div()
        .relative()
        .flex_1()
        .h(px(6.0))
        .rounded_full()
        .bg(track_bg)
        .overflow_hidden()
        .child(track1_fill);

    // Stage 2 icon: Fingerprint (pulsing ring when verifying host key!)
    let stage2_node = if is_host_key {
        let pulse_color = if is_host_key_changed {
            destructive
        } else {
            amber
        };
        div()
            .h(px(28.0))
            .w(px(28.0))
            .flex_shrink_0()
            .rounded(px(6.4))
            .border_2()
            .text_color(pulse_color)
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::FingerprintPattern).size(px(13.0)))
            .with_animation(
                "conn-hostkey-pulse",
                Animation::new(Duration::from_millis(1400))
                    .repeat()
                    .with_easing(ease_in_out),
                move |node, delta| {
                    let wave = (delta * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                    node.bg(pulse_color.opacity(0.12 + 0.14 * wave))
                        .border_color(pulse_color.opacity(0.22 + 0.45 * wave))
                },
            )
            .into_any_element()
    } else {
        let (s2_bg, s2_fg) = if has_error {
            (destructive.opacity(0.20), destructive)
        } else if progress_value > 50. {
            (accent.opacity(0.15), accent)
        } else {
            (muted_bg, colors.muted_fg)
        };
        div()
            .h(px(28.0))
            .w(px(28.0))
            .flex_shrink_0()
            .rounded(px(6.4))
            .bg(s2_bg)
            .text_color(s2_fg)
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::FingerprintPattern).size(px(13.0)))
            .into_any_element()
    };

    // Track 2: follows real progress_value (`0%` until seg1 finishes!)
    let track2_fill=connection_track::Track{id:"connection-progress-second",target:seg2_real,color:track_fill_color};
    let track2 = div().debug_selector(move || {
        if seg2_real>0.0 {"connection-second-segment-filled".into()}else{"connection-second-segment-waiting".into()}
    })
        .relative()
        .flex_1()
        .h(px(6.0))
        .rounded_full()
        .bg(track_bg)
        .overflow_hidden()
        .child(track2_fill);

    // Stage 3 icon: Continuously spinning LoaderCircle while connecting, SquareTerminal otherwise!
    let (s3_bg, s3_fg) = if has_error {
        (destructive.opacity(0.20), destructive)
    } else {
        (muted_bg, colors.muted_fg)
    };
    let stage3_icon = if is_connecting {
        Icon::new(IconName::LoaderCircle)
            .size(px(13.0))
            .with_animation(
                "conn-stage3-spin",
                Animation::new(Duration::from_millis(850)).repeat(),
                |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
            )
            .into_any_element()
    } else {
        Icon::new(IconName::SquareTerminal)
            .size(px(13.0))
            .into_any_element()
    };
    let stage3_node = div()
        .h(px(28.0))
        .w(px(28.0))
        .flex_shrink_0()
        .rounded(px(6.4))
        .bg(s3_bg)
        .text_color(s3_fg)
        .flex()
        .items_center()
        .justify_center()
        .child(stage3_icon);

    let stepper = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(stage1_node)
        .child(track1)
        .child(stage2_node)
        .child(track2)
        .child(stage3_node);

    // 3. Body content (`TerminalHostKeyVerification` / `TerminalAuthDialog` / `TerminalConnectionProgress`)
    let focus_pane = on_action.clone();
    let frame = div()
        .id("terminal-connection-dialog")
        .debug_selector(|| "terminal-connection-dialog".into())
        .w(px(540.0).min(viewport_width * 0.88))
        .max_w(relative(1.0))
        .p(px(16.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(crate::themes::mix_srgb_hsla(colors.surface_fg, colors.surface_bg, 0.12))
        .bg(colors.surface_bg.opacity(0.95))
        .shadow_xl()
        .flex()
        .flex_col()
        .gap(px(12.0));
    // Constrain the reconnect card to its pane, not the window. Only the
    // details scroll; the actions stay visible even with logs expanded.
    let (mut card, reconnect_frame) = if can_dismiss {
        let details = div().id("connection-details").flex().flex_col().gap(px(12.)).flex_shrink_0();
        (details, Some(frame.max_h(relative(1.0))))
    } else {
        (frame, None)
    };
    card = card.child(header).child(stepper);

    match prompt {
        Some(TerminalPrompt::HostKeyVerify {
            hostname,
            key_type,
            fingerprint_sha256,
            disputed,
            previous_fingerprint,
            ..
        }) => {
            let is_changed = is_host_key_changed;
            let tone = if is_changed { destructive } else { amber };
            let title_text = messages.text(if *disputed {
                "terminal.hostKey.disputedTitle"
            } else if is_changed {
                "terminal.hostKey.changedTitle"
            } else {
                "terminal.hostKey.unknownTitle"
            });
            let desc_text = messages.format(if *disputed {
                "terminal.hostKey.disputedDescription"
            } else if is_changed {
                "terminal.hostKey.changedDescription"
            } else {
                "terminal.hostKey.unknownDescription"
            }, &[("host", hostname)]);
            let on_close = on_action.clone();
            let on_once = on_action.clone();
            let on_save = on_action.clone();
            let on_esc = on_action;

            card = card
                .on_key_down(move |ev, window, cx| {
                    if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                        cx.stop_propagation();
                        if !host_probe {
                            on_esc(TerminalChromeAction::HostKeyDecision(HostKeyDecision::Reject), window, cx);
                        }
                    }
                })
                // Alert banner (`TerminalHostKeyVerification.tsx:34-71`)
                .child(
                    div()
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(tone.opacity(0.28))
                        .bg(tone.opacity(0.09))
                        .px(px(12.0))
                        .py(px(10.0))
                        .flex()
                        .items_start()
                        .gap(px(10.0))
                        .child(
                            div()
                                .mt(px(2.0))
                                .h(px(28.0))
                                .w(px(28.0))
                                .flex_shrink_0()
                                .rounded(px(8.0))
                                .bg(tone.opacity(0.16))
                                .text_color(tone)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(if is_changed {
                                        IconName::TriangleAlert
                                    } else {
                                        IconName::FingerprintPattern
                                    })
                                    .size(px(15.0)),
                                ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tone)
                                        .child(title_text),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_fg)
                                        .child(SharedString::from(desc_text)),
                                ),
                        ),
                )
                // Fingerprint card (`TerminalHostKeyVerification.tsx:73-97`)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(colors.muted_fg)
                                .child(SharedString::from(messages.format("terminal.hostKey.fingerprintLabel", &[("keyType", key_type)]))),
                        )
                        .child(
                            div()
                                .rounded(px(8.4))
                                .border_1()
                                .border_color(colors.border.opacity(0.65))
                                .bg(colors.surface_bg.opacity(0.65))
                                .p(px(12.0))
                                .text_xs()
                                .text_color(colors.surface_fg)
                                .child(SharedString::from(fingerprint_sha256.clone())),
                        ),
                );
            if let Some(prev) = previous_fingerprint {
                card = card.child(
                    div()
                        .rounded(px(8.4))
                        .border_1()
                        .border_color(destructive.opacity(0.28))
                        .bg(destructive.opacity(0.09))
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(destructive)
                                .child(messages.text("terminal.hostKey.savedFingerprintLabel")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.surface_fg.opacity(0.90))
                                .child(SharedString::from(prev.clone())),
                        ),
                );
            }
            card = card.child(div().text_size(px(12.0)).line_height(px(20.0)).text_color(colors.muted_fg)
                .child(messages.text(if is_changed { "terminal.hostKey.changedHint" } else { "terminal.hostKey.unknownHint" })));
            if show_logs {
                card = card.child(render_connection_log_list(logs, error, colors));
            }
            card = card.child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(4.0))
                    .child(render_ghost_small_btn(messages.text("common.close"), colors, move |w, cx| {
                        on_close(
                            TerminalChromeAction::HostKeyDecision(HostKeyDecision::Reject),
                            w,
                            cx,
                        )
                    }))
                    .child(render_outline_small_btn(messages.text("common.continue"), colors, move |w, cx| {
                        on_once(
                            TerminalChromeAction::HostKeyDecision(HostKeyDecision::AcceptOnce),
                            w,
                            cx,
                        )
                    }))
                    .child(modal_btn(
                        messages.text(if is_changed { "terminal.hostKey.updateAndContinue" } else { "terminal.hostKey.addAndContinue" }),
                        true,
                        colors,
                        move |w, cx| {
                            on_save(
                                TerminalChromeAction::HostKeyDecision(
                                    HostKeyDecision::AcceptAndSave,
                                ),
                                w,
                                cx,
                            )
                        },
                    )),
            );
        }
        Some(TerminalPrompt::Password { allow_remember, .. }) => {
            card = append_password_auth_body(
                card,
                *allow_remember,
                remember,
                accent,
                destructive,
                auth_ui,
                colors,
                messages,
                prompt_inputs,
                prompt_revealed,
                &on_action,
            );
        }
        _ => {
            // `TerminalConnectionProgress` (`TerminalConnectionProgress.tsx:80-135` +
            // `TerminalConnectionDialog.test.ts:94-132, 293-323`)
            if restore_disconnected && status == SessionStatus::Disconnected {
                card = card.child(
                    div().debug_selector(|| "terminal-restored-session-notice".into())
                        .flex().flex_col().gap(px(4.)).rounded(px(6.)).border_1()
                        .border_color(colors.border.opacity(0.35)).bg(colors.surface_bg.opacity(0.35))
                        .p(px(12.)).text_size(px(12.)).line_height(px(20.))
                        .child(div().font_weight(FontWeight::SEMIBOLD)
                            .child(messages.text("terminal.restore.placeholder.title")))
                        .child(div().text_color(colors.surface_fg.opacity(0.68))
                            .child(messages.text("terminal.restore.placeholder.desc"))),
                );
            }
            if status == SessionStatus::Connected {
                if let Some(summary) = probe_summary { card = card.child(summary); }
            }
            let on_close_sess = on_action.clone();
            let on_retry = on_action.clone();
            let on_enter = on_action;

            let status_row = if is_connecting {
                let countdown = time_left_secs.filter(|_| !is_awaiting_user_input && !is_host_key);
                let status_text = if is_awaiting_user_input {
                    messages.text("terminal.progress.waitingForUserInput").to_owned()
                } else if let Some(seconds) = countdown {
                    messages.format("terminal.progress.timeoutIn", &[("seconds", &seconds.to_string())])
                } else if let Some(detail) = connection_detail.filter(|d| !d.trim().is_empty()) {
                    format!(
                        "{} ({detail})",
                        connection_stage
                            .map(|s| s.status_label())
                            .unwrap_or("Establishing connection...")
                    )
                } else if let Some(stage) = connection_stage {
                    stage.status_label().to_string()
                } else if status == SessionStatus::Reconnecting {
                    messages.text("terminal.progress.reconnecting").to_owned()
                } else {
                    "Establishing secure connection...".to_string()
                };

                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.0))
                    .text_size(px(11.0))
                    .text_color(colors.muted_fg)
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_start()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .debug_selector(|| "terminal-connection-status-spinner".into())
                                    .mt(px(2.0))
                                    .size(px(12.0))
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(IconName::LoaderCircle)
                                            .size(px(12.0))
                                            .text_color(colors.muted_fg)
                                            .with_animation(
                                                "conn-progress-spinner",
                                                Animation::new(Duration::from_secs(1)).repeat(),
                                                |icon, delta| icon.transform(Transformation::rotate(
                                                    gpui_kit::percentage(delta),
                                                )),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .line_height(px(20.))
                                    .when_some(countdown, |el, seconds| el.debug_selector(move ||
                                        format!("terminal-connection-countdown-{seconds}")))
                                    .child(SharedString::from(status_text)),
                            ),
                    )
            } else if status == SessionStatus::Connected {
                let emerald = gpui_kit::Hsla::from(rgb(0x00bc7d));
                let negotiated = host_probe && protocol == "rdp";
                div().debug_selector(move || if negotiated { "host-probe-rdp-negotiated" } else { "terminal-connection-status-connected" }.into())
                    .flex().items_start().gap(px(8.)).text_size(px(11.)).text_color(emerald)
                    .child(div().mt(px(6.4)).size(px(6.)).flex_shrink_0().rounded_full().bg(emerald))
                    .child(div().min_w_0().line_height(px(20.)).child(messages.text(if negotiated {
                        "terminal.progress.rdpNegotiated"
                    } else {
                        "terminal.progress.connected"
                    })))
            } else {
                let msg = error.unwrap_or_else(|| messages.text("terminal.progress.disconnected")).to_owned();
                div().debug_selector(|| "terminal-connection-status-disconnected".into())
                    .flex().items_start().gap(px(8.)).text_size(px(11.)).line_height(px(20.))
                    .text_color(destructive)
                    .child(div().mt(px(6.4)).size(px(6.)).flex_shrink_0().rounded_full().bg(destructive))
                    .child(div().min_w_0().flex_1().child(SharedString::from(msg)))
            };

            card = card.child(status_row);
            if show_logs {
                card = card.child(render_connection_log_list(logs, error, colors));
            }
            if let Some(frame) = reconnect_frame {
                card = frame.child(
                    div().id("connection-scroll").min_h_0().overflow_y_scroll().child(card),
                );
            }
            card = card
                .on_key_down(move |ev, window, cx| {
                    if !is_connecting
                        && !host_probe
                        && ev.keystroke.modifiers == gpui_kit::Modifiers::default()
                        && can_retry
                        && ev.keystroke.key.eq_ignore_ascii_case("enter")
                    {
                        cx.stop_propagation();
                        on_enter(TerminalChromeAction::Reconnect, window, cx);
                    }
                });

            if !is_connecting && (host_probe || status != SessionStatus::Connected) {
                let mut actions_right = div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(render_ghost_small_btn(
                        messages.text(if host_probe {"common.close"} else {"terminal.toolbar.closeSession"}),
                        colors,
                        move |w, cx| on_close_sess(TerminalChromeAction::ClosePane, w, cx),
                    ));
                if can_retry {
                    let label = messages.text(if host_probe {
                        "hostConnectionTest.retry"
                    } else if restore_disconnected {
                        "terminal.restore.placeholder.reconnect"
                    } else {
                        "terminal.progress.startOver"
                    });
                    actions_right = actions_right.child(
                        div()
                            .id("connection-action-reconnect")
                            .debug_selector(||"connection-action-Reconnect".into())
                            .role(gpui_kit::Role::Button)
                            .aria_label(label)
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded(px(6.4))
                            .bg(accent)
                            .text_color(hex_rgb(0xffffff))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_retry(TerminalChromeAction::Reconnect, w, cx);
                                },
                            )
                            .child(Icon::new(IconName::Play).size(px(11.0)))
                            .child(label),
                    );
                }

                let mut footer = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .pt(px(2.0));
                if can_retry && !host_probe {
                    footer = footer.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(colors.muted_fg)
                            .child(messages.text("terminal.progress.enterReconnectHint")),
                    );
                } else {
                    footer = footer.child(div());
                }
                card = card.child(footer.flex_shrink_0().child(actions_right));
            }
        }
    }

    // Smooth fade + subtle slide-up entrance animation (`animate-in fade-in-0 duration-200`)
    let animated_card = card.with_animation(
        "conn-dialog-enter",
        Animation::new(Duration::from_millis(200)).with_easing(ease_in_out),
        |el, delta| el.opacity(0.25 + 0.75 * delta).mt(px((1.0 - delta) * 6.0)),
    );

    let mut backdrop = colors.surface_bg;
    backdrop.a = if needs_auth { 1.0 } else { 0.35 };

    deferred(
        div()
            .absolute()
            .inset_0()
            // Deferred draws do not inherit the pane's paint or hit-test mask.
            .overflow_hidden()
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                if can_dismiss && can_retry {
                    focus_pane(TerminalChromeAction::FocusDisconnectedPane, window, cx);
                }
            })
            .child(animated_card),
    )
    // A pane can paint after the sidebar. Keep its connection card below window modals.
    .with_priority(if host_probe {
        netcatty_ui::overlay::Z_DIALOG
    } else if restore_disconnected && can_dismiss {
        // A restored pane is idle. Window popovers must remain usable above it.
        netcatty_ui::overlay::Z_POPOVER - 1
    } else {
        netcatty_ui::overlay::Z_DIALOG - 1
    })
    .into_any_element()
}
