//! Live Side Panel, Port Forwarding, System Manager, Catty AI/MCP, and Plugin Host
//! runtime controller connecting `app`'s UI panels to real `netcatty_transport` services.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use netcatty_transport::ai::{CattyAiService, ToolExecutorFn};
use netcatty_transport::plugin_host::DefaultPluginHostService;
use netcatty_transport::port_forward::SshPortForwardService;
use netcatty_transport::ssh::{HostKeyStore, InMemoryHostKeyStore};
use netcatty_transport::system_manager::{
    BridgeExecResult, ContainerImageAction, ContainerRuntime, ContainerSource,
    DefaultSystemManagerService, ExtendedProcessInfo, ExtendedSystemCapabilities, KubectlOp,
    KubectlOpOutput, RichDockerAction,
    RichKubectlPodInfo, RichListeningPortInfo, RichSystemdUnitInfo,
    RuntimeOpOutput, ServiceScope, SessionExecMeta, sources_from_capabilities,
};
use netcatty_transport::traits::{
    AiService, PluginHostService, PortForwardService, SystemManagerService, TerminalTransport,
};
use netcatty_transport::types::{
    AiModelInfo, AiStreamChunk, AiTurnRequest, DockerAction, GpuAcceleratorInfo,
    McpServerConfig, McpToolSpec, PluginManifestSummary,
    PortForwardKind, PortForwardRule, PortForwardRuntimeState, PortForwardStatus, ServerStats,
    SshConnectConfig, SystemCapabilities, SystemdAction, TransportError,
};
use parking_lot::RwLock;
use tokio_util::sync::CancellationToken;

use crate::chrome::side_panel::state::{
    DockerRuntimeKind, GpuDeviceRow,
    ListeningPortRow, ProcessRow, SystemServiceRow, TmuxSessionRow,
};
use crate::chrome::side_panel::SidePanelState;
use crate::chrome::vault::port_forwarding::{
    ForwardRuleType, PortForwardRuleItem, PortForwardingState,
};

/// Combined live snapshot of all 7 System Manager tabs fetched over real SSH / Local PTY.
#[derive(Debug, Clone, Default)]
pub struct LiveSystemSnapshot {
    pub capabilities: SystemCapabilities,
    pub extended_capabilities: ExtendedSystemCapabilities,
    pub detected_container_sources: Vec<ContainerSource>,
    pub processes: Vec<ExtendedProcessInfo>,
    pub processes_error: Option<String>,
    pub tmux_sessions: Vec<netcatty_transport::system_manager::RichTmuxSessionInfo>,
    pub tmux_version: Option<String>,
    pub tmux_error: Option<String>,
    pub gpus: Vec<GpuAcceleratorInfo>,
    pub listening_ports: Vec<RichListeningPortInfo>,
    pub ports_error: Option<String>,
    pub systemd_units: Vec<RichSystemdUnitInfo>,
    pub services_error: Option<String>,
}

/// Pending AI write-tool approval callback held while Confirm mode pauses the stream.
#[derive(Clone)]
pub struct PendingAiApproval {
    pub tool_call_id: String,
    pub tool_name: String,
    pub arguments_json: String,
    pub chat_session_id: Option<String>,
    respond: async_channel::Sender<bool>,
}

impl PendingAiApproval {
    pub fn decide(&self, allow: bool) {
        let _ = self.respond.try_send(allow);
    }
}

/// Unified runtime controller for:
/// 1. SSH Port Forwarding (`-L`, `-R`, `-D` SOCKS5) shared by Vault & Host Browser
/// 2. System Manager probes (all 8 tabs) over live `TerminalTransport` sessions
/// 3. Catty AI streaming SSE chat + safety approvals + MCP JSON-RPC bridge
/// 4. Isolated `.ncpkg` Plugin Host with per-view frame ownership
pub struct LiveSidePanelController {
    port_forward: Arc<SshPortForwardService>,
    system_manager: Arc<DefaultSystemManagerService>,
    tmux_sources: RwLock<HashMap<String, (std::sync::Weak<dyn TerminalTransport>, Arc<DefaultSystemManagerService>)>>,
    ai_service: RwLock<Option<Arc<CattyAiService>>>,
    plugin_host: Arc<DefaultPluginHostService>,
    pending_ai_approvals: RwLock<HashMap<String, PendingAiApproval>>,
    active_ai_cancel: RwLock<Option<CancellationToken>>,
    active_ai_cancels: RwLock<HashMap<String, CancellationToken>>,
}

