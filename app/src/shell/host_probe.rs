use super::*;
mod desktop;
pub(super) use desktop::desktop_probe_options;
mod login;
#[cfg(all(test, feature = "ui-tests"))]
mod draft_password_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod target_tests;
use crate::theme::NetcattyTokens;
use netcatty_terminal::{
    AuthDialogUiProps, ChainProgress, TerminalChromeAction, TerminalConnectionProgress,
};
use netcatty_transport::remote_desktop::probe::DesktopProbeReport;
use netcatty_transport::{ssh::ConnectionTestReport, types::SshConnectConfig};

/// Electron applies the short probe limits only to the SSH destination
/// (including a desktop companion's tunnel), never to its jump hosts.
pub(super) fn prepare_ssh_test_target(config: &mut SshConnectConfig) {
    use netcatty_transport::SshAuthMethod;
    config.connect_timeout_secs = 8;
    config.auth_timeout_secs = 15;
    if config.auth_method != SshAuthMethod::Auto
        || config.keys.iter().any(|key| key.key_id.is_some())
        || netcatty_domain::credentials::sanitize_credential_value(config.password.as_deref())
            .is_none_or(|password| password.is_empty())
    {
        return;
    }
    // Fallback IdentityFile paths are not a user-selected vault key. Test
    // exactly the supplied password, without trying files or the agent first.
    config.auth_method = SshAuthMethod::Password;
    config.keys.clear();
    config.default_key_passphrases = Default::default();
    config.use_ssh_agent = false;
    config.agent_public_keys.clear();
    config.identities_only = false;
    if !config.agent_forwarding {
        config.identity_agent = None;
    }
}

pub(super) fn ssh_hop_budget(config: &SshConnectConfig) -> std::time::Duration {
    std::time::Duration::from_secs(
        config.connect_timeout_secs.max(1).saturating_add(config.auth_timeout_secs.max(1)),
    )
}

pub(super) fn ssh_handshake_budget(config: &SshConnectConfig) -> std::time::Duration {
    config.jump_chain.iter().fold(ssh_hop_budget(config), |total, hop| {
        total.saturating_add(ssh_hop_budget(hop))
    })
}

pub(super) struct ProbeSource {
    pub(super) host: netcatty_domain::models::Host,
    pub(super) work_surface: bool,
}

pub(super) struct HostProbe {
    pub(super) source: Rc<ProbeSource>,
    label: String,
    address: String,
    protocol: HostProtocol,
    pub(super) desktop: Option<DesktopProbeReport>,
    host: String,
    port: u16,
    distro: &'static str,
    avatar: Option<HostAvatarOverride>,
    stage: Option<TerminalConnectionProgress>,
    ssh_draft: Option<(netcatty_domain::models::Host,SshConnectConfig)>,
    login: login::Login,
    pub(super) key_prompt: Option<netcatty_terminal::TerminalPrompt>,
    percent: u8,
    second_segment_at:Option<std::time::Instant>,
    timeout: std::time::Duration,
    deadline: std::time::Instant,
    pub(super) logs: Vec<String>,
    pub(super) show_logs: bool,
    pub(super) report: Option<ConnectionTestReport>,
}

impl HostProbe {
    pub(super) fn new(host: &netcatty_domain::models::Host, config: &SshConnectConfig, source: Rc<ProbeSource>) -> Self {
        let timeout = ssh_handshake_budget(config).saturating_add(std::time::Duration::from_secs(2));
        let mut probe=Self::for_endpoint(
            host,
            source,
            HostProtocol::Ssh,
            &config.hostname,
            config.port,
            timeout,
        );
        probe.ssh_draft=Some((host.clone(),config.clone()));
        probe
    }
    fn for_endpoint(
        host: &netcatty_domain::models::Host,
        source: Rc<ProbeSource>,
        protocol: HostProtocol,
        hostname: &str,
        port: u16,
        timeout: std::time::Duration,
    ) -> Self {
        Self {
            source,
            deadline: std::time::Instant::now()
                .checked_add(timeout)
                .unwrap_or_else(std::time::Instant::now),
            timeout,
            protocol,
            host: hostname.to_string(),
            port,
            desktop: None,
            label: host.label.clone(),
            address: netcatty_domain::host_tree::format_host_port(hostname, Some(port)),
            distro: netcatty_domain::host_tree::get_effective_host_distro(host),
            avatar: host_avatar_override(host),
            stage: None,
            ssh_draft:None,
            login: Default::default(),
            key_prompt: None,
            percent: netcatty_terminal::CONNECTION_PROGRESS_START,
            second_segment_at:None,
            logs: Vec::new(),
            show_logs: false,
            report: None,
        }
    }

