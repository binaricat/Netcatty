use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_remote_desktop_toolbar<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    _host_id: &str,
    protocol: HostProtocol,
    host_title: &str,
    hostname: &str,
    port: u16,
    status: SessionStatus,
    resolution_label: &str,
    pane_width: f32,
    is_recording: bool,
    stopping_recording: bool,
    recording_elapsed: &str,
    session_ui: &RemoteDesktopSessionUi,
    telemetry: &RemoteDesktopTelemetry,
    folder_count: usize,
    ai_state: &RemoteDesktopAiControlState,
    _audit_count: usize,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let is_rdp = protocol == HostProtocol::Rdp;
    let muted = tokens.muted_foreground;
    let fg = tokens.foreground;
    let divider_color = tokens.border.alpha(0.55);

    // Official responsive density breakpoints: `wide` (>=820), `compact` (540..819), `narrow` (<540)
    let density = resolve_bar_density(pane_width);
    let compact_labels = !session_ui.is_fullscreen && density != ToolbarBarDensity::Wide;
    let narrow_mode = !session_ui.is_fullscreen && density == ToolbarBarDensity::Narrow;

    let status_dot_color: Hsla = match status {
        SessionStatus::Connected => rgb(EMERALD_500).into(),
        SessionStatus::Connecting => rgb(AMBER_400).into(),
        SessionStatus::Disconnected => muted.alpha(0.45),
    };
    let proto_icon_color: Hsla = if is_rdp {
        rgb(BLUE_500).into()
    } else {
        rgb(TEAL_500).into()
    };

    let grab_disabled = status != SessionStatus::Connected || session_ui.view_only;
    let grab_label = if session_ui.grab.desired() {
        rd_messages.text("remoteDesktop.toolbar.keysRemote")
    } else {
        rd_messages.text("remoteDesktop.toolbar.keysLocal")
    };
    let scaling_label = rd_messages.text(match session_ui.scaling_mode {
        ScalingMode::Fit => "remoteDesktop.display.fit",
        ScalingMode::ActualSize => "remoteDesktop.display.actual",
        ScalingMode::Stretch => "remoteDesktop.display.stretch",
        ScalingMode::DynamicResize => "remoteDesktop.display.dynamic",
    });
    let trigger = |kind| {
        let triggers = session_ui.triggers.clone();
        div().flex().flex_shrink_0()
            .when(session_ui.open_popover == Some(kind) && matches!(kind,
                RemoteDesktopToolbarPopover::SharedFolders | RemoteDesktopToolbarPopover::SpecialKeys | RemoteDesktopToolbarPopover::Overflow | RemoteDesktopToolbarPopover::Display
            ), |el| el.key_context("DesktopMenuTrigger"))
            .on_children_prepainted(move |bounds, w, _| {
            if let Some(b) = bounds.first().copied() {
                if triggers.borrow_mut().insert(kind, b) != Some(b) {
                    w.on_next_frame(|w, _| w.refresh());
                }
            }
        })
    };
    let utility_trigger = |kind, id: &'static str, title: &'static str| {
        trigger(kind).id(id).tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(title).build(w, cx))
    };
    let tier = classify_network_quality_tier(telemetry.rtt_ms);
    let rtt_display = telemetry
        .rtt_ms
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| format!("{}ms", v.round() as u64))
        .unwrap_or_else(|| "--".to_string());

    let weak_grab = cx.weak_entity();
    let weak_keys = cx.weak_entity();
    let weak_display = cx.weak_entity();
    let weak_clip = cx.weak_entity();
    let weak_sf = cx.weak_entity();
    let weak_audio = cx.weak_entity();
    let weak_options = cx.weak_entity();
    let weak_telem = cx.weak_entity();
    let weak_shot = cx.weak_entity();
    let capture_ai = on_action.clone();
    let weak_ai_menu = cx.weak_entity();
    let weak_fs = cx.weak_entity();
    let weak_pin = cx.weak_entity();
    let weak_overflow = cx.weak_entity();
    let weak_reconn = cx.weak_entity();
    let weak_disc = cx.weak_entity();

    let sid_grab = session_id.to_string();
    let sid_keys = session_id.to_string();
    let sid_display = session_id.to_string();
    let sid_clip = session_id.to_string();
    let sid_sf = session_id.to_string();
    let sid_audio = session_id.to_string();
    let sid_options = session_id.to_string();
    let sid_telem = session_id.to_string();
    let sid_shot = session_id.to_string();
    let sid_ai = session_id.to_string();
    let sid_ai_menu = session_id.to_string();
    let sid_fs = session_id.to_string();
    let sid_pin = session_id.to_string();
    let sid_overflow = session_id.to_string();

    let pop_out = on_action.clone();
    let pop_out_id = session_id.to_owned();
    let on_rec = on_action.clone();
    let on_reconn = on_action.clone();
    let on_disc = on_action.clone();
    let close_id = session_id.to_owned();
    let on_grab_release = on_action;

    let bar = div()
        .id("remote-desktop-toolbar")
        .when(!session_ui.is_fullscreen, |el| el.w_full())
        .h(px(TERMINAL_TOPBAR_HEIGHT))
        .flex_shrink_0()
        .px(px(if session_ui.is_fullscreen { 12.0 } else { 8.0 }))
        .when(session_ui.is_fullscreen, |this| {
            this.rounded(px(RADIUS_FULL))
                .border_1()
                .border_color(tokens.border.alpha(0.70))
                .bg(tokens.background.alpha(0.95))
        })
        .when(!session_ui.is_fullscreen, |this| {
            this.border_b_1()
                .border_color(tokens.border.alpha(0.60))
                .bg(tokens.background)
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        // Left: Minimalist Host Identity Pill (`RemoteDesktopToolbar.tsx:785-837`, `rdplug-027`)
        .child({
            let mut identity_tooltip = format!(
                "{host_title} · {hostname}:{port} ({})",
                protocol.badge_label()
            );
            if let Some(security) = session_ui.rdp_security {
                identity_tooltip.push_str(" · ");
                identity_tooltip.push_str(security);
            }
            let badge_emerald = ui_tokens.emerald();
            let badge_amber = ui_tokens.amber();
            div()
                .id("rd-host-identity-pill")
                .h(px(28.0))
                .max_w(px(190.0))
                .px(px(6.0))
                .rounded(px(RADIUS_MD))
                .hover(move |s| s.bg(tokens.muted.alpha(0.60)))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .min_w_0()
                .flex_shrink(1.0)
                .overflow_hidden()
                .tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(identity_tooltip.clone()).build(window, cx))
                .child(
                    div()
                        .w(px(REMOTE_DESKTOP_TOOLBAR_STATUS_DOT_SIZE))
                        .h(px(REMOTE_DESKTOP_TOOLBAR_STATUS_DOT_SIZE))
                        .flex_shrink_0()
                        .rounded(px(REMOTE_DESKTOP_TOOLBAR_STATUS_DOT_SIZE / 2.0))
                        .bg(status_dot_color),
                )
                .child(render_protocol_icon(protocol, 13.0, proto_icon_color))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .child(host_title.to_string()),
                )
                .when(!narrow_mode && session_ui.tunneled, |this| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(3.0))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(badge_emerald)
                            .child(Icon::new(IconName::Network).size(px(11.0)))
                            .child("SSH"),
                    )
                })
                .when(!narrow_mode && session_ui.encrypted, |this| {
                    this.child(
                        Icon::new(IconName::Lock)
                            .size(px(11.0))
                            .text_color(badge_emerald.alpha(0.90)),
                    )
                })
                .when_some(
                    session_ui.rdp_security.filter(|_| !session_ui.encrypted),
                    |this, badge| {
                        let badge = badge.strip_prefix("Standard RDP · ").unwrap_or(badge);
                        this.child(
                            div()
                                .debug_selector(|| "rd-standard-security".into())
                                .flex_shrink_0()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(badge_amber.alpha(0.14))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(badge_amber)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(3.0))
                                .child(Icon::new(IconName::ShieldAlert).size(px(10.0)))
                                .when(!narrow_mode, |el| el.child(badge)),
                        )
                    },
                )
                .when(session_ui.view_only, |this| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(badge_amber.alpha(0.14))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(badge_amber)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(3.0))
                            .child(Icon::new(IconName::Eye).size(px(10.0)))
                            .when(!narrow_mode, |el| el.child(rd_messages.text("remoteDesktop.toolbar.viewOnlyBadge"))),
                    )
                })
                .when(!session_ui.is_fullscreen && !compact_labels && !resolution_label.is_empty(), |this| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.0))
                            .text_color(muted.alpha(0.75))
                            .whitespace_nowrap()
                            .mr(px(5.)).child(resolution_label.to_string()),
                    )
                })
        })
        .child(render_toolbar_divider(divider_color))
        // Input & Display Group
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(if compact_labels {2.} else {6.}))
                .flex_shrink_0()
                // Keyboard Grab toggle (hidden in narrow mode unless active; disabled when !connected || view_only)
                .when(!narrow_mode || session_ui.grab.desired(), |this| {
                    let canvas = session_ui.canvas_focus.clone();
                    let mut btn = NcButton::new("rd-keys-grab", ui_tokens)
                        .accessibility_label(grab_label)
                        .variant(NcButtonVariant::Ghost)
                        .size(if compact_labels {
                            NcButtonSize::IconXs
                        } else {
                            NcButtonSize::Xs
                        })
                        .icon(IconName::Keyboard).gap_px(px(8.))
                        .when(!session_ui.grab.desired(), |btn| btn.text_colors(muted, fg))
                        .active(session_ui.grab.desired())
                        .disabled(grab_disabled)
                        .on_click(move |_, w, cx| {
                            // Keep subsequent keystrokes on the desktop after either toggle.
                            if let Some(canvas) = &canvas {
                                w.focus(canvas, cx);
                            }
                            let mut releasing = false;
                            mutate_session_ui(&sid_grab, cx, |s| {
                                if s.grab.desired() {
                                    s.grab = KeyboardGrab::Local;
                                    releasing = true;
                                } else if !grab_disabled {
                                    s.grab = KeyboardGrab::Remote;
                                }
                            });
                            let _ = weak_grab.update(cx, |v, cx| {
                                if releasing {
                                    release_all_inputs(&sid_grab, v, w, cx, &on_grab_release);
                                }
                                cx.notify();
                            });
                        });
                    if !compact_labels {
                        btn = btn.label(grab_label);
                    }
                    this.child(btn)
                })
                // Send Keys popover trigger (Ctrl+Alt+Del lives inside this menu, matching official)
                .child({
                    let open =
                        session_ui.open_popover == Some(RemoteDesktopToolbarPopover::SpecialKeys);
                    let key_trigger = session_ui.overflow.handle("rd-send-keys", cx);
                    let first = session_ui.overflow.handle("ctrl-alt-del", cx);
                    let title = rd_messages.text("remoteDesktop.toolbar.sendKeys").to_string();
                    let mut btn = NcButton::new("rd-send-keys", ui_tokens)
                        .when(!grab_disabled, |b| b.track_focus(&key_trigger))
                        .accessibility_label(rd_messages.text("remoteDesktop.toolbar.sendKeys"))
                        .disabled(grab_disabled)
                        .variant(NcButtonVariant::Ghost)
                        .size(if compact_labels {
                            NcButtonSize::IconXs
                        } else {
                            NcButtonSize::Xs
                        })
                        .icon(IconName::Command).gap_px(px(8.))
                        .text_colors(muted, fg)
                        .on_click(move |event, w, cx| {
                            // Mouse users keep toolbar focus. Keyboard users can traverse the menu.
                            w.focus(if !open && matches!(event, gpui_kit::ClickEvent::Keyboard(_)) { &first } else { &key_trigger }, cx);
                            mutate_session_ui(&sid_keys, cx, |s| {
                                s.toggle_popover(RemoteDesktopToolbarPopover::SpecialKeys);
                            });
                            let _ = weak_keys.update(cx, |_, cx| cx.notify());
                        });
                    if !compact_labels {
                        btn = btn.label(rd_messages.text("remoteDesktop.toolbar.sendKeys"));
                    }
                    trigger(RemoteDesktopToolbarPopover::SpecialKeys)
                        .id("rd-send-keys-tip")
                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(title.clone()).build(w, cx))
                        .child(btn)
                })
                // Display stays available even at the narrow breakpoint.
                .child({
                    let open =
                        session_ui.open_popover == Some(RemoteDesktopToolbarPopover::Display);
                    let display = session_ui.overflow.handle("rd-display-mode", cx);
                    let first_mode = if is_rdp || session_ui.supports_dynamic_resize {
                        ScalingMode::DynamicResize
                    } else {
                        ScalingMode::Fit
                    };
                    let first = session_ui.overflow.handle(scaling_mode_label(first_mode), cx);
                    let title = format!("{}: {scaling_label}", rd_messages.text("remoteDesktop.toolbar.display"));
                    let mut btn = NcButton::new("rd-display-mode", ui_tokens)
                        .track_focus(&display)
                        .accessibility_label(rd_messages.text("remoteDesktop.toolbar.display"))
                        .variant(NcButtonVariant::Ghost)
                        .size(if compact_labels {
                            NcButtonSize::IconXs
                        } else {
                            NcButtonSize::Xs
                        })
                        .icon(IconName::Scaling).gap_px(px(8.))
                        .text_colors(muted, fg)
                        .on_click(move |event, w, cx| {
                            let keyboard = matches!(event, gpui_kit::ClickEvent::Keyboard(_));
                            w.focus(if !open && keyboard { &first } else { &display }, cx);
                            mutate_session_ui(&sid_display, cx, |s| {
                                s.toggle_popover(RemoteDesktopToolbarPopover::Display);
                            });
                            let _ = weak_display.update(cx, |_, cx| cx.notify());
                        });
                    if !compact_labels {
                        btn = btn.label(scaling_label);
                    }
                    trigger(RemoteDesktopToolbarPopover::Display)
                        .id("rd-display-tip")
                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(title.clone()).build(w, cx))
                        .child(btn)
                })
                // RDP-ONLY Active Monitor Switcher segmented pill (`All` / `1` / `2`...)
                .when(is_rdp && session_ui.monitor_count > 1 && !narrow_mode, |this| {
                    let count = session_ui.monitor_count;
                    let active_mon = session_ui.active_monitor_index;
                    let sid_all = session_id.to_string();
                    let weak_all = cx.weak_entity();
                    this.child(
                        div()
                            .id("rdp-monitor-switcher")
                            .h(px(26.0))
                            .p(px(2.0))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(tokens.border.alpha(0.60))
                            .bg(tokens.muted.alpha(0.40))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id("rdp-mon-all")
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(active_mon == ActiveMonitorSelection::All, |el| {
                                        el.bg(tokens.background).text_color(fg)
                                    })
                                    .when(active_mon != ActiveMonitorSelection::All, |el| {
                                        el.text_color(muted)
                                    })
                                    .on_click(move |_, _, cx| {
                                        mutate_session_ui(&sid_all, cx, |s| {
                                            s.active_monitor_index = ActiveMonitorSelection::All;
                                        });
                                        let _ = weak_all.update(cx, |_, cx| cx.notify());
                                    })
                                    .child(rd_messages.text("remoteDesktop.display.monitorAll")),
                            )
                            .children((0..count).map(|idx| {
                                let is_sel = active_mon == ActiveMonitorSelection::Index(idx);
                                let sid_i = session_id.to_string();
                                let weak_i = cx.weak_entity();
                                div()
                                    .id(SharedString::from(format!("rdp-mon-{idx}")))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(is_sel, |el| el.bg(tokens.background).text_color(fg))
                                    .when(!is_sel, |el| el.text_color(muted))
                                    .on_click(move |_, _, cx| {
                                        mutate_session_ui(&sid_i, cx, |s| {
                                            s.active_monitor_index =
                                                ActiveMonitorSelection::Index(idx);
                                        });
                                        let _ = weak_i.update(cx, |_, cx| cx.notify());
                                    })
                                    .child(format!("{}", idx + 1))
                            })),
                    )
                })
        )
        // Flexible spacer
        .child(div().flex_1().min_w(px(4.0)))
        // Status Pills: Clipboard Transfer Pill + Live Recording MM:SS Pill
        .when_some(session_ui.clipboard_transfer.clone(), |this, xfer| {
            let sid_dismiss = session_id.to_string();
            let weak_dismiss = cx.weak_entity();
            let pill_text = match xfer.phase {
                ClipboardTransferPhase::Staged => {
                    xfer.message.clone()
                }
                ClipboardTransferPhase::Transferring => {
                    format!("{} ({}%)", xfer.file_name, xfer.percent)
                }
                ClipboardTransferPhase::Completed => xfer.message.clone(),
                ClipboardTransferPhase::Error => xfer.message.clone(),
            };
            let pill_col: Hsla = match xfer.phase {
                ClipboardTransferPhase::Error => rgb(ROSE_500).into(),
                ClipboardTransferPhase::Completed => rgb(EMERALD_400).into(),
                _ => rgb(SKY_400).into(),
            };
            this.child(
                div()
                    .id("rdp-clipboard-transfer-pill")
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(RADIUS_FULL))
                    .border_1()
                    .border_color(pill_col.alpha(0.35))
                    .bg(pill_col.alpha(0.12))
                    .text_size(px(11.0))
                    .text_color(pill_col)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .child(pill_text)
                    .child(
                        div()
                            .id("rdp-clipboard-transfer-dismiss")
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                mutate_session_ui(&sid_dismiss, cx, |s| {
                                    s.clipboard_transfer = None;
                                });
                                let _ = weak_dismiss.update(cx, |_, cx| cx.notify());
                            })
                            .child(Icon::new(IconName::X).size(px(11.0))),
                    ),
            )
        })
        // Right utility controls: Telemetry pill, Recording pill, Screenshot, Ask AI split, Overflow, Fullscreen/Pin, Reconnect, Disconnect
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .flex_shrink_0()
                // Network Telemetry Pill (4-bar signal icon + RTT ms)
                .when(status == SessionStatus::Connected && (telemetry.rtt_ms.is_some() || telemetry.total_rx_bytes > 0 || telemetry.total_tx_bytes > 0), |bar| {
                    let open =
                        session_ui.open_popover == Some(RemoteDesktopToolbarPopover::Telemetry);
                    bar.child(trigger(RemoteDesktopToolbarPopover::Telemetry).child(div()
                        .id("remote-desktop-network-pill")
                        .h(px(28.0))
                        .px(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .when(open, |el| el.bg(tokens.muted.alpha(0.75)))
                        .hover(move |s| s.bg(tokens.muted.alpha(0.55)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .on_click(move |_, _, cx| {
                            mutate_session_ui(&sid_telem, cx, |s| {
                                s.toggle_popover(RemoteDesktopToolbarPopover::Telemetry);
                            });
                            let _ = weak_telem.update(cx, |_, cx| cx.notify());
                        })
                        .child(network_bars(tier, muted))
                        .when(!narrow_mode, |el| {
                            el.child(
                                div()
                                    .font_family(if cfg!(target_os="macos") {"Menlo"} else {MONO_FONT_FAMILY})
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(rtt_display),
                            )
                        })))
                })
                // RDP-ONLY Shared Folders (RDPDR) popover trigger with badge count
                .when(is_rdp && (!narrow_mode || folder_count > 0), |this| {
                    let open =
                        session_ui.open_popover == Some(RemoteDesktopToolbarPopover::SharedFolders);
                    let count = folder_count;
                    let folder_trigger = session_ui.overflow.handle("rdp-shared-folders-btn", cx);
                    let first = session_ui.overflow.handle("rd-folder-first", cx);
                    let title = rd_messages.text("remoteDesktop.sharedFolders.title");
                    let mut drive_tokens = *ui_tokens;
                    drive_tokens.accent = tokens.primary.alpha(0.12);
                    drive_tokens.accent_foreground = tokens.primary;
                    let mut btn = NcButton::new("rdp-shared-folders-btn", &drive_tokens)
                        .track_focus(&folder_trigger)
                        .accessibility_label(if count > 0 { format!("{title} ({count})") } else { title.to_string() })
                        .variant(NcButtonVariant::Ghost)
                        .size(if count > 0 {
                            NcButtonSize::Xs
                        } else {
                            NcButtonSize::IconXs
                        })
                        .icon(IconName::HardDrive)
                        .active(open || count > 0)
                        .on_click(move |event, w, cx| {
                            let keyboard = matches!(event, gpui_kit::ClickEvent::Keyboard(_));
                            w.focus(if !open && keyboard { &first } else { &folder_trigger }, cx);
                            mutate_session_ui(&sid_sf, cx, |s| {
                                s.toggle_popover(RemoteDesktopToolbarPopover::SharedFolders);
                            });
                            let _ = weak_sf.update(cx, |_, cx| cx.notify());
                        });
                    if count > 0 {
                        btn = btn.gap_px(px(3.)).icon_size(px(13.)).text_colors(tokens.primary, tokens.primary)
                            .content(div().flex_shrink_0().font_family(MONO_FONT_FAMILY)
                                .text_size(px(11.)).font_weight(FontWeight::SEMIBOLD)
                                .debug_selector(|| "rd-sf-count".into()).child(count.to_string()));
                    }
                    this.child(trigger(RemoteDesktopToolbarPopover::SharedFolders)
                        .id("rd-folder-tip")
                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(title).build(w, cx))
                        .child(btn))
                })
                // RDP-ONLY Audio popover trigger
                .when(is_rdp && session_ui.audio_enabled && !narrow_mode, |this| {
                    let silent = session_ui.audio_muted || session_ui.audio_volume <= 0.;
                    let title = rd_messages.text("remoteDesktop.toolbar.audio");
                    this.child(
                        utility_trigger(RemoteDesktopToolbarPopover::Audio, "rd-audio-tip", title).child(NcButton::new("rdp-audio-btn", ui_tokens)
                            .accessibility_label(title)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(if silent {
                                IconName::VolumeX
                            } else {
                                IconName::Volume2
                            })
                            .text_colors(if silent { muted.alpha(0.55) } else { muted }, fg)
                            .on_click(move |_, _, cx| {
                                mutate_session_ui(&sid_audio, cx, |s| {
                                    s.toggle_popover(RemoteDesktopToolbarPopover::Audio);
                                });
                                let _ = weak_audio.update(cx, |_, cx| cx.notify());
                            })),
                    )
                })
                // Clipboard popover trigger
                .when(!narrow_mode || !session_ui.remote_clipboard_files.is_empty(), |this| {
                    let title = rd_messages.text("remoteDesktop.toolbar.clipboard");
                    this.child(
                        utility_trigger(RemoteDesktopToolbarPopover::Clipboard, "rd-clipboard-tip", title).child(NcButton::new("rd-clipboard-popover", ui_tokens)
                            .variant(NcButtonVariant::Ghost)
                            .size(if session_ui.remote_clipboard_files.is_empty() {NcButtonSize::IconXs} else {NcButtonSize::Xs})
                            .icon(if session_ui.remote_clipboard_files.is_empty() {IconName::Clipboard} else {IconName::Download})
                            .when(!session_ui.remote_clipboard_files.is_empty(), |b| b.label(session_ui.remote_clipboard_files.len().to_string()))
                            .accessibility_label(title)
                            .text_colors(if session_ui.clipboard_sync { muted } else { muted.alpha(0.45) }, fg)
                            .active(!session_ui.remote_clipboard_files.is_empty())
                            .on_click(move |_, _, cx| {
                                mutate_session_ui(&sid_clip, cx, |s| {
                                    s.toggle_popover(RemoteDesktopToolbarPopover::Clipboard);
                                });
                                let _ = weak_clip.update(cx, |_, cx| cx.notify());
                            })),
                    )
                })
                .when(!narrow_mode, |bar| {
                    let title = rd_messages.text("remoteDesktop.toolbar.options");
                    bar.child(utility_trigger(RemoteDesktopToolbarPopover::Options, "rd-options-tip", title).child(
                        NcButton::new("rd-options-btn", ui_tokens)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::SlidersHorizontal)
                            .accessibility_label(title)
                            .text_colors(muted, fg)
                            .on_click(move |_, _, cx| {
                                mutate_session_ui(&sid_options, cx, |s| {
                                    s.toggle_popover(RemoteDesktopToolbarPopover::Options);
                                });
                                let _ = weak_options.update(cx, |_, cx| cx.notify());
                            })))
                })
                // The screenshot menu is momentary, unlike the recording toggle.
                .when(!narrow_mode, |this| {
                    let title = rd_messages.text("remoteDesktop.toolbar.screenshot");
                    this.child(
                        utility_trigger(RemoteDesktopToolbarPopover::Screenshot, "rd-screenshot-tip", title)
                            .child(NcButton::new("rd-screenshot-btn", ui_tokens)
                            .accessibility_label(title)
                            .disabled(status != SessionStatus::Connected)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::Camera)
                            .icon_size(px(13.))
                            .text_colors(muted, fg)
                            .on_click(move |_, _, cx| {
                                mutate_session_ui(&sid_shot, cx, |s| {
                                    s.toggle_popover(RemoteDesktopToolbarPopover::Screenshot);
                                });
                                let _ = weak_shot.update(cx, |_, cx| cx.notify());
                            })),
                    )
                })
                // RemoteDesktopToolbar.tsx: split the manual capture target from its menu.
                .when(!session_ui.in_popup, |bar| bar.child({
                    let connected=status==SessionStatus::Connected;
                    let label=netcatty_ui::i18n::Messages::current(cx);
                    let sid_key=sid_ai.clone();
                    let key_action=capture_ai.clone();
                    let sid_menu_key=sid_ai_menu.clone();
                    let muted=tokens.muted;
                    let fg=tokens.foreground;
                    trigger(RemoteDesktopToolbarPopover::AskAi).child(div().flex().h(px(28.)).flex_shrink_0().items_center().rounded(px(6.))
                    .hover(move|s|s.bg(muted.alpha(0.60)))
                    .child(div().id("remote-desktop-ask-ai-btn").debug_selector(||"remote-desktop-ask-ai-btn".into())
                        .h_full().flex().items_center().gap(px(4.)).px(px(if compact_labels{6.}else{8.})).text_size(px(12.)).text_color(tokens.muted_foreground)
                        .child(netcatty_ui::agent_icon::plain("catty",13.,tokens.primary.alpha(0.85)))
                        .when(!compact_labels,|d|d.child("Catty"))
                        .when(ai_state.ai_read_blocked,|d|d.child(Icon::new(IconName::ShieldAlert).size(px(11.)).text_color(rgb(AMBER_500))))
                        .tooltip(move|w,cx|netcatty_ui::controls::text_tooltip(label.text("ai.vision.captureFullAndAsk")).build(w,cx))
                        .when(!connected,|d|d.opacity(0.5))
                        .when(connected,|d| d.cursor_pointer().focusable().tab_index(0).hover(move|s|s.text_color(fg))
                            .on_click(cx.listener(move |view, _, w, cx|capture_ai(view,RemoteDesktopAction::AttachScreenToAi{session_id:sid_ai.clone(),crop:None},w,cx)))
                            .on_key_down(cx.listener(move|view,event:&KeyDownEvent,w,cx|{
                                if matches!(event.keystroke.key.as_str(),"enter"|"space"){cx.stop_propagation();key_action(view,RemoteDesktopAction::AttachScreenToAi{session_id:sid_key.clone(),crop:None},w,cx);}
                            }))))
                    .child(div().id("remote-desktop-ask-ai-menu").debug_selector(||"remote-desktop-ask-ai-menu".into())
                        .h_full().w(px(16.)).flex().items_center().justify_center().text_color(tokens.muted_foreground)
                        .child(Icon::new(IconName::ChevronDown).size(px(11.)))
                        .when(!connected,|d|d.opacity(0.5))
                        .when(connected,|d|d.cursor_pointer().focusable().tab_index(0)
                            .on_click(move|_,_,cx|{mutate_session_ui(&sid_ai_menu,cx,|s|s.toggle_popover(RemoteDesktopToolbarPopover::AskAi));let _=weak_ai_menu.update(cx,|_,cx|cx.notify());})
                            .on_key_down(cx.listener(move|_,event:&KeyDownEvent,_,cx|{if matches!(event.keystroke.key.as_str(),"enter"|"space"){cx.stop_propagation();mutate_session_ui(&sid_menu_key,cx,|s|s.toggle_popover(RemoteDesktopToolbarPopover::AskAi));cx.notify();}})))))
                }))
                // Live Recording MM:SS pill when recording
                .when(!narrow_mode && !is_recording && !stopping_recording, |bar| {
                    let cb = on_rec.clone();
                    let supported = crate::runtime::rdp_vnc_runtime::recording::supported();
                    let enabled = status == SessionStatus::Connected && supported;
                    let title = netcatty_ui::i18n::Messages::current(cx).text(if supported {"remoteDesktop.toolbar.record"}else{"remoteDesktop.recording.unsupported"}).to_string();
                    bar.child(div().id("desktop-recording-start").debug_selector(|| "desktop-recording-start".into())
                        .size(px(28.)).rounded(px(6.)).flex().items_center().justify_center()
                        .text_color(muted).when(enabled,|b| b.cursor_pointer()
                                .hover(|h| h.bg(rgb(ROSE_500).alpha(0.12)).text_color(rgb(ROSE_500)))
                                .on_click(cx.listener(move |v,_,w,cx| cb(v,RemoteDesktopAction::ToggleRecording,w,cx))))
                        .when(!enabled,|b| b.opacity(0.5))
                        .tooltip(move |w,cx| netcatty_ui::controls::text_tooltip(title.clone()).build(w,cx))
                        .child(Icon::new(IconName::Circle).size(px(12.))))
                })
                .when(is_recording || stopping_recording, |bar| {
                    let cb = on_rec.clone();
                    let id = if stopping_recording { "desktop-recording-saving" } else { "desktop-recording-stop" };
                    let label=if stopping_recording { netcatty_ui::i18n::Messages::current(cx).text("remoteDesktop.toolbar.savingRecording").to_string() } else { recording_elapsed.to_string() };
                    bar.child(div().id(id).debug_selector(move || id.into())
                        .h(px(28.)).px(px(8.)).rounded(px(6.)).bg(rgb(ROSE_500).alpha(0.12))
                        .text_color(rgb(ROSE_500)).flex().items_center().gap(px(6.))
                        .when(stopping_recording,|e|e.opacity(0.7).child(netcatty_ui::controls::NcSpinner::new().size(11.).color(rgb(ROSE_500).into())))
                        .when(!stopping_recording,|e|e.cursor_pointer()
                            .on_click(cx.listener(move |v,_,w,cx| cb(v,RemoteDesktopAction::ToggleRecording,w,cx)))
                            .child(div().size(px(6.)).rounded_full().bg(rgb(ROSE_500)))
                            .child(div().size(px(9.)).bg(rgb(ROSE_500))))
                        .child(div().font_family("monospace").text_size(px(11.)).font_weight(FontWeight::MEDIUM).child(label)))
                })
                // Narrow-viewport Overflow menu (`MoreHorizontal` / `Ellipsis`)
                .when(narrow_mode, |this| {
                    let open =
                        session_ui.open_popover == Some(RemoteDesktopToolbarPopover::Overflow);
                    let more = session_ui.overflow.trigger(cx);
                    this.child(
                        trigger(RemoteDesktopToolbarPopover::Overflow).child(NcButton::new("rd-overflow-btn", ui_tokens)
                            .track_focus(&more)
                            .accessibility_label(rd_messages.text("remoteDesktop.toolbar.moreActions"))
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::Ellipsis)
                            .text_colors(if open {fg}else{muted},fg)
                            .on_click(move |_, w, cx| {
                                w.focus(&more, cx);
                                mutate_session_ui(&sid_overflow, cx, |s| {
                                    s.toggle_popover(RemoteDesktopToolbarPopover::Overflow);
                                });
                                let _ = weak_overflow.update(cx, |_, cx| cx.notify());
                            })),
                    )
                })
                .child(render_toolbar_divider(divider_color))
                // Fullscreen toggle
                .child(
                    NcButton::new("rd-fullscreen-btn", ui_tokens)
                        .accessibility_label(rd_messages.text(if session_ui.is_fullscreen {"remoteDesktop.toolbar.exitFullscreen"} else {"remoteDesktop.toolbar.fullscreen"}))
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(if session_ui.is_fullscreen {
                            IconName::Minimize
                        } else {
                            IconName::Maximize
                        })
                        .text_colors(muted,fg)
                        .on_click(move |_, _, cx| {
                            mutate_session_ui(&sid_fs, cx, |s| {
                                s.is_fullscreen = !s.is_fullscreen;
                                if !s.is_fullscreen {
                                    s.fullscreen_hover_reveal = false;
                                }
                            });
                            let _ = weak_fs.update(cx, |_, cx| cx.notify());
                        }),
                )
                // Pin toolbar toggle when in fullscreen floating pill
                .when(session_ui.is_fullscreen, |this| {
                    this.child(
                        NcButton::new("rd-fullscreen-pin", ui_tokens)
                            .accessibility_label(rd_messages.text(if session_ui.fullscreen_pinned {"remoteDesktop.toolbar.unpin"} else {"remoteDesktop.toolbar.pin"}))
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(if session_ui.fullscreen_pinned {
                                IconName::PinOff
                            } else {
                                IconName::Pin
                            })
                            .active(session_ui.fullscreen_pinned)
                            .on_click(move |_, _, cx| {
                                mutate_session_ui(&sid_pin, cx, |s| {
                                    s.fullscreen_pinned = !s.fullscreen_pinned;
                                    s.fullscreen_hover_reveal = !s.fullscreen_pinned;
                                });
                                let _ = weak_pin.update(cx, |_, cx| cx.notify());
                            }),
                    )
                })
                .when(!session_ui.in_popup && !session_ui.is_fullscreen && !narrow_mode, |bar| {
                    let label = rd_messages.text("remoteDesktop.toolbar.popOut");
                    bar.child(NcButton::new("rd-pop-out", ui_tokens)
                        .accessibility_label(label)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(IconName::ExternalLink)
                        .text_colors(muted, fg)
                        .on_click(cx.listener(move |v, _, w, cx| {
                            pop_out(v, RemoteDesktopAction::PopOut(pop_out_id.clone()), w, cx);
                        })))
                })
                .child(
                    NcButton::new("rd-reconnect", ui_tokens)
                        .accessibility_label(netcatty_ui::i18n::Messages::current(cx).text("remoteDesktop.toolbar.reconnect"))
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(IconName::RefreshCw)
                        .on_click(move |_, w, cx| {
                            let _ = weak_reconn.update(cx, |v, cx| {
                                on_reconn(v, RemoteDesktopAction::Reconnect, w, cx);
                            });
                        }),
                )
                .child(
                    NcButton::new("rd-disconnect", ui_tokens)
                        .accessibility_label(netcatty_ui::i18n::Messages::current(cx).text("remoteDesktop.toolbar.disconnect"))
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(IconName::Power)
                        .on_click(move |_, w, cx| {
                            let _ = weak_disc.update(cx, |v, cx| {
                                on_disc(v, RemoteDesktopAction::CloseSession(close_id.clone()), w, cx);
                            });
                        }),
                ),
        );

    if session_ui.is_fullscreen {
        fullscreen::floating(session_id.to_owned(),bar,session_ui)
    } else {
        bar.into_any_element()
    }
}

pub(super) fn network_color(tier: NetworkQualityTier, muted: Hsla) -> Hsla {
    match tier {
        NetworkQualityTier::Excellent => rgb(EMERALD_500).into(),
        NetworkQualityTier::Good => rgb(0x84cc16).into(),
        NetworkQualityTier::Fair => rgb(AMBER_500).into(),
        NetworkQualityTier::Poor => rgb(ROSE_500).into(),
        NetworkQualityTier::Unknown => muted.alpha(0.40),
    }
}

pub(super) fn network_bars(tier: NetworkQualityTier, muted: Hsla) -> Div {
    let color = network_color(tier, muted);
    div().h(px(12.)).flex().items_end().gap(px(1.5))
        .children([4.,6.,8.,10.].into_iter().enumerate().map(|(i,h)| {
            div().w(px(2.5)).h(px(h)).rounded(px(0.5))
                .bg(if (i as u8) < tier.bars() { color } else { muted.alpha(0.25) })
        }))
}