// Only the dedicated cold-start test process registers a profile-specific store.
#[cfg(test)]
pub(crate) static TEST_PLUGIN_STORE: std::sync::OnceLock<(
    PathBuf,
    Arc<dyn netcatty_domain::SecretStore>,
)> = std::sync::OnceLock::new();

impl LiveSidePanelController {
    pub fn new(
        host_key_store: Arc<dyn HostKeyStore>,
        plugins_dir: PathBuf,
    ) -> Result<Self, TransportError> {
        use netcatty_domain::storage::Device;
        #[cfg(not(test))]
        let device = plugins_dir.parent().and_then(Device::for_profile);
        #[cfg(test)]
        let device = Some(Device::new(
            plugins_dir.clone(),
            TEST_PLUGIN_STORE
                .get()
                .filter(|(dir, _)| dir == &plugins_dir)
                .map(|(_, store)| store.clone())
                .unwrap_or_else(|| Arc::new(netcatty_domain::MemorySecretStore::default())),
        ));
        Ok(Self {
            port_forward: Arc::new(SshPortForwardService::new(host_key_store)),
            system_manager: Arc::new(DefaultSystemManagerService::new()),
            tmux_sources: RwLock::default(),
            ai_service: RwLock::default(),
            plugin_host: Arc::new(DefaultPluginHostService::new(plugins_dir).with_device(device)),
            pending_ai_approvals: RwLock::new(HashMap::new()),
            active_ai_cancel: RwLock::new(None),
            active_ai_cancels: RwLock::new(HashMap::new()),
        })
    }

    pub fn with_default_dirs() -> Result<Self, TransportError> {
        Self::with_host_keys(Arc::new(InMemoryHostKeyStore::new()))
    }
    pub fn for_settings_profile(root: Option<&std::path::Path>) -> Result<Self, TransportError> {
        Self::for_profile(Arc::new(InMemoryHostKeyStore::new()),root)
    }

    pub fn for_profile(keys: Arc<dyn HostKeyStore>, root: Option<&std::path::Path>) -> Result<Self, TransportError> {
        match root {
            Some(dir) => Self::new(keys,dir.join("plugins")),
            None => Self::with_host_keys(keys),
        }
    }
    pub fn with_host_keys(keys:Arc<dyn HostKeyStore>)->Result<Self,TransportError>{
        let plugins_dir = netcatty_domain::profile_directory::profile_directory()
            .unwrap_or_else(|| PathBuf::from("./netcatty-gpui"))
            .join("plugins");
        Self::new(keys, plugins_dir)
    }

    // -----------------------------------------------------------------------
    // 1. Port Forwarding (-L / -R / -D SOCKS5) & Host Browser Proxy Bridge
    // -----------------------------------------------------------------------

    pub fn subscribe_port_forwards(&self) -> async_channel::Receiver<PortForwardRuntimeState> {
        self.port_forward.subscribe()
    }

    pub fn port_forward_service(&self)->Arc<SshPortForwardService>{self.port_forward.clone()}

    pub async fn start_port_forward(
        &self,
        rule: &PortForwardRule,
        ssh_config: &SshConnectConfig,
    ) -> Result<PortForwardRuntimeState, TransportError> {
        self.port_forward.start(rule, ssh_config).await
    }

    pub async fn stop_port_forward(&self, rule_id: &str) -> Result<(), TransportError> {
        self.port_forward.stop(rule_id).await
    }

    pub async fn stop_all_port_forwards(&self) -> Result<(), TransportError> {
        self.port_forward.stop_all().await
    }

    pub async fn port_forward_snapshot(&self) -> Vec<PortForwardRuntimeState> {
        self.port_forward.snapshot().await
    }


