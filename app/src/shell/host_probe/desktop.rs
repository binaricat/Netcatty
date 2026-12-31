use super::*;
use crate::chrome::remote_desktop_pane::known_certs::{
    app_known_certs, CertProtocol, RemoteDesktopCertVerificationResult,
};
use netcatty_transport::remote_desktop::probe::{self, ProbeOptions, ProbeProtocol};
use netcatty_transport::types::{RdpSecurityMode, RemoteDesktopEvent};

pub(in crate::shell) fn desktop_probe_options(host: &netcatty_domain::models::Host) -> ProbeOptions {
    let rd = host.rdp_config.as_ref();
    let allow_legacy_tls = rd
        .and_then(|c| c.extras.get("allowLegacyTls"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let prefer_rsa_key_exchange = rd
        .and_then(|c| c.extras.get("preferRsaKeyExchange"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    ProbeOptions {
        windows_tls: rd.is_some_and(|r| r.windows_tls_enabled()),
        allow_legacy_tls,
        prefer_rsa_key_exchange,
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn run_desktop_host_probe(
        &mut self,
        draft: &str,
        entry: &HostEntry,
        source: Rc<ProbeSource>,
        protocol: HostProtocol,
        cx: &mut Context<Self>,
    ) {
        if let Some(previous) = self.host_probe_cancel.take() {
            previous.cancel();
        }
        let effective = self
            .resolved_session_host(draft, &entry.id)
            .unwrap_or_else(|| source.host.clone());
        let kind = if protocol == HostProtocol::Rdp {
            WorkTabKind::Rdp
        } else {
            WorkTabKind::Vnc
        };
        // The desktop probe reads protocol and certificate data before authentication.
        let endpoint = super::super::remote_desktop_launch::endpoint(
            kind,
            entry,
            Some(&effective),
            &[],
            |_| None,
            || None,
        );
        let rd = effective.rdp_config.as_ref();
        let probe_options = desktop_probe_options(&effective);
        let probe_protocol = if protocol == HostProtocol::Rdp {
            use netcatty_domain::models::RdpSecurityMode as Saved;
            let security = match rd.and_then(|c| c.security_mode) {
                Some(Saved::Nla) => RdpSecurityMode::Nla,
                Some(Saved::Tls) => RdpSecurityMode::Tls,
                Some(Saved::Rdp) => RdpSecurityMode::StandardRdp,
                _ => RdpSecurityMode::Auto,
            };
            ProbeProtocol::Rdp {
                security,
                load_balance_info: rd.and_then(|c| c.load_balance_info.clone()),
            }
        } else {
            ProbeProtocol::Vnc
        };
        let token = tokio_util::sync::CancellationToken::new();
        let (tx, rx) = async_channel::unbounded();
        let (ssh_budget, route) = self.file_route_with_probe(
            draft,
            entry,
            endpoint.tunnel,
            false,
            Some(tx.clone()),
            Some(token.clone()),
            cx,
        );
        // Eight seconds each for TCP and protocol negotiation, plus two
        // seconds for the transport to report its own timeout.
        let timeout = ssh_budget.saturating_add(std::time::Duration::from_secs(18));
        let mut probe = HostProbe::for_endpoint(
            &effective,
            source,
            protocol,
            &endpoint.host,
            endpoint.port,
            timeout,
        );
        probe.host = effective.hostname.clone();
        self.host_probe = Some(probe);
        self.host_probe_cancel = Some(token.clone());
        self.schedule_probe_deadline(token.clone(), cx);
        let routing_token = token.clone();
        let events_token = token.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if events_token.is_cancelled() {
                    break;
                }
                if let RemoteDesktopEvent::Stage(line) = event {
                    if this
                        .update(cx, |shell, cx| {
                            if let Some(probe) = &mut shell.host_probe {
                                let stage = if line == "TCP connected" {
                                    netcatty_terminal::TerminalConnectionStage::TcpConnected
                                } else if line.starts_with("Connecting ")
                                    || line.starts_with("SSH ")
                                {
                                    netcatty_terminal::TerminalConnectionStage::Connecting
                                } else {
                                    netcatty_terminal::TerminalConnectionStage::Authenticating
                                };
                                let progress = match stage {
                                    netcatty_terminal::TerminalConnectionStage::TcpConnected => 40,
                                    netcatty_terminal::TerminalConnectionStage::Authenticating => {
                                        70
                                    }
                                    _ => 10,
                                };
                                probe.on_progress(TerminalConnectionProgress {
                                    hop: 1,
                                    total_hops: 1,
                                    label: probe.label.clone(),
                                    address: probe.address.clone(),
                                    stage,
                                    detail: Some(line.clone()),
                                    log_line: line,
                                    progress_percent: progress,
                                });
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        })
        .detach();
        let probe_cancel = routing_token.clone();
        let task = TokioRuntime::handle(cx).spawn(async move {
            let resolved_route = tokio::select! {
                biased;
                _ = routing_token.cancelled() => return None,
                resolved = route => match resolved {
                    Ok(route) => route,
                    Err(err) => return Some(Err(err)),
                },
            };
            match probe::probe_with_cancel(
                resolved_route,
                None,
                &endpoint.host,
                endpoint.port,
                probe_protocol,
                probe_options,
                tx,
                probe_cancel,
            )
            .await
            {
                Err(netcatty_transport::types::TransportError::Cancelled) => None,
                other => Some(other),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or_else(|error| {
                Some(Err(netcatty_transport::types::TransportError::Connect(
                    error.to_string(),
                )))
            });
            let Some(result) = result.filter(|_| !token.is_cancelled()) else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                if let Some(probe) = &mut shell.host_probe {
                    match result {
                        Ok(report) => {
                            probe.desktop = Some(report);
                            probe.report = Some(ConnectionTestReport {
                                ok: true,
                                ..Default::default()
                            });
                        }
                        Err(error) => {
                            probe.report = Some(ConnectionTestReport {
                                error: Some(crate::chrome::remote_desktop_pane::desktop_error_hint(
                                    error.to_string(),
                                    &netcatty_ui::i18n::Messages::current(cx),
                                )),
                                ..Default::default()
                            })
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn desktop_probe_summary(
        &self,
        probe: &HostProbe,
        tokens: &NetcattyTokens,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let report = probe.desktop.as_ref()?;
        use crate::chrome::protocol_visuals::{protocol_colors, render_protocol_icon};
        use gpui_kit::assets::IconName;
        use gpui_kit::base::{SelectableText, TextSelectionLayer};
        use gpui_kit::component::Icon;

        let dark = tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark;
        let green: Hsla = rgb(if dark { 0x34d399 } else { 0x059669 }).into();
        let amber: Hsla = rgb(if dark { 0xfbbf24 } else { 0xd97706 }).into();
        let colors = protocol_colors(probe.protocol);
        let badge = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(colors.badge_border)
            .bg(colors.badge_bg)
            .px(px(6.))
            .py(px(2.))
            .text_size(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.badge_fg)
            .child(render_protocol_icon(probe.protocol, 11., colors.badge_fg))
            .child(probe.protocol.badge_label());
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(badge)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family("monospace")
                            .text_size(px(11.))
                            .text_color(tokens.muted_foreground)
                            .child(probe.address.clone()),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "host-probe-desktop-rtt".into())
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .px(px(8.))
                    .py(px(2.))
                    .bg(Hsla::from(rgb(0x10b981)).opacity(0.15))
                    .font_family("monospace")
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(green)
                    .child(format!("{} ms", report.rtt_ms)),
            );
        let row = |label: &'static str, value: AnyElement| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(tokens.muted_foreground)
                        .child(label),
                )
                .child(value)
        };
        let is_rdp = probe.protocol == HostProtocol::Rdp;
        let mut details = div().flex().flex_col().gap(px(6.)).text_size(px(11.));
        if !report.banner.is_empty() {
            details = details.child(row(
                if is_rdp { "Security" } else { "RFB Banner" },
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .when(!is_rdp, |el| el.font_family("monospace"))
                    .child(report.banner.clone())
                    .into_any_element(),
            ));
        }
        if !report.security_types.is_empty() {
            let chips = div()
                .debug_selector(|| "host-probe-vnc-security-types".into())
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(4.))
                .children(report.security_types.iter().map(|name| {
                    div()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(tokens.border.opacity(0.6))
                        .bg(tokens.muted.opacity(0.6))
                        .px(px(6.))
                        .py(px(2.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone())
                }));
            details = details.child(row("Security Types", chips.into_any_element()));
        }
        if let Some(tls) = &report.tls {
            details = details.child(row(
                "TLS",
                div()
                    .font_family("monospace")
                    .truncate()
                    .text_size(px(10.))
                    .child(tls.clone())
                    .into_any_element(),
            ));
        }
        let mut card = div()
            .debug_selector(|| "host-probe-desktop-summary".into())
            .flex()
            .flex_col()
            .gap(px(10.))
            .w_full()
            .p(px(12.))
            .rounded(px(8.))
            .bg(tokens.background.opacity(0.5))
            .border_1()
            .border_color(tokens.border.opacity(0.5))
            .text_size(px(12.))
            .text_color(tokens.foreground)
            .child(header)
            .child(details);
        if let Some(cert) = &report.certificate {
            let protocol = if is_rdp {
                CertProtocol::Rdp
            } else {
                CertProtocol::Vnc
            };
            let state = app_known_certs(cx).read().verify(
                protocol,
                &probe.host,
                probe.port,
                &cert.fingerprint,
            );
            let trusted = matches!(state, RemoteDesktopCertVerificationResult::Trusted { .. });
            let (status, icon, tint) = match state {
                RemoteDesktopCertVerificationResult::Trusted { .. } => {
                    ("Trusted", IconName::ShieldCheck, green)
                }
                RemoteDesktopCertVerificationResult::FirstSeen => {
                    ("First Seen", IconName::ShieldQuestionMark, amber)
                }
                RemoteDesktopCertVerificationResult::Changed { .. } => {
                    ("Changed", IconName::ShieldAlert, tokens.destructive)
                }
            };
            let name = if cert.subject.is_empty() {
                &cert.issuer
            } else {
                &cert.subject
            };
            let mut certificate = div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(tokens.border.opacity(0.5))
                .bg(tokens.muted.opacity(0.3))
                .text_size(px(10.))
                .child(TextSelectionLayer)
                .child(row(
                    "SHA-256 Certificate",
                    div()
                        .debug_selector(move || format!("host-probe-certificate-{status}"))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tint)
                        .child(Icon::new(icon).size(px(12.)))
                        .child(status)
                        .into_any_element(),
                ))
                .child(
                    div()
                        .debug_selector(|| "host-probe-fingerprint-text".into())
                        .font_family("monospace")
                        .line_height(px(16.))
                        .child(SelectableText::new(
                            "host-probe-fingerprint",
                            cert.fingerprint.clone(),
                        )),
                )
                .when(!name.is_empty(), |el| {
                    el.child(
                        div()
                            .truncate()
                            .text_color(tokens.muted_foreground)
                            .child(name.clone()),
                    )
                });
            if !trusted {
                let host = probe.host.clone();
                let port = probe.port;
                let cert = cert.clone();
                let shell = cx.weak_entity();
                let hover = tokens.accent;
                let button = div()
                    .id("trust-probe-certificate")
                    .debug_selector(|| "trust-probe-certificate".into())
                    .cursor_pointer()
                    .h(px(24.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(tokens.border)
                    .bg(tokens.background)
                    .hover(move |el| el.bg(hover))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(Icon::new(IconName::CircleCheck).size(px(11.)))
                    .child("Trust Fingerprint")
                    .on_click(move |_, _, cx| {
                        let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
                        let saved = app_known_certs(cx).write().trust(
                            protocol,
                            &host,
                            port,
                            &cert.fingerprint,
                            Some(cert.subject.clone()),
                            Some(cert.issuer.clone()),
                            Some(cert.valid_from.clone()),
                            Some(cert.valid_to.clone()),
                            now_ms,
                        );
                        if saved.is_none() {
                            crate::chrome::overlays::toast_error(
                                "Could not save the certificate fingerprint.",
                                None,
                            );
                        }
                        if saved.is_some() {
                            let _ = shell.update(cx, |shell, cx| {
                                shell.refresh_desktop_certificates(cx);
                                cx.refresh_windows();
                            });
                        }
                    });
                certificate =
                    certificate.child(div().pt(px(4.)).flex().justify_end().child(button));
            }
            card = card.child(certificate);
        }
        Some(card.into_any_element())
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::super::ui_test_support::{click, window};
    use super::*;
    use crate::chrome::vault::aside::{KEY_VNC_PORT, KEY_VNC_TARGET};
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    #[ignore = "requires isolated SSH and VNC servers on the same lab network"]
    fn manual_companion_vnc_probe_uses_draft_ssh_and_real_tunnel() {
        let pass = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
        let target = std::env::var("NETCATTY_VNC_TUNNEL_PROBE_TARGET").unwrap();
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        let close_dialog = crate::shell::ui_test_support::connection_action(&mut ui, "common.close");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                for (field, value) in [
                    (&s.aside_label_input, "SSH with VNC"),
                    (&s.aside_hostname_input, "127.0.0.1"),
                    (&s.aside_port_input, "22222"),
                    (&s.aside_username_input, "testuser"),
                    (&s.aside_password_input, pass.as_str()),
                ] {
                    field.update(cx, |input, cx| input.set_value(value, w, cx));
                }
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |state| {
                    state.companion_vnc = true;
                    state.vnc_tunnel = true;
                    state.login_method = "Password";
                });
                UiInputRegistry::set_value(KEY_VNC_TARGET, &target, w, cx);
                UiInputRegistry::set_value(KEY_VNC_PORT, "5900", w, cx);
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "host-aside-protocol-bar-vnc");
        click(&mut ui, "host-aside-test-btn");
        let started = std::time::Instant::now();
        let mut confirmed = false;
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds("sftp-host-key-once").is_some() {
                click(&mut ui, "sftp-host-key-once");
                confirmed = true;
            }
            let done = ui.update(|_, cx| {
                let probe = shell.read(cx).host_probe.as_ref().unwrap();
                assert_eq!(probe.protocol, HostProtocol::Vnc);
                if let Some(r) = &probe.report {
                    assert!(r.ok, "{:?} {:?}", r.error, probe.logs);
                    assert!(probe.logs.iter().any(|s| s.contains("SSH tunnel")));
                    assert!(probe.desktop.as_ref().unwrap().banner.starts_with("RFB "));
                    true
                } else {
                    false
                }
            });
            if done {
                break;
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(30));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(confirmed);
        click(&mut ui, close_dialog);
        app.quit();
    }

    #[::core::prelude::v1::test]
    #[ignore = "requires isolated xrdp and TigerVNC listeners on loopback"]
    fn manual_rdp_and_vnc_probes_show_server_results_without_desktop_credentials() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        let close_dialog = crate::shell::ui_test_support::connection_action(&mut ui, "common.close");
        let show_logs = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.connection.showLogs");
        let hide_logs = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.connection.hideLogs");
        use crate::chrome::remote_desktop_pane::known_certs::{
            FixtureCertificateStore, KnownRemoteDesktopCertStore,
        };
        let store_file = root.path().join("test-certificates.json");
        ui.update(|_, cx| {
            cx.set_global(FixtureCertificateStore(parking_lot::RwLock::new(
                KnownRemoteDesktopCertStore::from_disk(store_file.clone()),
            )))
        });
        for (protocol, port) in [(HostProtocol::Rdp, "13389"), (HostProtocol::Vnc, "15900")] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.open_new_host_aside(protocol, w, cx);
                    for (field, value) in [
                        (&s.aside_label_input, "Protocol test"),
                        (&s.aside_hostname_input, "127.0.0.1"),
                        (&s.aside_port_input, port),
                        (&s.aside_password_input, "invalid-fixture-password"),
                    ] {
                        field.update(cx, |input, cx| input.set_value(value, w, cx));
                    }
                    cx.notify();
                });
                w.render_frame(cx);
            });
            click(&mut ui, "host-aside-test-btn");
            let started = std::time::Instant::now();
            loop {
                ui.run_until_parked();
                let done = ui.update(|w, cx| {
                    w.render_frame(cx);
                    let shell = shell.read(cx);
                    let probe = shell.host_probe.as_ref().unwrap();
                    assert_eq!(probe.protocol, protocol);
                    assert_eq!(probe.port.to_string(), port);
                    if let Some(result) = &probe.report {
                        assert!(result.ok, "{:?}", result.error);
                        true
                    } else {
                        false
                    }
                });
                if done {
                    break;
                }
                assert!(started.elapsed() < std::time::Duration::from_secs(16));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let summary = ui.debug_bounds("host-probe-desktop-summary").expect("desktop test report");
            let connected = ui.debug_bounds(if protocol == HostProtocol::Rdp {
                "host-probe-rdp-negotiated"
            } else {
                "terminal-connection-status-connected"
            }).expect("probe result indicator");
            assert!(summary.bottom() <= connected.top(), "the connected row belongs below the report");
            assert!(ui.debug_bounds("host-probe-desktop-rtt").is_some());
            if protocol == HostProtocol::Vnc {
                assert!(ui.debug_bounds("host-probe-vnc-security-types").is_some());
            }
            ui.update(|_, cx| {
                let probe = shell.read(cx).host_probe.as_ref().unwrap();
                let result = probe.desktop.as_ref().unwrap();
                if protocol == HostProtocol::Rdp {
                    assert!(result.tls.is_some());
                    assert!(result
                        .certificate
                        .as_ref()
                        .is_some_and(|cert| cert.fingerprint.starts_with("SHA256:")));
                } else {
                    assert!(result.banner.starts_with("RFB "));
                    assert!(result.security_types.iter().any(|s| s == "VNCAuth"));
                }
                assert!(probe
                    .logs
                    .iter()
                    .all(|line| !line.contains("invalid-fixture-password")));
            });
            if protocol == HostProtocol::Rdp {
                assert!(ui
                    .debug_bounds("host-probe-certificate-First Seen")
                    .is_some());
                let fingerprint = ui.debug_bounds("host-probe-fingerprint-text").unwrap();
                let start =
                    gpui::point(fingerprint.origin.x + px(1.), fingerprint.origin.y + px(7.));
                let end = gpui::point(fingerprint.right() - px(1.), fingerprint.bottom() - px(1.));
                ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
                ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
                ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
                ui.update(|window, cx| {
                    let selection = gpui_kit::base::TextSelection::selected_text(window, cx);
                    assert_eq!(
                        selection.as_str(),
                        shell
                            .read(cx)
                            .host_probe
                            .as_ref()
                            .unwrap()
                            .desktop
                            .as_ref()
                            .unwrap()
                            .certificate
                            .as_ref()
                            .unwrap()
                            .fingerprint
                    );
                });
                // A directory at the isolated trust-store path makes the atomic save fail.
                // Removing it lets the user retry the same fingerprint.
                std::fs::create_dir(&store_file).unwrap();
                click(&mut ui, "trust-probe-certificate");
                assert!(ui
                    .debug_bounds("host-probe-certificate-First Seen")
                    .is_some());
                std::fs::remove_dir(&store_file).unwrap();
                click(&mut ui, "trust-probe-certificate");
                assert!(ui.debug_bounds("host-probe-certificate-Trusted").is_some());
                // Pre-existing trust in a different fingerprint on this same endpoint.
                ui.update(|window, cx| {
                    assert!(app_known_certs(cx)
                        .write()
                        .trust(
                            CertProtocol::Rdp,
                            "127.0.0.1",
                            13389,
                            &"ab".repeat(32),
                            None,
                            None,
                            None,
                            None,
                            1
                        )
                        .is_some());
                    shell.update(cx, |_, cx| cx.notify());
                    window.render_frame(cx);
                });
                assert!(ui.debug_bounds("host-probe-certificate-Changed").is_some());
                click(&mut ui, "trust-probe-certificate");
                assert!(ui.debug_bounds("host-probe-certificate-Trusted").is_some());
                assert!(ui.debug_bounds("trust-probe-certificate").is_none());
                let saved = KnownRemoteDesktopCertStore::from_disk(store_file.clone());
                assert_eq!(
                    saved
                        .get_fingerprints(CertProtocol::Rdp, "127.0.0.1", 13389)
                        .len(),
                    1
                );
            }
            click(&mut ui, show_logs);
            assert!(ui.debug_bounds("connection-log-row-0").is_some());
            click(&mut ui, hide_logs);
            click(&mut ui, close_dialog);
        }
        app.quit();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "desktop_refusal_tests.rs"]
mod desktop_refusal_tests;

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn desktop_probe_options_reads_legacy_tls_and_krsa_extras() {
        let mut host = netcatty_domain::models::Host::default();
        assert_eq!(desktop_probe_options(&host), ProbeOptions::default());

        let mut rdp = netcatty_domain::models::RdpConfig::default();
        rdp.extras
            .insert("allowLegacyTls".into(), serde_json::Value::Bool(true));
        rdp.extras
            .insert("preferRsaKeyExchange".into(), serde_json::Value::Bool(true));
        host.rdp_config = Some(rdp);
        assert_eq!(
            desktop_probe_options(&host),
            ProbeOptions {
                windows_tls: false,
                allow_legacy_tls: true,
                prefer_rsa_key_exchange: true,
            }
        );
    }
}
