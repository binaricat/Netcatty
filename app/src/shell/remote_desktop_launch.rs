use super::*;
use netcatty_domain::models::{Host, Identity, settings::SessionNetworkTarget};
use netcatty_transport::{
    remote_desktop::DesktopRoute,
    ssh::SshClientConnection,
    types::{RemoteDesktopEvent, TransportError},
};

mod targets;
pub(super) use targets::DesktopSessionTarget;

impl NetcattyShell {
    pub(super) fn direct_desktop_proxy(
        &self,
        tab_id: &str,
        host_id: &str,
    ) -> Result<Option<netcatty_transport::types::ProxyConfig>, TransportError> {
        if let Some(reason) = self.host_execution_error(tab_id, host_id) {
            return Err(TransportError::Connect(reason.into()));
        }
        if self.session_host(tab_id, host_id).is_none() {
            return Ok(None);
        }
        let host = self.resolved_session_host(tab_id, host_id).ok_or_else(|| {
            TransportError::Connect("Cannot resolve the configured desktop route".into())
        })?;
        self.connection_proxy(&host).map_err(TransportError::Connect)
    }

    fn desktop_vault_host(&self, host_id: &str) -> Option<&Host> {
        self.vault_runtime.as_ref()?.find_domain_host(host_id)
    }

    pub(super) fn desktop_session_password(
        &self,
        tab: &WorkTabItem,
        host_id: &str,
    ) -> Option<String> {
        if self
            .desktop_targets
            .get(&tab.id)
            .is_some_and(|target| target.copied || target.is_companion())
            && self.desktop_vault_host(host_id).is_none()
        {
            return None;
        }
        self.quick_session_password(&tab.id, host_id)
    }

    pub(super) fn desktop_hosts(&self, tab: &WorkTabItem) -> Option<(HostEntry, Option<Host>)> {
        let id = tab.host_id.as_deref().or_else(|| {
            self.transient_hosts.get(&tab.id).map(|host| host.id.as_str())
        })?;
        if let Some(target) = self.desktop_targets.get(&tab.id).filter(|t| t.copied || t.is_companion()) {
            let current = if self.desktop_vault_host(id).is_some() {
                Some(self.resolved_session_host("", id)?)
            } else {
                None
            };
            let host = target.resolve(tab, id, current)?;
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
            return Some((entry, Some(host)));
        }
        let entry = self.host_by_id(id).cloned().or_else(|| {
            self.transient_hosts
                .get(&tab.id)
                .map(crate::runtime::vault_runtime::domain_host_to_ui)
        })?;
        Some((entry, self.resolved_session_host(&tab.id, id)))
    }

    pub(super) fn copy_desktop_tab(
        &mut self,
        tab: WorkTabItem,
        intent: TerminalCopyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if intent == TerminalCopyAction::NewWindow {
            self.pop_out_desktop_tab(&tab, cx);
            return;
        }
        let source = tab.id.clone();
        let Some(tab) = self.prepare_desktop_copy(tab, intent) else { return };
        self.insert_copied_tab(&source, tab.clone());
        self.select_tab(tab.id, window, cx);
    }

    fn prepare_desktop_copy(&mut self, mut tab: WorkTabItem, intent: TerminalCopyAction) -> Option<WorkTabItem> {
        let source = tab.id.clone();
        let target = self.desktop_targets.get(&source).cloned().or_else(|| {
            let (entry, saved) = self.desktop_hosts(&tab)?;
            let port = endpoint(tab.kind, &entry, saved.as_ref(), &[], |_| None, || None).port;
            Some(DesktopSessionTarget::new(&entry, port, tab.kind, saved.as_ref()))
        });
        let mut target = target?;
        tab.id = format!("tab-{}", uuid::Uuid::new_v4());
        if tab.host_id.is_none() {
            // A quick desktop owns an in-memory host, with no Vault lookup or
            // restorable ID. Keep the launch data local to each copy's lifetime.
            let host = self.transient_hosts.get(&source).cloned()?;
            self.transient_hosts.insert(tab.id.clone(), host);
        } else {
            target.mark_copy(intent == TerminalCopyAction::Duplicate);
        }
        tab.status = SessionStatus::Connecting;
        self.desktop_targets.insert(tab.id.clone(), target);
        Some(tab)
    }