    /// Start a dedicated `-D` SOCKS5 tunnel for the Host Browser side panel and sync its UI state.
    pub async fn start_host_browser_socks5(
        &self,
        rule_id: &str,
        ssh_config: &SshConnectConfig,
        side_panel: &mut SidePanelState,
    ) -> Result<u16, TransportError> {
        let rule = PortForwardRule {
            id: rule_id.to_string(),
            label: "Host Browser SOCKS5".to_string(),
            kind: PortForwardKind::Dynamic,
            bind_address: "127.0.0.1".to_string(),
            local_port: 0,
            remote_host: None,
            remote_port: None,
            auto_reconnect: true,
        };
        let state = self.start_port_forward(&rule, ssh_config).await?;
        let port = state.bound_port.unwrap_or(0);
        side_panel.browser.socks5_proxy_active = state.status == PortForwardStatus::Active;
        side_panel.browser.socks5_proxy_addr = format!("127.0.0.1:{port}");
        side_panel.browser.status_notice = Some(format!("SOCKS5 tunnel active on 127.0.0.1:{port}"));
        Ok(port)
    }

    /// Convert a Vault `PortForwardRuleItem` into a transport `PortForwardRule` without
    /// conflating `auto_start` with `auto_reconnect` (`11d2-051`).
    pub fn to_transport_rule(item: &PortForwardRuleItem) -> PortForwardRule {
        Self::to_transport_rule_with_reconnect(item, None)
    }

    /// Convert a Vault `PortForwardRuleItem` using its explicit `auto_reconnect` setting (`11d2-051`).
    pub fn to_transport_rule_with_reconnect(
        item: &PortForwardRuleItem,
        auto_reconnect: Option<bool>,
    ) -> PortForwardRule {
        let kind = match item.rule_type {
            ForwardRuleType::Local => PortForwardKind::Local,
            ForwardRuleType::Remote => PortForwardKind::Remote,
            ForwardRuleType::Dynamic => PortForwardKind::Dynamic,
        };
        let (remote_host, remote_port) = item
            .remote_target
            .as_deref()
            .and_then(|t| t.rsplit_once(':'))
            .map(|(h, p)| (Some(h.to_string()), p.parse::<u16>().ok()))
            .unwrap_or((None, None));

        PortForwardRule {
            id: item.id.clone(),
            label: item.label.clone(),
            kind,
            bind_address: item.bind_addr.clone(),
            local_port: item.local_port,
            remote_host,
            remote_port,
            auto_reconnect: auto_reconnect.unwrap_or(false),
        }
    }

    /// Resolve a rule's transport config against `PortForwardingState::rule_auto_reconnect`
    /// (`autoReconnect ?? autoStart`, matching Electron `isPortForwardingAutoReconnectEnabled`).
    pub fn to_transport_rule_for_state(
        state: &PortForwardingState,
        item: &PortForwardRuleItem,
    ) -> PortForwardRule {
        let reconnect = state
            .rule_auto_reconnect
            .get(&item.id)
            .copied()
            .unwrap_or(item.auto_start);
        Self::to_transport_rule_with_reconnect(item, Some(reconnect))
    }

    /// Project live tunnel runtime statuses back onto `PortForwardingState::rules`.
    pub fn sync_port_forwarding_ui(
        ui_state: &mut PortForwardingState,
        runtime_states: &[PortForwardRuntimeState],
    ) {
        for rule in &mut ui_state.rules {
            if let Some(rt) = runtime_states.iter().find(|s| s.rule_id == rule.id) {
                rule.active = rt.status == PortForwardStatus::Active;
                ui_state.live.insert(rt.rule_id.clone(),rt.clone());
            }
        }
    }

    // -----------------------------------------------------------------------
    // 2. System Manager Probes (All 8 Tabs over Live SSH / Local PTY)
    // -----------------------------------------------------------------------

    pub fn register_terminal_session(&self, transport: Arc<dyn TerminalTransport>) {
        let id=transport.session_id().to_string();
        let mut sources=self.tmux_sources.write();
        sources.retain(|source, _| source == &id);
        if sources.get(&id).is_none_or(|(source,_)|!source.ptr_eq(&Arc::downgrade(&transport))) {
            let service=Arc::new(DefaultSystemManagerService::new());
            service.register_session(transport.clone());
            sources.insert(id,(Arc::downgrade(&transport),service));
        }
        self.system_manager.register_session(transport);
    }

    pub fn unregister_terminal_session(&self, session_id: &str) {
        self.tmux_sources.write().remove(session_id);
        self.system_manager.unregister_session(session_id);
    }

