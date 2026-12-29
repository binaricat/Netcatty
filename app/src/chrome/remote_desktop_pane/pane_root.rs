use super::*;

#[derive(Clone, Copy)]
pub enum DesktopPaneHost {
    Main { focus_auth: bool },
    Popup,
}

pub fn render_remote_desktop_pane<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    active_tab: &WorkTabItem,
    active_host: Option<&HostEntry>,
    pane_width: f32,
    live_snapshot: Option<&RemoteDesktopSnapshot>,
    host_window: DesktopPaneHost,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui_tokens = to_ui_tokens(tokens);
    let protocol = active_tab
        .kind
        .remote_desktop_protocol()
        .or_else(|| active_host.map(|h| h.protocol).filter(|p| p.is_remote_desktop()))
        .unwrap_or(HostProtocol::Rdp);
    let is_rdp = protocol == HostProtocol::Rdp;
    let session_id = active_tab.id.clone();

    let display_title = active_host
        .map(|h| h.label.as_str())
        .unwrap_or(active_tab.title.as_str());
    let destination=cx.try_global::<RemoteDesktopUiGlobal>().and_then(|g|g.sessions.get(&session_id)?.endpoint.clone());
    let hostname = destination.as_ref().map(|(s,_)|s.as_str()).or_else(||active_host.map(|h|h.hostname.as_str())).unwrap_or(display_title);
    let port = destination.as_ref().map(|(_,p)|*p).or_else(||active_host.map(|h|h.port).filter(|p|*p>0)).unwrap_or_else(||protocol.default_port());
    let host_id = active_host
        .map(|h| h.id.as_str())
        .unwrap_or(session_id.as_str());
    let default_user = active_host
        .map(|h| h.username.as_str())
        .unwrap_or("");
    let default_domain = active_host.and_then(|h| h.domain.as_deref());
    let distro = active_host
        .map(|h| h.distro.as_str())
        .or(active_tab.distro.as_deref())
        .or(Some(if is_rdp { "windows" } else { "linux" }));

    let mut session_ui = ensure_session_ui(&session_id, protocol, default_user, default_domain, cx);
    if session_ui.owner != Some(input_owner) {
        mutate_session_ui(&session_id, cx, |s| s.owner = Some(input_owner));
    }
    // Changing toolbar density unmounts the overflow trigger. Its detached
    // panel must not survive the resize or reopen with the next narrow pane.
    if session_ui.open_popover == Some(RemoteDesktopToolbarPopover::Overflow)
        && (session_ui.is_fullscreen || resolve_bar_density(pane_width) != ToolbarBarDensity::Narrow)
    {
        session_ui.open_popover = None;
        mutate_session_ui(&session_id, cx, |s| s.open_popover = None);
    }
    // The popup owns neither a chat composer nor a further pop-out target.
    let focus_auth = match host_window {
        DesktopPaneHost::Main { focus_auth } => focus_auth,
        DesktopPaneHost::Popup => {
            session_ui.in_popup = true;
            if session_ui.open_popover == Some(RemoteDesktopToolbarPopover::AskAi) {
                session_ui.open_popover = None;
            }
            true
        }
    };
    session_ui.remote_cursor = live_snapshot.and_then(|s| s.cursor.clone());
    session_ui.rdp_pointer_hidden = live_snapshot.is_some_and(|s| s.rdp_pointer_hidden);
    session_ui.supports_dynamic_resize = protocol == HostProtocol::Rdp || live_snapshot.is_some_and(|s| s.supports_dynamic_resize);
    if let Some(live)=live_snapshot.filter(|s| !s.monitors.is_empty()) {
        session_ui.monitors=live.monitors.clone();
        session_ui.monitor_count=live.monitors.len();
    }
    if let Some(s)=live_snapshot.filter(|s|!s.stage.is_empty()){session_ui.stage_message=s.stage.clone();}
    let endpoint_label = format_remote_desktop_endpoint(
        protocol, active_tab, active_host, destination.as_ref(),
    );
    // Popup tabs retain their original Connecting status. A credentials
    // prompt can be cancelled before a transport snapshot even exists.
    let effective_status = match live_snapshot {
        Some(snapshot) => snapshot.status,
        None if session_ui.connection_intent == ConnectionIntent::Idle => SessionStatus::Disconnected,
        None => active_tab.status,
    };

    if is_rdp && session_ui.clipboard_files_enabled && effective_status == SessionStatus::Connected {
        session_ui.remote_clipboard_files = live_snapshot.map(|s| s.clipboard_files.clone()).unwrap_or_default();
    }
    // Auto-release Keyboard Grab if disconnected or view-only (`RemoteDesktopPane.test.ts`).
    if session_ui.should_release_keyboard_grab(effective_status, true, true) {
        mutate_session_ui(&session_id, cx, |s| s.grab = KeyboardGrab::Local);
        session_ui.grab = KeyboardGrab::Local;
    }

    let is_recording = live_snapshot.is_some_and(|s| s.recording);
    if is_recording && session_ui.recording_started_at.is_none() {
        let now = Instant::now();
        mutate_session_ui(&session_id, cx, |s| s.recording_started_at = Some(now));
        session_ui.recording_started_at = Some(now);
    } else if !is_recording && session_ui.recording_started_at.is_some() {
        mutate_session_ui(&session_id, cx, |s| s.recording_started_at = None);
        session_ui.recording_started_at = None;
    }
    let recording_elapsed_label = session_ui
        .recording_started_at
        .map(|t| format_recording_duration(t.elapsed().as_millis() as i64))
        .unwrap_or_else(|| "00:00".to_string());

    let (fb_w, fb_h) = live_snapshot
        .filter(|s| s.width > 0 && s.height > 0)
        .map(|s| {
            (
                s.width.min(u32::from(u16::MAX)) as u16,
                s.height.min(u32::from(u16::MAX)) as u16,
            )
        })
        .unwrap_or_else(|| default_resolution_dims(protocol));
    let live_res_owned = live_snapshot
        .filter(|s| s.width > 0 && s.height > 0)
        .map(|s| format!("{}×{}", s.width, s.height));
    let resolution_label = live_res_owned
        .as_deref()
        .unwrap_or_else(|| default_resolution_label(protocol));

    let pending_cert = live_snapshot.and_then(|s| s.pending_cert.as_ref());
    let last_error = live_snapshot.and_then(|s| s.last_error.as_deref());
    let ai_state = get_ai_control_state(&session_id);
    let telemetry = get_remote_desktop_telemetry(&session_id);
    // RDP negotiation precedes the first RTT sample. A reconnect can use a
    // different security protocol than the previous session's telemetry.
    if is_rdp && effective_status == SessionStatus::Connected {
        session_ui.rdp_security = live_snapshot.and_then(|s| s.security_label);
        session_ui.encrypted = matches!(session_ui.rdp_security, Some("TLS" | "TLS / NLA" | "RDSTLS"));
    }
    if effective_status == SessionStatus::Connected && telemetry.rtt_ms.is_some() {
        if !is_rdp {
            session_ui.encrypted = telemetry.tls;
        }
        session_ui.tunneled = telemetry.ssh_tunnel;
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let shared_folders = list_shared_folders(host_id);
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    let folder_count = live_snapshot.and_then(|s| s.drives.as_ref()).map_or(0, |d| d.folder_count());
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let folder_count = shared_folders.len();
    let audit_count = list_remote_desktop_audit_entries(Some(&session_id)).len();

    // Auto-check TOFU known certificates store & `ignoreCertErrors` for any pending certificate prompt (`rdplug-017`).
    let cert_protocol = if is_rdp {
        known_certs::CertProtocol::Rdp
    } else {
        known_certs::CertProtocol::Vnc
    };
    let ignore_cert_errors = session_ui.ignore_cert_errors || get_ignore_cert_errors(&session_id);
    let cert_verification = pending_cert.map(|cert| {
        known_certs::app_known_certs(cx)
            .read()
            .verify(cert_protocol, hostname, port, &cert.fingerprint_sha256)
    });
    let auto_accept_cert = cert_verification
        .as_ref()
        .is_some_and(|v| should_auto_accept_cert(v, ignore_cert_errors));
    if let Some(cert) = pending_cert {
        if auto_accept_cert {
            let norm_fp = known_certs::normalize_cert_fingerprint(&cert.fingerprint_sha256);
            if session_ui.last_auto_accepted_cert_fp.as_deref() != Some(norm_fp.as_str()) {
                // Immediately respond `true` to the transport channel so trusted / `ignoreCertErrors`
                // TLS handshakes never stall (`rdplug-017`).
                cert.respond(true);
                mutate_session_ui(&session_id, cx, |s| {
                    s.last_auto_accepted_cert_fp = Some(norm_fp.clone());
                });
            }
        }
    } else if session_ui.last_auto_accepted_cert_fp.is_some() {
        mutate_session_ui(&session_id, cx, |s| {
            s.last_auto_accepted_cert_fp = None;
        });
    }
    let show_cert_dialog = pending_cert.is_some() && !auto_accept_cert;
    let previous_fingerprint = match &cert_verification {
        Some(known_certs::RemoteDesktopCertVerificationResult::Changed {
            previous_fingerprint,
        }) => Some(previous_fingerprint.clone()),
        _ => None,
    };

    let clear_auth = move |sid: &str, cx: &mut App| {
        UiInputRegistry::remove_inputs(input_owner, ["username", "domain", "password"]
            .map(|key| format!("rd.auth.{sid}.{key}")), cx);
    };
    let sid_esc = session_id.clone();
    let menu_trigger = match session_ui.open_popover {
        Some(RemoteDesktopToolbarPopover::Overflow) => Some(session_ui.overflow.trigger(cx)),
        Some(RemoteDesktopToolbarPopover::SharedFolders) => Some(
            if !session_ui.is_fullscreen && folder_count == 0 && resolve_bar_density(pane_width) == ToolbarBarDensity::Narrow {
                session_ui.overflow.trigger(cx)
            } else {
                session_ui.overflow.handle("rdp-shared-folders-btn", cx)
            }
        ),
        Some(RemoteDesktopToolbarPopover::Display) => Some(session_ui.overflow.handle("rd-display-mode", cx)),
        Some(RemoteDesktopToolbarPopover::SpecialKeys) => Some(session_ui.overflow.handle("rd-send-keys", cx)),
        _ => None,
    };
    let on_esc_action = on_action.clone();
    let pane_focus_handle = session_ui
        .pane_focus
        .clone()
        .unwrap_or_else(|| cx.focus_handle());
    let pane_focus_click = pane_focus_handle.clone();
    let live_frame = live_snapshot.and_then(|s| s.render_image.clone());

    // Replace the canvas and its input handlers, including on broker handover.
    if let Some(prompt) = live_snapshot.and_then(|s| s.pending_standard.as_ref()) {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let ui = ui_tokens.security_surface();
        let colors = tokens.security_surface();
        let escape = prompt.clone();
        let cancel = prompt.clone();
        let proceed = prompt.clone();
        let endpoint = if prompt.hostname.contains(':') {
            format!("[{}]:{}", prompt.hostname, prompt.port)
        } else {
            format!("{}:{}", prompt.hostname, prompt.port)
        };
        return div()
            .id("rd-standard-approval")
            .track_focus(&pane_focus_handle)
            .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&pane_focus_click, cx))
            .capture_key_down(move |ev, w, cx| {
                if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                    escape.decide(false);
                    w.prevent_default();
                    cx.stop_propagation();
                }
            })
            .flex_1().min_w_0().h_full().overflow_y_scroll().p(px(16.))
            .flex().flex_col().items_center().bg(rgb(REMOTE_DESKTOP_PANE_BG_HEX))
            .child(div().mt_auto().mb_auto().w_full().max_w(px(444.)).flex_shrink_0()
                .flex().flex_col().gap(px(14.)).p(px(20.)).rounded(px(12.))
                .bg(colors.background).text_color(colors.foreground)
                .child(div().flex().items_center().gap(px(8.)).font_weight(FontWeight::SEMIBOLD)
                    .child(Icon::new(IconName::ShieldAlert).text_color(ui.amber()))
                    .child(messages.text("remoteDesktop.rdp.standardTitle")))
                .child(div().text_size(px(13.)).child(endpoint))
                .child(div().text_size(px(13.)).line_height(px(19.)).whitespace_normal()
                    .child(messages.text("remoteDesktop.rdp.standardWarning")))
                .child(div().flex().flex_wrap().justify_end().gap(px(8.))
                    .child(NcButton::new("rd-standard-cancel", &ui)
                        .variant(NcButtonVariant::Default).label(messages.text("common.cancel"))
                        .on_click(move |_, _, _| cancel.decide(false)))
                    .child(NcButton::new("rd-standard-once", &ui)
                        .variant(NcButtonVariant::Outline).label(messages.text("remoteDesktop.rdp.standardOnce"))
                        .on_click(move |_, _, _| proceed.decide(true)))));
    }

    div()
        .id("remote-desktop-pane")
        .debug_selector(|| "remote-desktop-pane".into())
        .key_context(if session_ui.grab.active() {
            "RemoteDesktopPane remote_desktop_canvas remote_desktop_capture"
        } else {
            "RemoteDesktopPane remote_desktop_canvas"
        })
        .track_focus(&pane_focus_handle)
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(rgb(REMOTE_DESKTOP_PANE_BG_HEX))
        .text_color(tokens.foreground)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.focus(&pane_focus_click, cx);
        })
        // Escape dismissal across open popovers, dialogs, snip overlay, and AI preemption (`rdplug-032`/`081`/`092`/`094`/`096`)
        .capture_key_down({
            let trigger = menu_trigger.clone();
            let sid_esc = sid_esc.clone();
            cx.listener(move |_, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key != "tab" || !trigger.as_ref().is_some_and(|h| h.is_focused(window)) {
                    return;
                }
                mutate_session_ui(&sid_esc, cx, |s| s.open_popover = None);
                if ev.keystroke.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            })
        })
        .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                if preempt_remote_desktop_control(&sid_esc, "escape") {
                    release_all_inputs(&sid_esc, view, window, cx, &on_esc_action);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                let mut handled = false;
                let mut reject_cert = false;
                if cx.has_global::<RemoteDesktopUiGlobal>() {
                    if let Some(state) = cx
                        .global_mut::<RemoteDesktopUiGlobal>()
                        .sessions
                        .get_mut(&sid_esc)
                    {
                        if state.open_popover.is_some() {
                            state.open_popover = None;
                            handled = true;
                        } else if state.snip_open {
                            state.snip_open = false;
                            state.snip_drag_start = None;
                            state.snip_drag_current = None;
                            handled = true;
                        } else if state.auth_dialog_open {
                            state.auth_dialog_open = false;
                            state.connection_intent = ConnectionIntent::Idle;
                            clear_auth(&sid_esc, cx);
                            handled = true;
                        } else if state.audit_dialog_open {
                            state.audit_dialog_open = false;
                            handled = true;
                        } else if show_cert_dialog {
                            reject_cert = true;
                            handled = true;
                        }
                    }
                }
                if reject_cert {
                    on_esc_action(view, RemoteDesktopAction::CertificateDecision(false), window, cx);
                }
                if handled {
                    if let Some(trigger) = &menu_trigger { window.focus(trigger, cx); }
                    cx.stop_propagation();
                    cx.notify();
                }
            }
        }))
         .when(session_ui.is_fullscreen, |el| el.child(fullscreen::observer(session_id.clone())))
        .child(render_remote_desktop_toolbar(
            tokens,
            &ui_tokens,
            &session_id,
            host_id,
            protocol,
            display_title,
            hostname,
            port,
            effective_status,
            live_res_owned.as_deref().unwrap_or_default(),
            pane_width,
            is_recording,
            live_snapshot.is_some_and(|s| s.stopping_recording),
            &recording_elapsed_label,
            &session_ui,
            &telemetry,
            folder_count,
            &ai_state,
            audit_count,
            on_action.clone(),
            cx,
        ))
        // Optional RemoteApp program mode notice banner (`rdplug-022`)
        .when(session_ui.show_remote_app_notice, |this| {
            let messages = netcatty_ui::i18n::Messages::current(cx);
            let open = on_action.clone();
            let sid = session_id.clone();
            this.child(
                div()
                    .w_full()
                    .flex_none()
                    .px(px(12.0))
                    .py(px(4.0))
                    .border_b_1()
                    .border_color(rgb(BLUE_500).alpha(0.25))
                    .bg(tokens.background)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(11.0))
                    .text_color(tokens.foreground)
                    .child(Icon::new(IconName::AppWindow).size(px(12.0)))
                    .child(div().flex_1().min_w_0().child(messages.text("remoteDesktop.rdp.remoteAppNotice")))
                    .child(NcButton::new("rd-remoteapp-system", &ui_tokens)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Xs)
                        .label(messages.text("remoteDesktop.toolbar.openSystemRdp"))
                        .on_click(cx.listener(move |v, _, w, cx| open(v, RemoteDesktopAction::OpenSystem, w, cx))))
                    .child(NcButton::new("rd-remoteapp-dismiss", &ui_tokens)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon(IconName::X)
                        .accessibility_label(messages.text("common.close"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            mutate_session_ui(&sid, cx, |s| s.show_remote_app_notice = false);
                            cx.notify();
                        }))),
            )
        })
        // 2. Live RGBA/BGRA framebuffer + overlays (Snip < AI < Connecting/Disconnected < Cert)
        .child(render_remote_desktop_canvas(
            tokens,
            &ui_tokens,
            &session_id,
            protocol,
            effective_status,
            distro,
            display_title,
            hostname,
            port,
            &endpoint_label,
            pane_width,
            last_error,
            (fb_w, fb_h),
            &session_ui,
            &ai_state,
            live_frame.clone(),
            if show_cert_dialog { pending_cert } else { None },
            previous_fingerprint.as_deref(),
            on_action.clone(),
            cx,
        ))
        // 3. Active toolbar popover (with outside-click backdrop & Escape dismiss)
        .when_some(session_ui.open_popover, |this, popover| {
            this.child(render_toolbar_popover(
                tokens,
                &ui_tokens,
                &session_id,
                host_id,
                protocol,
                display_title,
                hostname,
                port,
                resolution_label,
                popover,
                effective_status,
                is_recording,
                live_snapshot.is_some_and(|s|s.stopping_recording),
                &session_ui,
                &telemetry,
                #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
                &shared_folders,
                #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                live_snapshot.and_then(|s| s.drives.clone()),
                &ai_state,
                audit_count,
                live_frame.clone(),
                on_action.clone(),
                cx,
            ))
        })
        // 4. Interactive RemoteDesktopAuthDialog (fixes `_password` discard; passes username/password/domain)
        .when(session_ui.auth_dialog_open, |this| {
            let sid = session_id.clone();
            let sid_submit = session_id.clone();
            let weak_submit = cx.weak_entity();
            let on_submit_act = on_action.clone();
            let sid_close = session_id.clone();
            let weak_close = cx.weak_entity();
            let sid_toggle_vnc = session_id.clone();
            let weak_toggle_vnc = cx.weak_entity();
            let auth_focus = session_ui
                .dialog_focus
                .clone()
                .unwrap_or_else(|| cx.focus_handle());
            this.child(RemoteDesktopAuthDialog {
                session_id: sid,
                protocol,
                host_title: display_title.to_string(),
                hostname: hostname.to_string(),
                port,
                initial_username: session_ui.auth_username.clone(),
                initial_domain: session_ui.auth_domain.clone(),
                show_vnc_username: session_ui.show_vnc_username,
                error_message: session_ui.auth_error.clone(),
                focus_handle: auth_focus,
                focus_auth,
                fullscreen: session_ui.is_fullscreen,
                tokens: ui_tokens.security_surface(),
                on_toggle_vnc_username: Rc::new(move |_window, cx| {
                    mutate_session_ui(&sid_toggle_vnc, cx, |s| {
                        s.show_vnc_username = !s.show_vnc_username;
                    });
                    let _ = weak_toggle_vnc.update(cx, |_, cx| cx.notify());
                }),
                on_cancel: Rc::new(move |_window, cx| {
                    clear_auth(&sid_close, cx);
                    mutate_session_ui(&sid_close, cx, |s| {
                        s.auth_dialog_open = false;
                        s.connection_intent = ConnectionIntent::Idle;
                    });
                    let _ = weak_close.update(cx, |_, cx| cx.notify());
                }),
                on_submit: Rc::new(move |username, password, domain, window, cx| {
                    clear_auth(&sid_submit, cx);
                    let (norm_user, norm_domain) = if protocol == HostProtocol::Rdp {
                        split_windows_user_domain(&username, Some(&domain))
                    } else {
                        (username.trim().to_string(), String::new())
                    };
                    set_runtime_credentials(
                        &sid_submit,
                        RuntimeRemoteDesktopCredentials {
                            username: norm_user.clone(),
                            password,
                            domain: norm_domain.clone(),
                        },
                    );
                    mutate_session_ui(&sid_submit, cx, |s| {
                        s.auth_username = norm_user.clone();
                        s.auth_domain = norm_domain;
                        s.last_submitted_user = Some(norm_user);
                        s.auth_error = None;
                        s.auth_dialog_open = false;
                        s.connection_intent = ConnectionIntent::Active;
                    });
                    let _ = weak_submit.update(cx, |view, cx| {
                        on_submit_act(view, RemoteDesktopAction::Reconnect, window, cx);
                        cx.notify();
                    });
                }),
            })
        })
        // 5. AI Computer Use Audit Log Dialog (`RemoteDesktopAuditDialog.tsx`)
        .when(session_ui.audit_dialog_open, |this| {
            this.child(render_audit_dialog(input_owner,
                &tokens.security_surface(),
                &ui_tokens.security_surface(),
                &session_id,
                display_title,
                &session_ui,
                cx,
            ))
        })
        // Paint the grab ring over the canvas without changing layout or hitboxes.
        // Deferred fullscreen controls and popovers still paint above this layer.
        .when(session_ui.grab.active(), |this| {
            let color = tokens.primary.alpha(0.80);
            this.child(gpui_kit::canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    window.paint_quad(gpui_kit::quad(
                        bounds,
                        px(0.),
                        gpui_kit::transparent_black(),
                        px(2.),
                        color,
                        gpui_kit::BorderStyle::Solid,
                    ));
                },
            ).absolute().inset_0())
        })
}