    pub(super) fn pop_out_desktop_tab(&mut self, source: &WorkTabItem, cx: &mut Context<Self>) {
        if self.app_locked || !matches!(source.kind, WorkTabKind::Rdp | WorkTabKind::Vnc) {
            return;
        }
        let Some(tab) = self.prepare_desktop_copy(source.clone(), TerminalCopyAction::NewWindow) else { return };
        let id = tab.id.clone();
        let Some((host, _)) = self.desktop_hosts(&tab) else {
            self.desktop_targets.remove(&id);
            self.transient_hosts.remove(&id);
            return;
        };
        let content = super::terminal_popup::PopupContent::Desktop {
            tab: tab.clone(),
            host,
            controller: self.rdp_vnc_controller.clone(),
        };
        let result = self.open_terminal_popup_window(
            id.clone(),
            None,
            tab.title.clone(),
            content,
            false,
            cx,
        );
        match result {
            Ok(_) => self.ensure_live_session_for_tab(&tab, cx),
            Err(error) => {
                self.desktop_targets.remove(&id);
                self.transient_hosts.remove(&id);
                toast_error(error, None);
            }
        }
    }
}

pub(super) struct DesktopEndpoint {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub domain: Option<String>,
    pub tunnel: bool,
}

pub(super) fn endpoint(
    kind: WorkTabKind,
    entry: &HostEntry,
    host: Option<&Host>,
    identities: &[Identity],
    identity_password: impl Fn(&Identity) -> Option<String>,
    host_password: impl FnOnce() -> Option<String>,
) -> DesktopEndpoint {
    use netcatty_domain::remote_desktop::{
        RemoteDesktopProtocol, resolve_remote_desktop_connection_spec,
    };

    let protocol = if kind == WorkTabKind::Rdp {
        RemoteDesktopProtocol::Rdp
    } else {
        RemoteDesktopProtocol::Vnc
    };
    let mut synthesized = host.cloned().unwrap_or_else(|| Host {
        id: entry.id.clone(),
        label: entry.label.clone(),
        hostname: entry.hostname.clone(),
        username: entry.username.clone(),
        port: (entry.port > 0).then_some(entry.port),
        protocol: Some(crate::runtime::vault_runtime::ui_proto_to_domain(
            entry.protocol,
        )),
        ..Host::default()
    });
    // The resolver normalizes both configs. Applying defaults earlier turns
    // an absent override into an explicit 3389/5900, hiding the host port.
    if protocol == RemoteDesktopProtocol::Rdp {
        if let Some(d) = entry.domain.as_deref().filter(|s| !s.is_empty()) {
            let cfg = synthesized.rdp_config.get_or_insert_with(Default::default);
            if cfg.domain.as_deref().is_none_or(str::is_empty) {
                cfg.domain = Some(d.to_owned());
            }
        }
    }
    // Resolve the selected identity before touching any local secret. Reading
    // every vault password can trigger prompts for unrelated locked entries.
    let spec = resolve_remote_desktop_connection_spec(&synthesized, protocol, identities);
    let use_host = !spec.is_companion
        || spec.rdp_config.as_ref().and_then(|c| c.use_host_credentials) == Some(true)
        || spec.vnc_config.as_ref().and_then(|c| c.use_host_credentials) == Some(true);
    let password = spec.password.or_else(|| match spec.identity_id.as_deref() {
        Some(id) => identities.iter().find(|identity| identity.id == id)
            .and_then(identity_password),
        None if use_host => host_password(),
        None => None,
    });
    DesktopEndpoint {
        host: spec.hostname,
        port: spec.port,
        username: spec.username,
        password,
        domain: (!spec.domain.is_empty()).then_some(spec.domain),
        tunnel: spec.tunnel_via_host_ssh,
    }
}

#[derive(Clone, Copy)]
enum DesktopDialer {
    Embedded,
    SystemForward,
}