    pub fn set_terminal_session_meta(&self, session_id: &str, meta: SessionExecMeta) {
        self.system_manager.set_session_meta(session_id, meta);
    }

    pub fn system_manager_service(&self) -> Arc<DefaultSystemManagerService> {
        self.system_manager.clone()
    }

    /// Refresh all System Manager tabs for `session_id` using real remote/local probes.
    pub async fn refresh_system_manager(
        &self,
        session_id: &str,
    ) -> Result<LiveSystemSnapshot, TransportError> {
        let ext_probe = self.system_manager.probe_capabilities_extended(session_id).await;
        let ext_caps = if ext_probe.success {
            ext_probe.data.unwrap_or_default()
        } else {
            return Err(TransportError::Io(
                ext_probe.error.unwrap_or_else(|| "Probe failed".to_string()),
            ));
        };
        let caps = ext_caps.to_legacy();

        let proc_out = self.system_manager.list_processes_extended(session_id).await;
        let (processes, processes_error) = if proc_out.success {
            (proc_out.data.unwrap_or_default(), None)
        } else {
            (Vec::new(), proc_out.error)
        };

        let (tmux_sessions, tmux_version, tmux_error) = if ext_caps.has_tmux {
            let tmux = self.tmux_source(session_id);
            let listing = tmux.list_tmux_sessions_rich(session_id).await;
            (listing.sessions, listing.tmux_version, listing.error)
        } else {
            (Vec::new(), None, None)
        };

        let detected_sources = sources_from_capabilities(Some(&ext_caps));
        let gpus = if ext_caps.has_nvidia_smi || ext_caps.has_npu_smi {
            self.system_manager
                .list_accelerators(session_id)
                .await
                .data
                .map(|snap| snap.devices.iter().map(|d| d.to_legacy()).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let (listening_ports, ports_error) =
            if ext_caps.has_ss || ext_caps.has_netstat || ext_caps.has_lsof {
                let out = self
                    .system_manager
                    .list_listening_ports_rich(session_id)
                    .await;
                if out.success {
                    (out.data.unwrap_or_default(), None)
                } else {
                    (Vec::new(), out.error.or(out.error_code))
                }
            } else {
                (Vec::new(), None)
            };

        let (systemd_units, services_error) = if ext_caps.has_systemctl {
            let out = self.system_manager.list_services_rich(session_id).await;
            if out.success {
                (out.data.unwrap_or_default(), None)
            } else {
                (Vec::new(), out.error)
            }
        } else {
            (Vec::new(), None)
        };

        Ok(LiveSystemSnapshot {
            capabilities: caps,
            extended_capabilities: ext_caps,
            detected_container_sources: detected_sources,
            processes,
            processes_error,
            tmux_sessions,
            tmux_version,
            tmux_error,
            gpus,
            listening_ports,
            ports_error,
            systemd_units,
            services_error,
        })
    }

    pub async fn load_kube_scope_and_pods(
        &self,
        session_id: &str,
        preferred_context: Option<&str>,
        preferred_namespace: Option<&str>,
        reload: CancellationToken,
    ) -> (
        Vec<String>,
        Option<String>,
        Vec<String>,
        Option<String>,
        Vec<RichKubectlPodInfo>,
        Option<String>,
        Option<String>,
    ) {
        let ctx_out = self
            .system_manager
            .kubectl_run(session_id, KubectlOp::Contexts)
            .await;
        if !ctx_out.success {
            return (
                Vec::new(),
                preferred_context.map(str::to_owned),
                Vec::new(),
                preferred_namespace.map(str::to_owned),
                Vec::new(),
                ctx_out.error.or(ctx_out.error_code),
                None,
            );
        }
        let Some(ctx_res) = ctx_out.contexts else {
            return (Vec::new(), None, Vec::new(), None, Vec::new(), None, None);
        };
        let context_names: Vec<String> = ctx_res.contexts.iter().map(|c| c.name.clone()).collect();
        let active_ctx = preferred_context
            .filter(|name| context_names.iter().any(|c| c == name))
            .map(ToString::to_string)
            .or_else(|| {
                (!ctx_res.current.is_empty()
                    && context_names.iter().any(|c| c == &ctx_res.current))
                .then(|| ctx_res.current.clone())
            })
            .or_else(|| context_names.first().cloned());

        let Some(ctx_name) = active_ctx else {
            return (context_names, None, Vec::new(), None, Vec::new(), None, None);
        };
        let preferred_namespace =
            preferred_namespace.filter(|_| preferred_context == Some(ctx_name.as_str()));

        let ctx_default_ns = ctx_res
            .contexts
            .iter()
            .find(|c| c.name == ctx_name)
            .map(|c| c.namespace.clone())
            .filter(|ns| !ns.is_empty())
            .unwrap_or_else(|| "default".to_string());

        if reload.is_cancelled() {
            return Default::default();
        }
        let ns_out = self
            .system_manager
            .kubectl_run(
                session_id,
                KubectlOp::Namespaces {
                    context: ctx_name.clone(),
                },
            )
            .await;
        let namespaces = if ns_out.success {
            ns_out.namespaces.unwrap_or_default()
        } else if netcatty_transport::system_manager::is_kubectl_forbidden_error(
            ns_out.error.as_deref().unwrap_or_default(),
        ) {
            vec![preferred_namespace.unwrap_or(&ctx_default_ns).to_owned()]
        } else {
            return (
                context_names,
                Some(ctx_name),
                Vec::new(),
                preferred_namespace.map(str::to_owned),
                Vec::new(),
                ns_out.error.or(ns_out.error_code),
                None,
            );
        };

        let active_ns = preferred_namespace
            .filter(|ns| namespaces.iter().any(|n| n == ns))
            .map(ToString::to_string)
            .or_else(|| {
                namespaces
                    .iter()
                    .find(|n| n.as_str() == ctx_default_ns)
                    .cloned()
            })
            .or_else(|| namespaces.iter().find(|n| *n == "default").cloned())
            .or_else(|| namespaces.first().cloned());

        let Some(ns_name) = active_ns else {
            return (
                context_names,
                Some(ctx_name),
                namespaces,
                None,
                Vec::new(),
                None,
                None,
            );
        };

        if reload.is_cancelled() {
            return Default::default();
        }
        let pods_out = self
            .system_manager
            .kubectl_run(
                session_id,
                KubectlOp::Pods {
                    context: ctx_name.clone(),
                    namespace: ns_name.clone(),
                },
            )
            .await;
        let (pods, pod_error) = if pods_out.success {
            (pods_out.pods.unwrap_or_default(), None)
        } else {
            (Vec::new(), pods_out.error.or(pods_out.error_code))
        };

        (
            context_names,
            Some(ctx_name),
            namespaces,
            Some(ns_name),
            pods,
            None,
            pod_error,
        )
    }

    pub async fn signal_process_extended(
        &self,
        session_id: &str,
        pid: u32,
        signal: Option<&str>,
        nice: Option<i32>,
    ) -> BridgeExecResult {
        self.system_manager
            .signal_process_extended(session_id, pid, signal, nice)
            .await
    }

    pub async fn service_action_with_scope(
        &self,
        session_id: &str,
        unit: &str,
        action: SystemdAction,
        scope: ServiceScope,
    ) -> RuntimeOpOutput<()> {
        self.system_manager
            .service_action_with_scope(session_id, unit, action, scope)
            .await
    }

    pub async fn inspect_container_summary(
        &self,
        session_id: &str,
        container_id: &str,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<serde_json::Value> {
        self.system_manager
            .inspect_container_summary(session_id, container_id, runtime)
            .await
    }

    pub async fn inspect_image_summary(
        &self,
        session_id: &str,
        image_id: &str,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<serde_json::Value> {
        self.system_manager
            .inspect_image_summary(session_id, image_id, runtime)
            .await
    }

    pub async fn container_action_rich(
        &self,
        session_id: &str,
        container_id: &str,
        action: RichDockerAction,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<()> {
        self.system_manager
            .container_action_rich(session_id, container_id, action, runtime)
            .await
    }

    pub async fn image_action(
        &self,
        session_id: &str,
        action: ContainerImageAction,
        runtime: ContainerRuntime,
    ) -> RuntimeOpOutput<String> {
        self.system_manager
            .image_action(session_id, action, runtime)
            .await
    }

    pub async fn kubectl_run(&self, session_id: &str, op: KubectlOp) -> KubectlOpOutput {
        self.system_manager.kubectl_run(session_id, op).await
    }

    pub async fn signal_process(
        &self,
        session_id: &str,
        pid: u32,
        signal: i32,
    ) -> Result<(), TransportError> {
        self.system_manager
            .signal_process(session_id, pid, signal)
            .await
    }

    pub fn sync_tmux_list(manager: &mut crate::chrome::side_panel::state::SystemManagerPanelState,
        sessions: &[netcatty_transport::system_manager::RichTmuxSessionInfo], version: Option<String>, error: Option<String>) {
        manager.tmux_version = version;
        manager.tmux_error = error;
        if let Some(name)=manager.tmux_prompt.as_ref().and_then(|p|p.session()){
            let prior=manager.tmux_sessions.iter().find(|row|row.name==name);
            if !sessions.iter().any(|s|s.name==name && prior.is_some_and(|p|p.created==s.created.to_string())){
                manager.tmux_prompt=None;
            }
        }
        manager.tmux_sessions = sessions.iter().map(|t| TmuxSessionRow {
            name: t.name.clone(), windows: t.windows, attached: t.attached,
            created: t.created.to_string(), activity: t.activity.clone(),
        }).collect();
        manager.expanded_tmux.retain(|name|manager.tmux_sessions.iter().any(|s|&s.name==name)
            && manager.tmux_details.get(name).is_none_or(|record|manager.tmux_sessions.iter().any(|s| &s.name==name && s.created==record.summary.created)));
        manager.tmux_details.retain(|name,record|manager.tmux_sessions.iter().any(|s| &s.name==name && s.created==record.summary.created));
    }

    pub fn tmux_source(&self, sid:&str)->Arc<DefaultSystemManagerService>{
        self.tmux_sources.read().get(sid).map(|(_,service)|service.clone()).unwrap_or_else(||self.system_manager.clone())
    }
    pub async fn tmux_details(
        service: Arc<DefaultSystemManagerService>, sid: &str, name: &str, reported: u32, messages: crate::chrome::i18n::Messages,
    ) -> Result<(Vec<netcatty_transport::system_manager::TmuxWindowInfo>, Vec<String>), String> {
        let (windows, clients) = tokio::join!(service.list_tmux_windows(sid, name),
            service.list_tmux_clients(sid, Some(name)));
        if !windows.success || (windows.windows.is_empty() && reported > 0) {
            let mut detail = vec![windows.error.unwrap_or_else(||if windows.success {
                messages.format("systemManager.tmux.windowsMismatch",&[("count",&reported.to_string())])
            } else {messages.text("systemManager.errors.loadTmuxWindows").to_owned()})];
            if let Some(debug) = windows.debug {
                if !debug.last_output.is_empty() { detail.push(debug.last_output); }
                if let Some(command) = debug.tried.last() { detail.push(messages.format("systemManager.tmux.lastCommand",&[("command",command)])); }
            }
            return Err(detail.join(" · "));
        }
        if !clients.success { return Err(clients.error.unwrap_or_else(||messages.text("systemManager.errors.loadTmuxClients").into())); }
        Ok((windows.windows, clients.data.unwrap_or_default().into_iter().map(|c| if c.tty.is_empty(){c.name}else{c.tty}).collect()))
    }

    pub async fn docker_action(
        &self,
        session_id: &str,
        container_id: &str,
        action: DockerAction,
    ) -> Result<(), TransportError> {
        self.system_manager
            .docker_action(session_id, container_id, action)
            .await
    }

    pub async fn systemd_action(
        &self,
        session_id: &str,
        unit: &str,
        action: SystemdAction,
    ) -> Result<(), TransportError> {
        self.system_manager
            .systemd_action(session_id, unit, action)
            .await
    }

    /// Project ALL 7 official System Manager tabs (plus Kubernetes pods under Docker runtime)
    /// from a live probe snapshot into `SidePanelState::system`.
    pub fn sync_overview_to_side_panel(
        side_panel: &mut SidePanelState,
        hostname: &str,
        snapshot: &LiveSystemSnapshot,
    ) {
        side_panel.system.loaded = true;
        side_panel.system.loading = false;
        side_panel.system.error = None;
        side_panel.system.capabilities = Some(snapshot.extended_capabilities.clone());
        side_panel.system.detected_container_sources = snapshot
            .detected_container_sources
            .iter()
            .copied()
            .map(DockerRuntimeKind::from_container_source)
            .collect();
        side_panel.system.overview.hostname = hostname.to_string();
        side_panel.system.overview.os_label = snapshot
            .capabilities
            .distro
            .clone()
            .unwrap_or_else(|| snapshot.capabilities.os.clone());
        side_panel.system.processes_error = snapshot.processes_error.clone();
        if snapshot.processes_error.is_none() {
            side_panel.system.processes = snapshot
                .processes
                .iter()
                .map(|p| ProcessRow {
                    pid: p.pid,
                    ppid: p.ppid,
                    user: p.user.clone(),
                    name: p.command.clone(),
                    cpu_pct: p.cpu_percent,
                    mem_pct: p.mem_percent,
                    mem_mb: (p.rss_kb / 1024) as u32,
                    rss_kb: p.rss_kb,
                    vsz_kb: p.vsz_kb,
                    elapsed: p.elapsed.clone(),
                    state: p.stat.clone(),
                })
                .collect();
        }
        Self::sync_tmux_list(
            &mut side_panel.system,
            &snapshot.tmux_sessions,
            snapshot.tmux_version.clone(),
            snapshot.tmux_error.clone(),
        );
        side_panel.system.gpu_devices = snapshot
            .gpus
            .iter()
            .map(|g| GpuDeviceRow {
                index: g.index as u8,
                name: g.name.clone(),
                util_pct: g.utilization_percent.unwrap_or(0.0).clamp(0.0, 100.0) as u8,
                vram_used_mb: g.memory_used_mb.unwrap_or(0) as u32,
                vram_total_mb: g.memory_total_mb.unwrap_or(0) as u32,
                temp_c: g.temperature_c.unwrap_or(0.0).clamp(0.0, 150.0) as u8,
                power_w: g.power_draw_w.unwrap_or(0.0).clamp(0.0, 1000.0) as u16,
            })
            .collect();
        side_panel.system.ports_error = snapshot.ports_error.clone();
        side_panel.system.listening_ports = snapshot
            .listening_ports
            .iter()
            .map(|p| ListeningPortRow {
                proto: p.protocol.clone(),
                bind_addr: p.address.clone(),
                port: p.port,
                process: p.process_name.clone(),
                pid: p.pid.unwrap_or(0),
                forwarded: false,
            })
            .collect();
        side_panel.system.services_error = snapshot.services_error.clone();
        side_panel.system.services = snapshot
            .systemd_units
            .iter()
            .map(|u| SystemServiceRow {
                unit: u.name.clone(),
                description: u.description.clone(),
                active_state: u.active_state.clone(),
                sub_state: u.sub_state.clone(),
                scope: u.scope,
                active: u.active_state.eq_ignore_ascii_case("active"),
                enabled: u.load_state.eq_ignore_ascii_case("loaded"),
            })
            .collect();
    }

    /// Update Overview telemetry and live sparkline history from a real `ServerStats` sample.
    #[allow(dead_code)]
    pub fn sync_server_stats_to_side_panel(
        side_panel: &mut SidePanelState,
        hostname: &str,
        stats: &ServerStats,
    ) {
        side_panel.system.loaded = true;
        side_panel.system.loading = false;
        side_panel.system.error = None;
        if !hostname.is_empty() {
            side_panel.system.overview.hostname = hostname.to_string();
        }
        let gib = 1024.0 * 1024.0 * 1024.0;
        let mem_used_gb = stats.mem_used_bytes as f32 / gib;
        let mem_total_gb = stats.mem_total_bytes as f32 / gib;
        let mem_pct = if stats.mem_total_bytes > 0 {
            (stats.mem_used_bytes as f64 / stats.mem_total_bytes as f64 * 100.0) as f32
        } else {
            0.0
        };
        let disk_pct = if stats.disk_total_bytes > 0 {
            (stats.disk_used_bytes as f64 / stats.disk_total_bytes as f64 * 100.0) as f32
        } else {
            0.0
        };
        let rx_mbps = (stats.net_rx_bytes_per_sec as f32 * 8.0) / 1_000_000.0;
        let tx_mbps = (stats.net_tx_bytes_per_sec as f32 * 8.0) / 1_000_000.0;

        side_panel.system.overview.cpu_pct = stats.cpu_percent;
        side_panel.system.overview.mem_used_gb = mem_used_gb;
        side_panel.system.overview.mem_total_gb = mem_total_gb;
        side_panel.system.overview.disk_pct = disk_pct;
        side_panel.system.overview.net_rx_mbps = rx_mbps;
        side_panel.system.overview.net_tx_mbps = tx_mbps;
        side_panel.system.overview.load_avg = format!(
            "{:.2} {:.2} {:.2}",
            stats.load_avg[0], stats.load_avg[1], stats.load_avg[2]
        );
        if stats.uptime_secs > 0 {
            let days = stats.uptime_secs / 86_400;
            let hours = (stats.uptime_secs % 86_400) / 3_600;
            let mins = (stats.uptime_secs % 3_600) / 60;
            side_panel.system.overview.uptime = if days > 0 {
                format!("{days}d {hours}h {mins}m")
            } else {
                format!("{hours}h {mins}m")
            };
        }

        let push = |hist: &mut Vec<f32>, val: f32| {
            hist.push(val);
            if hist.len() > 20 {
                hist.remove(0);
            }
        };
        push(&mut side_panel.system.cpu_history, stats.cpu_percent);
        push(&mut side_panel.system.mem_history, mem_pct);
        push(&mut side_panel.system.disk_history, disk_pct);
        push(&mut side_panel.system.net_history, rx_mbps + tx_mbps);
    }

    #[allow(dead_code)]
    pub fn set_system_loading(side_panel: &mut SidePanelState, loading: bool) {
        side_panel.system.loading = loading;
        if loading {
            side_panel.system.error = None;
        }
    }

    #[allow(dead_code)]
    pub fn set_system_error(side_panel: &mut SidePanelState, err: impl Into<String>) {
        side_panel.system.loading = false;
        side_panel.system.error = Some(err.into());
    }

    // -----------------------------------------------------------------------
    // 3. Catty AI Streaming SSE + Safety Approvals + MCP Bridge -> `ai_turns.rs`
    // -----------------------------------------------------------------------

    // -----------------------------------------------------------------------
    // 4. Isolated `.ncpkg` Plugin Host & Host-Rendered GPUI UI Tree
    // -----------------------------------------------------------------------

    pub fn plugin_host_service(&self) -> Arc<DefaultPluginHostService> {
        self.plugin_host.clone()
    }

    pub async fn list_plugins(&self) -> Result<Vec<PluginManifestSummary>, TransportError> {
        self.plugin_host.list_installed().await
    }

    pub async fn install_plugin(
        &self,
        ncpkg_path: &Path,
    ) -> Result<PluginManifestSummary, TransportError> {
        self.plugin_host.install_ncpkg(ncpkg_path).await
    }

    pub async fn install_official_package(&self,path:&Path) -> Result<PluginManifestSummary,TransportError>{
        self.plugin_host.install_official_package(path).await
    }

    pub async fn set_plugin_enabled(
        &self,
        plugin_id: &str,
        enabled: bool,
    ) -> Result<(), TransportError> {
        self.plugin_host.set_enabled(plugin_id, enabled).await
    }

    pub async fn uninstall_plugin(&self, plugin_id: &str) -> Result<(), TransportError> {
        self.remove_plugin_package(plugin_id,false).await
    }
    pub async fn remove_plugin_package(&self, plugin_id:&str, clear_private:bool) -> Result<(),TransportError>{
        self.plugin_host.uninstall_package(plugin_id, clear_private).await
    }

    pub async fn invoke_plugin_rpc(
        &self,
        plugin_id: &str,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, TransportError> {
        self.plugin_host.invoke_rpc(plugin_id, method, params).await
    }

}

#[path = "sidepanel_runtime/ai_turns.rs"]
mod ai_turns;

#[cfg(test)]
#[path = "sidepanel_runtime/sidepanel_runtime_tests.rs"]
mod sidepanel_runtime_tests;