pub(super) fn default_resolution_dims(protocol: HostProtocol) -> (u16, u16) {
    match protocol {
        HostProtocol::Rdp => (1920, 1080),
        _ => (1280, 800),
    }
}

pub(super) fn default_resolution_label(protocol: HostProtocol) -> &'static str {
    match protocol {
        HostProtocol::Rdp => "1920×1080",
        _ => "1280×800",
    }
}

pub(super) fn format_remote_desktop_endpoint(
    protocol: HostProtocol,
    active_tab: &WorkTabItem,
    active_host: Option<&HostEntry>,
    destination: Option<&(String, u16)>,
) -> String {
    // Like RemoteDesktopPane, show the original host and resolved desktop port.
    // A companion host's SSH account, SSH port and tunnel target are not this caption.
    if let Some((host, port)) = destination {
        return format!("{}:{port}", host.trim());
    }
    if let Some(host) = active_host {
        let port = if host.protocol == protocol && host.port != 0 {
            host.port
        } else {
            protocol.default_port()
        };
        return format!("{}:{port}", host.hostname.trim());
    }
    // Restored tabs can render before the launch target is available.
    let address = active_tab.address.as_deref().unwrap_or("127.0.0.1");
    let host = address.rsplit('@').next().unwrap_or_default().trim();
    if host.parse::<std::net::Ipv6Addr>().is_ok() || !host.contains(':') {
        format!("{host}:{}", protocol.default_port())
    } else {
        host.to_owned()
    }
}

// ============================================================================
// Toolbar Renderer (`RemoteDesktopToolbar.tsx`)
// ============================================================================