impl NetcattyShell {
    pub(super) fn system_desktop_route(
        &self,
        tab_id: &str,
        entry: &HostEntry,
        tunnel: bool,
        cx: &mut Context<Self>,
    ) -> impl std::future::Future<Output = Result<DesktopRoute, TransportError>> + Send + 'static {
        let reuse = self.desktop_targets.get(tab_id).is_none_or(DesktopSessionTarget::allow_ssh_reuse);
        self.file_route_for_dialer(
            tab_id, entry, tunnel, reuse, None, None, DesktopDialer::SystemForward, cx,
        ).1
    }

    pub(super) fn desktop_route(
        &self,
        tab_id: &str,
        entry: &HostEntry,
        tunnel: bool,
        stages: Option<async_channel::Sender<RemoteDesktopEvent>>,
        cx: &mut Context<Self>,
    ) -> impl std::future::Future<Output = Result<DesktopRoute, TransportError>> + Send + 'static
    {
        let reuse = self.desktop_targets.get(tab_id).is_none_or(DesktopSessionTarget::allow_ssh_reuse);
        self.ssh_file_route(tab_id, entry, tunnel, reuse, stages, cx)
    }
    pub(super) fn ssh_file_route(
        &self,
        tab_id: &str,
        entry: &HostEntry,
        tunnel: bool,
        allow_reuse: bool,
        stages: Option<async_channel::Sender<RemoteDesktopEvent>>,
        cx: &mut Context<Self>,
    ) -> impl std::future::Future<Output = Result<DesktopRoute, TransportError>> + Send + 'static
    {
        self.file_route_with_probe(tab_id,entry,tunnel,allow_reuse,stages,None,cx).1
    }
    pub(super) fn file_route_with_probe(
        &self,tab_id:&str,entry:&HostEntry,tunnel:bool,allow_reuse:bool,
        stages:Option<async_channel::Sender<RemoteDesktopEvent>>,
        probe:Option<tokio_util::sync::CancellationToken>,cx:&mut Context<Self>,
    ) -> (
        std::time::Duration,
        impl std::future::Future<Output=Result<DesktopRoute,TransportError>> + Send + 'static,
    ) {
        self.file_route_for_dialer(
            tab_id, entry, tunnel, allow_reuse, stages, probe, DesktopDialer::Embedded, cx,
        )
    }

    fn file_route_for_dialer(
        &self, tab_id: &str, entry: &HostEntry, tunnel: bool, allow_reuse: bool,
        stages: Option<async_channel::Sender<RemoteDesktopEvent>>,
        probe: Option<tokio_util::sync::CancellationToken>, dialer: DesktopDialer,
        cx: &mut Context<Self>,
    ) -> (
        std::time::Duration,
        impl std::future::Future<Output = Result<DesktopRoute, TransportError>> + Send + 'static,
    ) {
        let resolved = self.resolved_session_host(tab_id, &entry.id);
        let has_jumps = resolved.as_ref()
            .and_then(|h| h.host_chain.as_ref())
            .is_some_and(|c| !c.host_ids.is_empty());
        let config = (tunnel || has_jumps).then(|| {
            let mut ssh = entry.clone();
            ssh.protocol = HostProtocol::Ssh;
            let saved_id = probe.is_none().then_some(entry.id.as_str());
            let password = resolved.as_ref().and_then(|host| self.resolved_login_password(host, saved_id));
            let Some(TerminalLaunchSpec::Ssh(mut cfg)) =
                self.terminal_launch_for_host(tab_id, &ssh, password)
            else {
                return None;
            };
            let mut forwarder_id = entry.id.as_str();
            let chain = resolved.and_then(|h| h.host_chain);
            if !tunnel {
                let mut forwarder = cfg.jump_chain.pop()?;
                // SSH uses the first hop's own proxy before the connection-level
                // fallback. Promoting the last hop must preserve that fallback.
                // Only a system client uses the last jump's local forward policy.
                forwarder.proxy = match (cfg.jump_chain.is_empty(), dialer) {
                    (true, _) | (_, DesktopDialer::SystemForward) => forwarder.proxy.or(cfg.proxy),
                    (false, DesktopDialer::Embedded) => cfg.proxy,
                };
                forwarder.jump_chain = cfg.jump_chain;
                cfg = forwarder;
                forwarder_id = chain.as_ref()?.host_ids.last()?.as_str();
            } else if probe.is_some() {
                host_probe::prepare_ssh_test_target(&mut cfg);
            }
            let existing = if allow_reuse {
                self.workspace_controller
                    .sessions
                    .reusable_sftp_connection(forwarder_id, &cfg, cx)
            } else {
                None
            };
            Some((cfg, existing))
        });
        let route = config.map(|cfg| cfg.ok_or_else(||
            TransportError::Connect("SSH tunnel configuration is missing".into()))).transpose();
        // Electron counts top-level jumpHosts in the desktop countdown.
        // For a companion tunnel they live under sshTunnelConfig instead:
        // keep their transport limits, but only count the tunnel endpoint.
        let budget = match &route {
            Ok(Some((cfg, _))) if tunnel && probe.is_some() => host_probe::ssh_hop_budget(cfg),
            Ok(Some((cfg, _))) => host_probe::ssh_handshake_budget(cfg),
            _ => std::time::Duration::ZERO,
        };
        let connect = self.connect_file_route_in_tab(tab_id, entry.id.clone(), route, stages, probe, cx);
        (budget, connect)
    }

    pub(super) fn connect_file_route(
        &self, host_id: String,
        route: Result<Option<(netcatty_transport::SshConnectConfig, Option<Arc<SshClientConnection>>)>, TransportError>,
        stages: Option<async_channel::Sender<RemoteDesktopEvent>>,
        probe: Option<tokio_util::sync::CancellationToken>, cx: &mut Context<Self>,
    ) -> impl std::future::Future<Output=Result<DesktopRoute,TransportError>> + Send + 'static {
        self.connect_file_route_in_tab("", host_id, route, stages, probe, cx)
    }

    fn connect_file_route_in_tab(
        &self, tab_id: &str, host_id: String,
        route: Result<Option<(netcatty_transport::SshConnectConfig, Option<Arc<SshClientConnection>>)>, TransportError>,
        stages: Option<async_channel::Sender<RemoteDesktopEvent>>,
        probe: Option<tokio_util::sync::CancellationToken>, cx: &mut Context<Self>,
    ) -> impl std::future::Future<Output=Result<DesktopRoute,TransportError>> + Send + 'static {
        let blocked = self.host_execution_error(tab_id, &host_id).or_else(|| {
            let (config, _) = route.as_ref().ok()?.as_ref()?;
            self.ssh_execution_error(config)
        });
        let route = match blocked {
            Some(reason) => Err(TransportError::Connect(reason.into())),
            None => route,
        };
        // Host tests must use the live form, including a switch from saved proxy to direct.
        let direct_proxy = if matches!(&route, Ok(None)) {
            self.direct_desktop_proxy(tab_id, &host_id)
        } else {
            Ok(None)
        };
        let store = self.workspace_controller.sessions.host_key_store();
        let (ui_tx, ui_rx) = async_channel::unbounded();
        if matches!(&route, Ok(Some(_))) {
            cx.spawn(async move |this, cx| {
                while let Ok(event) = ui_rx.recv().await {
                    if probe.as_ref().is_some_and(|token|token.is_cancelled()){break;}
                    if this
                        .update(cx, |s, cx| {
                            match event {
                                crate::runtime::sftp_runtime::SftpRuntimeEvent::StatusBanner(
                                    message,
                                ) => {
                                    crate::chrome::overlays::toast_info(message, None);
                                }
                                event => {
                                    let auth=if probe.is_some(){s.host_probe_auth.state_mut()}else{s.port_auth.state_mut()};
                                    LiveSftpController::apply_runtime_event(auth, event)
                                }
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        async move {
            let Some((cfg, reusable)) = route? else {
                if let Some(proxy) = direct_proxy? {
                    return Ok(DesktopRoute::Proxy(proxy));
                }
                return Ok(DesktopRoute::Direct);
            };
            if let Some(stages) = &stages {
                let _ = stages
                    .send(RemoteDesktopEvent::Stage(format!(
                        "SSH tunnel via {}:{}",
                        cfg.hostname, cfg.port
                    )))
                    .await;
            }
            if let Some(conn) = reusable {
                return Ok(DesktopRoute::Ssh(conn));
            }
            let (tx, rx) = async_channel::unbounded();
            tokio::spawn(
                crate::runtime::sftp_runtime::forward_ssh_challenges_with_progress(
                    rx,
                    ui_tx,
                    SftpPaneSide::Left,
                    host_id,
                    move |line| {
                        if let Some(stages) = &stages {
                            let _ = stages.try_send(RemoteDesktopEvent::Stage(line.to_owned()));
                        }
                    },
                ),
            );
            SshClientConnection::connect(&cfg, store, tx)
                .await
                .map(|c| DesktopRoute::Ssh(Arc::new(c)))
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn direct_desktops_keep_host_port_unless_explicitly_overridden() {
        use netcatty_domain::models::{
            BuiltInHostProtocol, HostProtocol as StoredProtocol, RdpConfig, VncConfig,
        };
        for (kind, protocol, default_port) in [
            (WorkTabKind::Rdp, BuiltInHostProtocol::Rdp, 3389),
            (WorkTabKind::Vnc, BuiltInHostProtocol::Vnc, 5900),
        ] {
            let mut host = Host {
                id: "custom-desktop".into(),
                hostname: "desktop.test".into(),
                protocol: Some(StoredProtocol::BuiltIn(protocol)),
                port: Some(15321),
                rdp_config: Some(RdpConfig { width: Some(800), ..Default::default() }),
                vnc_config: Some(VncConfig { enabled: Some(true), ..Default::default() }),
                ..Default::default()
            };
            let port = |host: &Host| {
                let entry = crate::runtime::vault_runtime::domain_host_to_ui(host);
                endpoint(kind, &entry, Some(host), &[], |_| None, || None).port
            };
            assert_eq!(port(&host), 15321);
            host.port = None;
            assert_eq!(port(&host), default_port);
            host.port = Some(15321);
            host.rdp_config.as_mut().unwrap().port = Some(15555);
            host.vnc_config.as_mut().unwrap().port = Some(15555);
            assert_eq!(port(&host), 15555);
        }
    }

    #[::core::prelude::v1::test]
    fn desktop_credentials_read_only_selected_identity_even_with_ssh_key() {
        let identities:Vec<Identity> = serde_json::from_value(serde_json::json!([
            {"id":"unrelated","label":"Other","username":"other","authMethod":"password","created":1},
            {"id":"selected","label":"Desk","username":"alice","authMethod":"key","created":1}
        ])).unwrap();
        let mut host = Host {
            id: "relay".into(),
            hostname: "desktop.invalid".into(),
            rdp_config: Some(netcatty_domain::models::RdpConfig {
                enabled: Some(true),
                identity_id: Some("selected".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let selected = endpoint(WorkTabKind::Rdp, &entry, Some(&host), &identities, |identity| {
            assert_eq!(identity.id, "selected");
            Some("selected-only".into())
        }, || panic!("host password is not used"));
        assert_eq!(selected.username, "alice");
        assert!(selected.password.as_deref() == Some("selected-only"));
        host.rdp_config.as_mut().unwrap().identity_id = None;
        let independent = endpoint(WorkTabKind::Rdp, &entry, Some(&host), &identities,
            |_| panic!("no identity selected"), || panic!("host password is not used"));
        assert!(independent.password.is_none());
        host.rdp_config.as_mut().unwrap().use_host_credentials = Some(true);
        let shared = endpoint(WorkTabKind::Rdp, &entry, Some(&host), &identities,
            |_| panic!("no identity selected"), || Some("host-only".into()));
        assert!(shared.password.as_deref() == Some("host-only"));
    }

    #[::core::prelude::v1::test]
    fn companion_uses_its_own_port_and_credentials() {
        use netcatty_domain::models::{
            BuiltInHostProtocol, HostProtocol as StoredProtocol, RdpConfig as StoredRdp,
        };
        let mut host = Host {
            id: "companion-fixture".into(),
            label: "test".into(),
            hostname: "bastion.test".into(),
            username: "ssh-user".into(),
            password: Some("ssh-secret".into()),
            port: Some(2223),
            protocol: Some(StoredProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
            rdp_config: Some(StoredRdp {
                enabled: Some(true),
                username: Some(r"LAB\desk".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let first = endpoint(
            WorkTabKind::Rdp,
            &entry,
            Some(&host),
            &[],
            |i| i.password.clone(),
            || host.password.clone(),
        );
        assert!(first.tunnel);
        assert_eq!(first.host, "127.0.0.1");
        assert_eq!(first.port, 3389);
        assert_eq!(first.username, "desk");
        assert_eq!(first.domain.as_deref(), Some("LAB"));
        assert!(first.password.is_none());
        let r = host.rdp_config.as_mut().unwrap();
        r.use_host_credentials = Some(true);
        r.port = Some(3390);
        r.tunnel_via_host_ssh = Some(false);
        let second = endpoint(
            WorkTabKind::Rdp,
            &entry,
            Some(&host),
            &[],
            |i| i.password.clone(),
            || host.password.clone(),
        );
        assert!(!second.tunnel);
        assert_eq!(second.port, 3390);
        assert_eq!(second.host, "bastion.test");
        assert_eq!(second.password.as_deref(), Some("ssh-secret"));
    }

    #[::core::prelude::v1::test]
    #[ignore = "requires isolated XRDP and TigerVNC services"]
    fn native_window_connects_rejects_retries_and_disconnects() {
        use netcatty_domain::models::{
            BuiltInHostProtocol, HostProtocol as StoredProtocol, RdpConfig as StoredRdp,
            RdpResolutionMode, RdpSecurityMode,
        };
        let root =
            std::env::temp_dir().join(format!("netcatty-rdp-window-{}", uuid::Uuid::new_v4()));
        let (mut test, shell, mut ui) = window(&root);
        for (protocol, env_port, fallback) in [
            (BuiltInHostProtocol::Rdp, "NETCATTY_RDP_TEST_PORT", 13389),
            (BuiltInHostProtocol::Vnc, "NETCATTY_VNC_TEST_PORT", 15900),
        ] {
            let port = std::env::var(env_port).map(|v| v.parse::<u16>().unwrap()).unwrap_or(fallback);
            let rdp = protocol == BuiltInHostProtocol::Rdp;
            let id = uuid::Uuid::new_v4().to_string();
            let tab = format!("tab-{id}");
            let host = Host {
                id: id.clone(),
                label: format!("desktop {port}"),
                hostname: "127.0.0.1".into(),
                protocol: Some(StoredProtocol::BuiltIn(protocol)),
                username: "rdpfixture".into(),
                port: Some(port),
                rdp_config: rdp.then_some(StoredRdp {
                    security_mode: Some(RdpSecurityMode::Tls),
                    resolution_mode: Some(RdpResolutionMode::Fit),
                    width: Some(800),
                    height: Some(600),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let secret = std::env::var(if rdp {
                "NETCATTY_RDP_TEST_PASSWORD"
            } else {
                "NETCATTY_VNC_TEST_PASSWORD"
            })
            .unwrap();
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&host),
                        "Lab",
                    );
                    let v = s.vault_runtime.as_mut().unwrap();
                    v.store_secret(&format!("host:password:{id}"), &secret)
                        .unwrap();
                    v.upsert_host(host).unwrap();
                    s.handle_vault_action(VaultAction::ActivateHost(id), w, cx);
                })
            });
            fn wait(
                ui: &mut VisualTestContext,
                s: &Entity<NetcattyShell>,
                id: &str,
                f: impl Fn(&crate::runtime::rdp_vnc_runtime::RemoteDesktopSnapshot) -> bool,
            ) {
                let start = std::time::Instant::now();
                loop {
                    ui.run_until_parked();
                    let snap = ui.update(|w, cx| {
                        w.render_frame(cx);
                        s.read(cx).rdp_vnc_controller.snapshot(id)
                    });
                    if snap.as_ref().is_some_and(&f) {
                        return;
                    }
                    assert!(
                        start.elapsed() < std::time::Duration::from_secs(30),
                        "desktop timeout: {:?}",
                        snap.map(|s| (s.status, s.stage, s.last_error))
                    );
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            if rdp {
                wait(&mut ui, &shell, &tab, |s| s.pending_cert.is_some());
                click(&mut ui, "rd-cert-reject");
                wait(&mut ui, &shell, &tab, |s| s.last_error.is_some());
                let rejected =
                    ui.update(|_, cx| shell.read(cx).rdp_vnc_controller.snapshot(&tab).unwrap());
                assert!(rejected
                    .connection_log
                    .contains(&"Verifying server certificate".into()));
                assert_eq!(rejected.connection_log.last(), rejected.last_error.as_ref());
                click(&mut ui, "rd-disc-reconnect-btn");
                wait(&mut ui, &shell, &tab, |s| s.pending_cert.is_some());
                click(&mut ui, "rd-cert-accept-once");
            }
            wait(&mut ui, &shell, &tab, |s| {
                s.status == SessionStatus::Connected && s.render_image.is_some()
            });
            let log = ui.update(|_, cx| {
                shell
                    .read(cx)
                    .rdp_vnc_controller
                    .snapshot(&tab)
                    .unwrap()
                    .connection_log
            });
            assert!(log
                .iter()
                .any(|line| line.contains(if rdp { "certificate" } else { "RFB" })));
            assert!(log.iter().any(|line| line == "Desktop ready"));
            ui.update(|_, cx| {
                shell.update(cx, |s, cx| {
                    s.handle_remote_desktop_action(RemoteDesktopAction::Disconnect, cx)
                })
            });
            wait(&mut ui, &shell, &tab, |s| {
                s.status == SessionStatus::Disconnected
            });
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.select_tab("vault".into(), w, cx);
                    s.select_tab(tab.clone(), w, cx);
                })
            });
            wait(&mut ui, &shell, &tab, |s| {
                s.status == SessionStatus::Disconnected
            });
        }
        test.quit();
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod rdp04_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod desktop_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod jump_proxy_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod popup_tests;