    pub(super) fn on_progress(&mut self, progress: TerminalConnectionProgress) {
        if !progress.log_line.is_empty() {
            self.logs.push(progress.log_line.clone());
            self.logs =
                netcatty_terminal::cap_connection_progress_logs(std::mem::take(&mut self.logs));
        }
        self.percent = self.percent.max(progress.progress_percent);
        self.stage = Some(progress);
    }
}

impl NetcattyShell {
    pub(super) fn schedule_probe_deadline(
        &self,
        cancel: tokio_util::sync::CancellationToken,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |shell, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            if cancel.is_cancelled() {
                break;
            }
            let running = shell.update(cx, |shell, cx| {
                let Some(probe) = &mut shell.host_probe else {
                    return false;
                };
                if probe.report.is_some() {
                    return false;
                }
                let now = std::time::Instant::now();
                if probe.key_prompt.is_some() || shell.host_probe_auth.visible_modal().is_some() {
                    probe.deadline = now.checked_add(probe.timeout).unwrap_or(now);
                } else if now >= probe.deadline {
                    cancel.cancel();
                    probe.report = Some(ConnectionTestReport {
                        error: Some("Connection timed out. Please try again.".into()),
                        ..Default::default()
                    });
                }
                cx.notify();
                probe.report.is_none()
            });
            if !matches!(running, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    pub(super) fn render_host_probe(
        &mut self,
        tokens: &NetcattyTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use netcatty_terminal::SessionStatus;
        self.prepare_probe_login(window,cx);
        let probe=self.host_probe.as_mut()?;
        if probe.percent<=50 || probe.key_prompt.is_some() || probe.report.is_some(){
            probe.second_segment_at=None;
        }else if probe.second_segment_at.is_none(){
            let delay=std::time::Duration::from_millis(320);
            probe.second_segment_at=Some(std::time::Instant::now()+delay);
            let timer=cx.background_executor().timer(delay);
            cx.spawn(async move|shell,cx|{timer.await;let _=shell.update(cx,|_,cx|cx.notify());}).detach();
        }
        let second_unlocked=probe.second_segment_at.is_some_and(|at|std::time::Instant::now()>=at);
        let probe = self.host_probe.as_ref()?;
        let progress = probe.stage.as_ref();
        let chain = progress
            .filter(|p| p.total_hops > 1 && probe.report.is_none())
            .map(|p| ChainProgress {
                current_hop: p.hop,
                total_hops: p.total_hops,
                current_host_label: Some(p.label.clone()),
                current_host_address: Some(p.address.clone()),
            });
        let status = match &probe.report {
            Some(report) if report.ok => SessionStatus::Connected,
            Some(_) => SessionStatus::Error,
            None => SessionStatus::Connecting,
        };
        let shell = cx.weak_entity();
        let protocol = probe.protocol;
        Some(netcatty_terminal::render_connection_dialog(
            netcatty_ui::i18n::Messages::current(cx),
            window.viewport_size().width,
            &probe.label,
            Some(probe.distro),
            probe.avatar,
            &probe.address,
            protocol.as_str(),
            status,
            if status == SessionStatus::Connected {
                100
            } else {
                probe.percent
            },
            second_unlocked,
            progress.map(|p| p.stage),
            progress.and_then(|p| p.detail.as_deref()),
            chain.as_ref(),
            Some(
                probe
                    .deadline
                    .saturating_duration_since(std::time::Instant::now())
                    .as_secs_f64()
                    .ceil() as u32,
            ),
            probe.key_prompt.is_some(),
            false,
            true,
            self.desktop_probe_summary(probe, tokens, cx),
            true,
            probe.report.as_ref().and_then(|r| r.error.as_deref()),
            probe.show_logs,
            &probe.logs,
            probe.key_prompt.as_ref(),
            &probe.login.form(cx),
            probe.login.inputs(),
            probe.login.revealed(),
            false,
            &crate::theme::terminal_appearance::dialog_chrome_colors(tokens),
            move |action, window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    match action {
                        TerminalChromeAction::HostKeyDecision(decision) => {
                            if let Some(netcatty_terminal::TerminalPrompt::HostKeyVerify {
                                respond,
                                ..
                            }) = shell
                                .host_probe
                                .as_mut()
                                .and_then(|probe| probe.key_prompt.take())
                            {
                                let _ = respond.try_send(decision);
                            }
                        }
                        TerminalChromeAction::ToggleConnectionLogs => {
                            if let Some(probe) = &mut shell.host_probe {
                                probe.show_logs = !probe.show_logs;
                            }
                        }
                        TerminalChromeAction::Reconnect => {
                            if let Some(probe) = shell.host_probe.as_ref() {
                                let source = probe.source.clone();
                                let showing = probe.show_logs;
                                shell.launch_host_probe(source, protocol, cx);
                                if let Some(probe) = &mut shell.host_probe {
                                    probe.show_logs = showing;
                                }
                            }
                        }
                        TerminalChromeAction::ClosePane
                        | TerminalChromeAction::CancelConnection
                        | TerminalChromeAction::Disconnect
                        | TerminalChromeAction::DismissConnectionDialog => {
                            shell.cancel_host_probe()
                        }
                        other => {shell.handle_probe_login(other,window,cx);return;}
                    }
                    cx.notify();
                });
            },
        ))
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, connection_action, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn work_host_test_blocks_mouse_navigation_and_retries_its_own_host_after_shortcut() {
        use std::net::TcpListener;
        let live = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let other = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        for listener in [&live, &other] { listener.set_nonblocking(true).unwrap(); }
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        let set_host = |s: &mut NetcattyShell, fixture: &TcpListener, label: &str, w: &mut Window, cx: &mut Context<NetcattyShell>| {
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            let port = fixture.local_addr().unwrap().port().to_string();
            for (field,value) in [(&s.aside_hostname_input,"127.0.0.1"), (&s.aside_port_input, &port), (&s.aside_label_input,label)] {
                field.update(cx, |i,cx| i.set_value(value,w,cx));
            }
        };
        let work = ui.update(|w,cx| shell.update(cx,|s,cx| {
            set_host(s,&other,"Vault draft",w,cx);
            s.on_new_local_shell_action(&NewLocalShellAction,w,cx);
            set_host(s,&live,"Work draft",w,cx);
            s.active_tab_id.clone()
        }));
        ui.update(|w,cx| w.render_frame(cx));
        click(&mut ui,"host-aside-test-btn");
        let accept = |ui: &mut VisualTestContext| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
            loop {
                if let Ok((stream,_)) = live.accept() { return stream; }
                assert!(std::time::Instant::now() < deadline, "work host did not receive the test connection");
                ui.run_until_parked();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let first = accept(&mut ui);
        click(&mut ui,"root-tab-vault");
        assert_eq!(ui.read(|cx|shell.read(cx).active_tab_id.clone()),work);
        // Number-shortcut route switches the tab underneath the global result dialog.
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-1" } else { "ctrl-1" });
        ui.update(|w,cx|w.render_frame(cx));
        assert_eq!(ui.read(|cx|shell.read(cx).active_tab_id.clone()), VAULT_TAB_ID);
        assert!(ui.debug_bounds("terminal-connection-dialog").is_some());
        drop(first);
        let deadline = std::time::Instant::now()+std::time::Duration::from_secs(8);
        while ui.debug_bounds("connection-action-Reconnect").is_none() {
            assert!(std::time::Instant::now()<deadline);
            ui.run_until_parked();
            ui.update(|w,cx|w.render_frame(cx));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // The editor only opens a new connection on explicit retry.
        assert!(matches!(live.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
        click(&mut ui,"connection-action-Reconnect");
        let second = accept(&mut ui);
        assert!(matches!(other.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
        let close = connection_action(&mut ui, "common.close");
        click(&mut ui, close);
        assert!(ui.debug_bounds("terminal-connection-dialog").is_none());
        ui.update(|_,cx|{
            let s=shell.read(cx);
            assert_eq!(s.aside_label_input.read(cx).value().as_str(),"Vault draft");
        });
        drop(second);
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn manual_host_test_shows_live_log_toggles_cancel_retry_and_error() {
        let fixture = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = fixture.local_addr().unwrap().port().to_string();
        let root =
            std::env::temp_dir().join(format!("netcatty-probe-dialog-{}", uuid::Uuid::new_v4()));
        let (mut test, shell, mut ui) = window(&root);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                for (input, value) in [
                    (&s.aside_hostname_input, "127.0.0.1"),
                    (&s.aside_port_input, port.as_str()),
                    (&s.aside_label_input, "Manual connection"),
                ] {
                    input.update(cx, |field, cx| field.set_value(value, w, cx));
                }
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "host-aside-test-btn");
        ui.update(|_,cx| {
            let probe = shell.read(cx).host_probe.as_ref().unwrap();
            assert_eq!(probe.timeout, std::time::Duration::from_secs(25));
        });
        let countdowns = [
            "terminal-connection-countdown-24",
            "terminal-connection-countdown-23",
            "terminal-connection-countdown-22",
            "terminal-connection-countdown-21",
            "terminal-connection-countdown-20",
            "terminal-connection-countdown-19",
            "terminal-connection-countdown-18",
            "terminal-connection-countdown-17",
            "terminal-connection-countdown-16",
        ];
        let wait = std::time::Instant::now();
        while !countdowns.iter().any(|id| ui.debug_bounds(id).is_some()) {
            ui.cx
                .background_executor
                .advance_clock(std::time::Duration::from_millis(100));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(
                wait.elapsed() < std::time::Duration::from_secs(10),
                "Countdown did not move from its 25 second budget"
            );
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let show_logs = connection_action(&mut ui, "terminal.connection.showLogs");
        let hide_logs = connection_action(&mut ui, "terminal.connection.hideLogs");
        let close = connection_action(&mut ui, "common.close");
        click(&mut ui, show_logs);
        let start = std::time::Instant::now();
        while ui.debug_bounds("connection-log-row-0").is_none() {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(start.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let cancel = ui.update(|_, cx| {
            let shell = shell.read(cx);
            let probe = shell.host_probe.as_ref().unwrap();
            assert_eq!(probe.label, "Manual connection");
            assert_eq!(probe.address, format!("127.0.0.1:{port}"));
            assert!(probe.report.is_none());
            shell.host_probe_cancel.clone().unwrap()
        });
        click(&mut ui, hide_logs);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_none());
        click(&mut ui, close);
        assert!(cancel.is_cancelled());
        assert!(ui.debug_bounds("terminal-connection-dialog").is_none());
        drop(fixture);
        click(&mut ui, "host-aside-test-btn");
        for attempt in 0..2 {
            let start = std::time::Instant::now();
            while ui.debug_bounds("connection-action-Reconnect").is_none() {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                assert!(start.elapsed() < std::time::Duration::from_secs(10));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if attempt == 0 {
                click(&mut ui, show_logs);
            }
            assert!(ui.debug_bounds("connection-log-error").is_some());
            if attempt == 0 {
                click(&mut ui, "connection-action-Reconnect");
            }
        }
        click(&mut ui, close);
        assert!(ui.debug_bounds("host-aside-test-btn").is_some());
        test.quit();
        std::fs::remove_dir_all(root).unwrap();
    }
}
