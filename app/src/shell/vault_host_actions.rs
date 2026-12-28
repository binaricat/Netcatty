#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
mod capture_tests;
use super::*;

impl NetcattyShell {
    pub(super) fn connect_sftp_host_tab_with_source(
        &mut self,
        side: SftpPaneSide,
        host: HostEntry,
        source_session_id: Option<String>,
        prior_disconnect: Option<Arc<dyn netcatty_transport::SftpSession>>,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::sftp::SftpConnectionStatus;
        let fs_key = self.sftp_picker_endpoint_key(&host, source_session_id.is_some());
        let resolved = self.resolved_session_host("", &host.id);
        let tab_id = self.sftp_state.pane(side).active_tab_id.clone();
        let req_id = uuid::Uuid::new_v4();
        let cancel = tokio_util::sync::CancellationToken::new();
        let resume = {
            let Some(tab) = self.sftp_state.pane_mut(side).active_tab_mut() else {
                if let Some(old) = prior_disconnect {
                    TokioRuntime::handle(cx).spawn(async move {
                        let _ = old.close().await;
                    });
                }
                return;
            };
            if let Some(prev_cancel) = tab.connect_cancel.take() {
                prev_cancel.cancel();
            }
            tab.restore_directory();
            let resume = (tab.fs_key == fs_key && (tab.connection_status == SftpConnectionStatus::Connected
                || tab.browse_source.as_ref().is_some_and(|source| source.key == fs_key)))
                .then(|| tab.current_path.clone());
            if tab.browse_source.is_none() || tab.fs_key != fs_key {
                tab.encoding = crate::chrome::sftp::SftpEncoding::from_host(resolved.as_ref().and_then(|h| h.sftp_encoding));
            }
            if tab.fs_key != fs_key {
                tab.text_encoding = "UTF-8";
                tab.browse_source = None;
            }
            tab.fs_key = fs_key.clone();
            tab.connection_status = SftpConnectionStatus::Connecting;
            tab.loading = true;
            tab.error = None;
            tab.connect_cancel = Some(cancel.clone());
            tab.clipboard_connection = req_id;
            tab.connect_request = Some(req_id);
            tab.connection_logs.clear();
            tab.show_error_logs = false;
            tab.source_session_id = source_session_id.clone();
            resume
        };
        self.sftp_state.sync_connection_challenges();
        let encoding = self.sftp_state.pane(side).active_tab()
            .map(|t| t.encoding).unwrap_or(crate::chrome::sftp::SftpEncoding::Auto);
        let Some((ssh_cfg, existing_ssh, dedicated_login)) = self.sftp_ssh_source_for_session(
            &host,
            "",
            source_session_id.as_deref(),
            cx,
        ) else {
            if let Some(old) = prior_disconnect {
                TokioRuntime::handle(cx).spawn(async move {
                    let _ = old.close().await;
                });
            }
            let message = if let Some(reason) = self.host_execution_error("", &host.id)
                .or_else(|| source_session_id.as_deref().and_then(|id| self.session_execution_error(id, cx)))
            {
                reason.to_owned()
            } else if source_session_id.is_some() {
                "The requested terminal connection is no longer available".to_string()
            } else {
                "Could not resolve the SSH connection or its jump hosts.".to_string()
            };
            if let Some(tab) = self.sftp_state.pane_mut(side).active_tab_mut() {
                tab.reconnecting = false;
                tab.connection_status = SftpConnectionStatus::Failed;
                tab.loading = false;
                tab.error = Some(message.clone());
                tab.connect_cancel = None;
                tab.connect_request = None;
            }
            self.sftp_state.status_banner = Some(message);
            cx.notify();
            return;
        };
        let open_opts = Self::sftp_open_options(
            resolved.as_ref(),
            crate::runtime::sftp_runtime::map_ui_encoding(encoding),
            &ssh_cfg,
        );
        let source = Arc::new(crate::chrome::sftp::state::SftpBrowseSource {
            key: fs_key.clone(),
            config: ssh_cfg,
            options: open_opts,
            lifetime: cancel.clone(),
        });
        let ctrl = Arc::clone(&self.sftp_controller);
        let tokio = TokioRuntime::handle(cx);
        let fk_task = fs_key.clone();
        self.sftp_state.status_banner = Some(format!("Connecting SFTP to {}...", host.label));
        cx.spawn(async move |this, cx| {
            let dial = source.clone();
            let progress = crate::runtime::sftp_runtime::ConnectionLog::default();
            let progress_task = progress.clone();
            let res = tokio
                .spawn(async move {
                    if let Some(old) = prior_disconnect {
                        let _ = old.close().await;
                    }
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => Err(netcatty_transport::TransportError::Cancelled),
                        outcome = async {
                            let home = ctrl.connect_ssh_host_preferring(
                                side, &fk_task, &dial.config, dial.options.clone(), existing_ssh, dedicated_login, progress_task, Some(req_id),
                            ).await?;
                            let start = resume.clone().unwrap_or_else(|| home.clone());
                            let (path, entries, new_home) = ctrl.list_initial_directory(
                                &fk_task, ctrl.session(&fk_task)?, start, home.clone(), &dial.config.username,
                            ).await?;
                            let home = if new_home { path.clone() } else { home };
                            Ok::<_, netcatty_transport::TransportError>((home, path, resume.is_some(), entries))
                        } => outcome,
                    }
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                let result = res.map_err(|e| e.to_string()).and_then(|r| {
                    r.map_err(|e| match e {
                        netcatty_transport::TransportError::Connect(message) => message,
                        netcatty_transport::TransportError::Auth(message)
                            if message == netcatty_transport::AUTH_ALL_METHODS_FAILED =>
                        {
                            message
                        }
                        other => other.to_string(),
                    })
                });
                let Some(tab) = shell.sftp_state.request_tab_mut(side, &tab_id)
                    .filter(|t| t.fs_key == fs_key && t.connect_request == Some(req_id))
                else {
                    shell.disconnect_orphaned_sftp_session(&fs_key, cx);
                    return;
                };
                tab.loading = false;
                tab.connect_cancel = None;
                tab.connect_request = None;
                match result {
                    Ok((home, path, resumed, entries)) => {
                        tab.browse_source = Some(source);
                        tab.confirm_connection_directory(home, &path, resumed);
                        tab.connection_status = SftpConnectionStatus::Connected;
                        tab.error = None;
                        tab.connection_logs.clear();
                        shell.sftp_state.set_directory_entries(&fs_key, &path, entries);
                        shell.sftp_state.status_banner = Some(format!("Connected SFTP: {}", host.label));
                    }
                    Err(error) => {
                        tab.reconnecting = false;
                        tab.connection_status = SftpConnectionStatus::Failed;
                        tab.error = Some(error.clone());
                        tab.connection_logs = progress.lock().clone();
                        tab.show_error_logs = true;
                        shell.sftp_state.status_banner = Some(format!("SFTP connect failed ({}): {error}", host.label));
                    }
                }
                shell.sftp_state.sync_connection_challenges();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn expand_group_for_host(&mut self, host_id: &str) {
        if let Some(group_path) = group_path_for_host(&self.groups, host_id) {
            self.vault_tree_expanded_paths.extend(netcatty_domain::host_tree::ancestor_group_paths(group_path));
        }
    }

    pub(super) fn toggle_group(&mut self, path: String, _window: &mut Window, cx: &mut Context<Self>) {
        self.update_saved_tree_expansion(|expanded|{if !expanded.remove(&path){expanded.insert(path);}});
        cx.notify();
    }

    pub(super) fn select_host(&mut self, host_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_vault_host(host_id, window, cx);
    }

    pub(super) fn find_host_with_group(&self, host_id: &str) -> Option<(&HostEntry, Option<&str>)> {
        for group in &self.groups {
            if let Some(h) = group.hosts.iter().find(|h| h.id == host_id) {
                return Some((h, Some(group.path.as_str())));
            }
        }
        self.ungrouped_hosts
            .iter()
            .find(|h| h.id == host_id)
            .map(|h| (h, None))
    }

    pub(super) fn all_tags(&self) -> Vec<String> {
        let mut tags = HashSet::new();
        for host in self
            .groups
            .iter()
            .flat_map(|g| g.hosts.iter())
            .chain(self.ungrouped_hosts.iter())
        {
            for tag in &host.tags {
                tags.insert(tag);
            }
        }
        // useVaultHostCollections sorts strings by UTF-16 code units (Array.sort).
        let mut tags: Vec<_> = tags.into_iter().collect();
        tags.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        tags.into_iter().cloned().collect()
    }

    pub(super) fn live_session_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.is_connected()).count()
    }

    pub(super) fn open_new_host_aside(
        &mut self,
        protocol: HostProtocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_new_host_for_group(protocol, None, window, cx);
    }

    pub(super) fn open_new_host_for_group(
        &mut self,
        protocol: HostProtocol,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_host_editor_surface(cx);
        self.vault_dropdown = None;
        self.open_vault_aside(VaultAsideKind::Host, cx);
        self.aside_editing_host_id = None;
        self.aside_protocol = protocol;
        // Resolve the context menu target before seeding any editable fields.
        // Applying it later would pin "root" and 22 over inherited values.
        self.aside_group = target.filter(|path| !path.is_empty())
            .or_else(|| if self.work_editor_active { None } else { self.vault_selected_group_path.clone() })
            .unwrap_or_default();

        let group = self.host_protocol_group();
        let inherited_port = match protocol {
            HostProtocol::Rdp => group.rdp_config.as_ref().and_then(|r| r.port),
            HostProtocol::Vnc => group.vnc_config.as_ref().and_then(|v| v.port),
            _ => group.port,
        };
        let default_port = if inherited_port.is_none() && protocol.default_port() > 0 {
            protocol.default_port().to_string()
        } else {
            String::new()
        };
        self.aside_label_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.aside_hostname_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.aside_port_input
            .update(cx, |s, cx| s.set_value(default_port, window, cx));
        // Group values are previews, not host-level overrides. Standalone
        // desktops must not silently submit the SSH username "root".
        let default_username = if protocol.is_remote_desktop()
            || group.username.as_deref().is_some_and(|u| !u.is_empty()) {
            ""
        } else {
            "root"
        };
        self.aside_username_input
            .update(cx, |s, cx| s.set_value(default_username, window, cx));
        self.aside_password_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.aside_domain_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let known_hosts = self.all_host_labels();
        HostAsideInteractiveState::reset_for_host(Vec::new(), None, known_hosts, window, cx);
        self.hydrate_host_form(None,window,cx);
        cx.notify();
    }

    pub(super) fn edit_host_from_overlay(&mut self, host_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_host_with_group(host_id).is_none() {
            return;
        }
        if !self.is_work_surface(&self.active_tab_id) {
            self.select_tab(VAULT_TAB_ID.into(), window, cx);
            let prev = self.vault_nav_section;
            if prev != VaultNavSection::Hosts {
                self.close_vault_subpage_transient_state(prev, cx);
                self.vault_nav_section = VaultNavSection::Hosts;
            }
        }
        self.open_edit_host_aside(host_id, window, cx);
    }

    pub(super) fn open_edit_host_aside(
        &mut self,
        host_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_host_editor_surface(cx);
        let Some((host, group_path)) = self.find_host_with_group(host_id) else {
            return;
        };
        let host = host.clone();
        let group_str = self.vault_runtime.as_ref()
            .and_then(|v| v.find_domain_host(host_id))
            .and_then(|h| h.group.clone())
            .unwrap_or_else(|| group_path.unwrap_or("").to_owned());

        if matches!(host.protocol,HostProtocol::Local|HostProtocol::Serial){
            if let Some(stored)=self.vault_runtime.as_ref().and_then(|v|v.find_domain_host(host_id)).cloned(){
                self.open_device_form(&stored,window,cx);
                if self.work_editor_active {self.work_editor_opened = Some(stored);}
                return;
            }
        }
        self.vault_dropdown = None;
        self.open_vault_aside(VaultAsideKind::Host, cx);
        self.aside_editing_host_id = Some(host.id.clone());
        self.aside_protocol = host.protocol;
        self.aside_group = group_str;

        let port_str = if host.port > 0 {
            host.port.to_string()
        } else {
            String::new()
        };
        self.aside_label_input
            .update(cx, |s, cx| s.set_value(host.label, window, cx));
        self.aside_hostname_input
            .update(cx, |s, cx| s.set_value(host.hostname, window, cx));
        self.aside_port_input
            .update(cx, |s, cx| s.set_value(port_str, window, cx));
        self.aside_username_input
            .update(cx, |s, cx| s.set_value(host.username, window, cx));
        self.aside_password_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let host_tags = host.tags.clone();
        self.aside_domain_input.update(cx, |s, cx| {
            s.set_value(host.domain.unwrap_or_default(), window, cx)
        });
        let known_hosts = self.all_host_labels();
        HostAsideInteractiveState::reset_for_host(host_tags, None, known_hosts, window, cx);
        let saved = self.vault_runtime.as_ref().and_then(|v| v.find_domain_host(host_id));
        let mut saved=saved.cloned();
        if self.work_editor_active {self.work_editor_opened = saved.clone();}
        // Shared passwords stay in the original sealed slots. Viewing an
        // editor or changing a label is not consent to open the Keychain.
        if self.vault_runtime.as_ref().is_some_and(|v| v.shares_desktop())
            || saved.as_ref().is_some_and(|h|netcatty_domain::plugin_connection::provider_id(h.protocol.as_ref()).is_some()) {
            self.aside_password_input.update(cx, |s,cx|s.set_value("",window,cx));
            self.hydrate_host_form(saved.as_ref(),window,cx);
            cx.notify();
            return;
        }
        if let Some(h)=&mut saved{
            if let Some(v)=self.vault_runtime.as_ref(){match v.host_telnet_password(h){Ok(value)=>h.telnet_password=value,Err(e)=>{self.set_vault_aside(None);toast_error(e.to_string(),None);return;}}}
            if let Some(proxy)=h.proxy_config.as_mut(){
                match self.vault_runtime.as_ref().unwrap().host_proxy_password(&h.id,proxy){
                    Ok(pass)=>proxy.password=pass,
                    Err(e)=>{self.set_vault_aside(None);crate::chrome::overlays::ToastHub::global().push(crate::chrome::overlays::ToastKind::Error,e.to_string(),None,None,None,None);return;}
                }
            }
        }
        let secret=match self.vault_runtime.as_ref().map(|v|v.load_secret(&format!("host:password:{host_id}"))).transpose(){
            Ok(value)=>value.flatten().or_else(||saved.as_ref().and_then(|h|h.password.clone())).unwrap_or_default(),
            Err(e)=>{self.set_vault_aside(None);crate::chrome::overlays::ToastHub::global().push(crate::chrome::overlays::ToastKind::Error,e.to_string(),None,None,None,None);return;}
        };
        self.aside_password_input.update(cx,|input,cx|input.set_value(secret,window,cx));
        self.hydrate_host_form(saved.as_ref(),window,cx);
        cx.notify();
    }

    pub(super) fn all_host_labels(&self) -> Vec<String> {
        let mut labels = Vec::new();
        for g in &self.groups {
            for h in &g.hosts {
                labels.push(h.label.clone());
            }
        }
        for h in &self.ungrouped_hosts {
            labels.push(h.label.clone());
        }
        labels
    }

    pub(super) fn run_host_aside_connection_test(&mut self, cx: &mut Context<Self>) {
        self.run_host_connection_probe(self.aside_protocol, cx);
    }
    pub(super) fn run_host_connection_probe(&mut self, protocol: HostProtocol, cx: &mut Context<Self>) {
        let host = match self.connection_test_host(cx) {
            Ok(host) => host,
            Err(error) => { toast_error(error, None); return; }
        };
        let source = Rc::new(host_probe::ProbeSource { host, work_surface: self.work_editor_active });
        self.launch_host_probe(source, protocol, cx);
    }
    pub(super) fn launch_host_probe(&mut self, source: Rc<host_probe::ProbeSource>, protocol: HostProtocol, cx: &mut Context<Self>) {
        self.cancel_host_probe();
        let host = &source.host;
        let mut entry = crate::runtime::vault_runtime::domain_host_to_ui(host);
        let draft_key=format!("connection-test-{}",uuid::Uuid::new_v4());
        self.transient_hosts.insert(draft_key.clone(),host.clone());
        if let Some(reason) = self.host_execution_error(&draft_key, &entry.id) {
            self.transient_hosts.remove(&draft_key);
            toast_error(reason, None);
            return;
        }
        if matches!(protocol, HostProtocol::Rdp | HostProtocol::Vnc) {
            self.run_desktop_host_probe(&draft_key, &entry, source, protocol, cx);
            self.transient_hosts.remove(&draft_key);
            return;
        }
        entry.protocol=HostProtocol::Ssh;
        let Some(effective) = self.resolved_session_host(&draft_key, &entry.id) else {
            self.transient_hosts.remove(&draft_key);
            return;
        };
        let password = self.resolved_login_password(&effective, None);
        let spec = self.terminal_launch_for_host(&draft_key, &entry, password);
        self.transient_hosts.remove(&draft_key);
        let Some(TerminalLaunchSpec::Ssh(mut cfg))=spec else{return;};
        host_probe::prepare_ssh_test_target(&mut cfg);
        self.start_ssh_host_probe(effective,cfg,source,cx);
    }
    pub(super) fn start_ssh_host_probe(&mut self,effective:netcatty_domain::models::Host,cfg:netcatty_transport::types::SshConnectConfig,source:Rc<host_probe::ProbeSource>,cx:&mut Context<Self>){
        self.host_probe = Some(host_probe::HostProbe::new(&effective, &cfg, source));
        let cancel=tokio_util::sync::CancellationToken::new();
        self.host_probe_cancel=Some(cancel.clone());
        self.schedule_probe_deadline(cancel.clone(), cx);
        let events_cancel=cancel.clone();
        let session_cancel=cancel.clone();
        let hks = self.workspace_controller.sessions.host_key_store();
        let tokio = TokioRuntime::handle(cx);
        let (tx,rx)=async_channel::unbounded();
        let (ui_tx,ui_rx)=async_channel::unbounded();
        let (challenge_tx, challenge_rx) = async_channel::unbounded();
        let progress_cancel = cancel.clone();
        tokio.spawn(crate::runtime::sftp_runtime::forward_ssh_challenges(
            challenge_rx, ui_tx, SftpPaneSide::Left, effective.id,
        ));
        let prompt_runtime = tokio.clone();
        cx.spawn(async move |this, cx| {
            use netcatty_transport::types::{AuthPrompt, TransportEvent};
            while let Ok(event) = rx.recv().await {
                if progress_cancel.is_cancelled() { break; }
                match event {
                    TransportEvent::ConnectionProgress(event) => {
                        if this.update(cx, |shell, cx| {
                            if let Some(probe) = &mut shell.host_probe {
                                probe.on_progress(crate::runtime::terminal_runtime::map_connection_progress(&event));
                                cx.notify();
                            }
                        }).is_err() { break; }
                    }
                    TransportEvent::Prompt(prompt @ (AuthPrompt::HostKeyVerify { .. } | AuthPrompt::Password { .. })) => {
                        let prompt = crate::runtime::terminal_runtime::bridge_auth_prompt(prompt, &prompt_runtime);
                        if this.update(cx, |shell, cx| {
                            if let Some(probe) = &mut shell.host_probe { probe.key_prompt = Some(prompt); cx.notify(); }
                        }).is_err() { break; }
                    }
                    event @ TransportEvent::Prompt(_) => {
                        if challenge_tx.send(event).await.is_err() { break; }
                    }
                    _ => {}
                }
            }
        }).detach();
        cx.spawn(async move |this,cx|{while let Ok(event)=ui_rx.recv().await{
            if events_cancel.is_cancelled(){break;}
            if this.update(cx,|s,cx|{LiveSftpController::apply_runtime_event(s.host_probe_auth.state_mut(),event);cx.notify();}).is_err(){break;}
        }}).detach();
        cx.spawn(async move |this, cx| {
            let report = tokio
                .spawn(async move { tokio::select!{_ = session_cancel.cancelled()=>None, report=netcatty_transport::ssh::test_ssh_connection_with_events(&cfg, hks,tx)=>Some(report)} })
                .await
                .unwrap_or_else(|e| Some(netcatty_transport::ssh::ConnectionTestReport {
                    error: Some(format!("Connection probe task aborted: {e}")),
                    ..Default::default()
                }));
            let Some(report)=report.filter(|_|!cancel.is_cancelled()) else{return;};
            let _ = this.update(cx, |shell, cx| {
                if let Some(probe) = &mut shell.host_probe { probe.report = Some(report); }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_new_local_shell_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_host_editor_surface(cx);
        self.vault_dropdown = None;
        self.aside_editing_host_id = None;
        self.host_form_initial = None;
        self.plugin_host_draft = None;
        self.host_copy_draft = None;
        self.open_vault_aside(VaultAsideKind::LocalShell, cx);
        if netcatty_transport::local_pty::cached_local_shells().is_none() {
            let scan = cx.background_executor().spawn(async { netcatty_transport::local_pty::discover_local_shells() });
            cx.spawn(async move |this, cx| {
                scan.await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }).detach();
        }
        self.aside_group = if self.work_editor_active {
            String::new()
        } else {
            self.vault_selected_group_path.clone().unwrap_or_default()
        };
        let known_hosts = self.all_host_labels();
        HostAsideInteractiveState::reset_for_host(Vec::new(), None, known_hosts, window, cx);
        self.local_label_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.local_shell_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let messages = crate::chrome::i18n::Messages::current(cx);
        self.local_label_input.update(cx, |s,cx| s.set_placeholder(messages.text("localShell.field.labelPlaceholder"),window,cx));
        self.local_shell_input.update(cx, |s,cx| s.set_placeholder(messages.text("localShell.field.shellDefault"),window,cx));
        self.local_start_dir_input.update(cx, |s, cx| {
            s.set_placeholder(messages.text("localShell.field.startDirPlaceholder"), window, cx);
            s.set_value("", window, cx);
        });
        let placeholder = messages.text("localShell.field.startupCommandPlaceholder");
        self.local_startup_cmd_input.update(cx, |s, cx| {
            s.set_placeholder(placeholder, window, cx);
            s.set_value("", window, cx);
        });
        cx.notify();
    }

    pub(super) fn save_host_aside(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Err(message)=self.save_host_form(cx){
            crate::chrome::overlays::ToastHub::global().push(crate::chrome::overlays::ToastKind::Error,message,None,None,None,None);
        }
        cx.notify();
    }

    pub(super) fn save_local_shell_aside(
        &mut self,
        connect: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e)=self.save_device_form(false,connect,cx){crate::chrome::overlays::ToastHub::global().push(crate::chrome::overlays::ToastKind::Error,e,None,None,None,None);}
        cx.notify();
    }

    pub(super) fn insert_host_in_group(&mut self, host: HostEntry, group_path: &str) {
        if group_path.trim().is_empty() {
            self.ungrouped_hosts.push(host);
            return;
        }
        if let Some(group) = self.groups.iter_mut().find(|g| g.path == group_path) {
            group.hosts.push(host);
        } else {
            self.groups.push(HostGroup {
                path: group_path.to_string(),
                name: group_path.to_string(),
                default_expanded: true,
                hosts: vec![host],
            });
            self.vault_tree_expanded_paths.extend(netcatty_domain::host_tree::ancestor_group_paths(group_path));
        }
    }

    pub(super) fn activate_vault_host(&mut self, host_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reason) = self.host_execution_error("", &host_id) {
            toast_error(reason, None);
            return;
        }
        let protocol=if let Some(h)=self.resolved_session_host("",&host_id){
            if host_protocol::should_ask(&h){self.open_protocol_dialog(h,window,cx);return;}
            host_protocol::default_protocol(&h)
        }else if let Some((h,_))=self.find_host_with_group(&host_id){h.protocol}else{return;};
        let next = self.tabs.len();
        self.activate_vault_host_protocol(host_id,protocol,cx);
        // Hand off at launch only. A late connection must not take focus back.
        if let Some(tab) = self.tabs.get(next) {
            if tab.id == self.active_tab_id && tab.kind == WorkTabKind::Ssh {
                if let Some(workspace) = self.workspace_controller.get_workspace(&tab.id) {
                    workspace.update(cx, |view, cx| view.focus_active_pane(window, cx));
                }
            }
        }
    }

    pub(super) fn activate_vault_host_protocol(&mut self,host_id:String,default_protocol:HostProtocol,cx:&mut Context<Self>) {
        if let Some(reason) = self.host_execution_error("", &host_id) {
            toast_error(reason, None);
            return;
        }
        if self.vault_runtime.as_ref().and_then(|vault|vault.find_domain_host(&host_id))
            .is_some_and(|h| h.protocol.as_ref().is_some_and(|p| p.built_in().is_none())
                && (default_protocol != HostProtocol::Plugin || TerminalLaunchSpec::plugin(h).is_none())) {
            crate::chrome::overlays::toast_error(crate::chrome::i18n::Messages::current(cx).text("hostDetails.plugin.unavailable"),None);
            cx.notify();
            return;
        }
        if let Some((host, _)) = self.find_host_with_group(&host_id) {
            let host = host.clone();
            let new_tab_id = if host.protocol==default_protocol {format!("tab-{}",host.id)} else {format!("tab-{}-{}",host.id,default_protocol.as_str())};
            let new_tab_id = if self.tabs.iter().any(|t| t.id == new_tab_id) {
                format!("tab-{}", uuid::Uuid::new_v4())
            } else {
                new_tab_id
            };
            let new_tab = WorkTabItem {
                id: new_tab_id.clone(),
                title: host.label.clone(),
                kind: WorkTabKind::from_protocol(default_protocol),
                distro: Some(host.distro.clone()),
                host_id: Some(host.id.clone()),
                address: Some(host.vault_card_subtitle()),
                status: SessionStatus::Connecting,
            };
            self.tabs.push(new_tab.clone());
            self.expand_group_for_host(&host.id);
            self.active_host_id = Some(host.id);
            self.set_active_tab_id(new_tab_id);
            self.ensure_live_session_for_tab(&new_tab, cx);
            self.persist_session_tabs(cx);
            cx.notify();
        }
    }

    pub(super) fn all_hosts_flat(&self) -> Vec<HostEntry> {
        self.groups
            .iter()
            .flat_map(|g| g.hosts.iter().cloned())
            .chain(self.ungrouped_hosts.iter().cloned())
            .collect()
    }

    pub(super) fn teardown_tab_runtime(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        let chat_scope = self.chat_history_scope(tab_id, None, cx);
        self.restored_workspaces.remove(tab_id);
        if self.log_replays.remove(tab_id) { return; }
        if self.desktop_log_ids.contains_key(tab_id) { self.close_desktop_log(tab_id); }
        // #15 #11 (#4652): cancel every child transport cleanly on tab close
        crate::chrome::side_panel::ai_chat::release_workspace(self.input_owner, &self.side_panel_state.ai,&chat_scope,cx);
        if let Some(workspace) = self.workspace_controller.get_workspace(tab_id) {
            for session in workspace.read(cx).root.collect_session_ids() {
                self.release_workspace_desktop(&session,cx);
                if let Some(controller)=&self.sidepanel_controller {controller.unregister_terminal_session(&session);}
                self.command_history.remote.remove(&session);
                self.script_recorder.stop(&session);
                self.script_runner.stop_all_for_session(&session);
                self.stop_connect_run_for_session(&session);
                self.script_triggers.clear_session(&session);
            }
        }
        self.pending_ai_selections.remove(tab_id);
        self.workspace_controller.close_workspace(tab_id, cx);
        self.desktop_targets.remove(tab_id);
        self.release_desktop_session(tab_id, cx);
    }

    pub(super) fn release_desktop_session(&self, tab_id: &str, cx: &mut App) {
        crate::chrome::remote_desktop_pane::close_session_state(tab_id, self.input_owner, cx);
        // Detach the framebuffer immediately. Only the transport shutdown needs to wait.
        let close = self.rdp_vnc_controller.close_session(tab_id);
        TokioRuntime::handle(cx).spawn(close);
    }

    pub(super) fn close_tab(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        if self.close_plugin_tab(tab_id, cx) { return; }
        let Some(pos) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let successor = (self.active_tab_id == tab_id && self.tabs[pos].kind != WorkTabKind::Log)
            .then(|| self.next_terminal_after_close(tab_id));
        if self.catty_opened_sessions.silent_tabs.remove(tab_id) {
            self.catty_opened_sessions.forget_session(&format!("sess-{tab_id}"));
        } else {
            self.record_closed_tab_history(tab_id, cx);
        }
        self.close_attached_terminal_popup(tab_id, cx);
        if let Some(workspace) = self.workspace_controller.get_workspace(tab_id) {
            for id in workspace.read(cx).root.collect_session_ids() {
                self.catty_opened_sessions.forget_session(&id);
            }
        }
        self.teardown_tab_runtime(tab_id, cx);
        let closed = self.tabs.remove(pos);
        self.workspace_tab_ids.remove(tab_id);
        self.flush_sidebar_note_draft(cx);
        if self.workspace_add_dialog.as_ref().is_some_and(|dialog| dialog.targets(tab_id)) {
            self.workspace_add_dialog = None;
        }
        self.transient_hosts.remove(tab_id);
        self.selected_protocol_ports.remove(tab_id);
        self.local_sessions.remove(tab_id);
        if self.active_tab_id == tab_id {
            if let Some(next) = successor {
                self.restore_active_tab_id(next);
            } else if closed.kind == WorkTabKind::Log {
                self.set_active_tab_id(self.log_replays.latest().unwrap_or(VAULT_TAB_ID).to_owned());
            }
            self.sync_desktop_visibility(true,cx);
        }
        self.prune_stale_session_runtime_maps(cx);
        self.persist_session_tabs(cx);
        crate::schedule_allocator_trim(cx);
    }

    pub(super) fn prune_stale_session_runtime_maps(&mut self, cx: &App) {
        let mut valid_tab_ids: HashSet<String> =
            self.tabs.iter().map(|t| t.id.clone()).collect();
        valid_tab_ids.insert(VAULT_TAB_ID.to_owned());
        valid_tab_ids.insert(SFTP_TAB_ID.to_owned());
        if let Some(tab) = self.forwarded_browser_tab() {
            valid_tab_ids.insert(tab.id.clone());
        }
        let mut valid_session_ids = HashSet::new();
        let mut panel_ids = valid_tab_ids.clone();
        for tab in &self.tabs {
            if let Some(workspace) = self.workspace_controller.get_workspace(&tab.id) {
                for sid in workspace.read(cx).root.collect_session_ids() {
                    // A merged standalone tab parks its layout on the pane
                    // until detach copies it onto a new standalone tab ID.
                    if self.workspace_tab_ids.contains(&tab.id) {
                        panel_ids.insert(sid.clone());
                    }
                    valid_session_ids.insert(sid);
                }
            }
        }
        self.side_panel_state.prune_tabs(&panel_ids);
        self.command_history.prune(&valid_tab_ids, &valid_session_ids);
        self.script_library.prune(&valid_tab_ids);
        self.pending_ai_selections
            .retain(|tab_id, _| valid_tab_ids.contains(tab_id));
        self.host_browsers
            .parked
            .retain(|sid, _| valid_session_ids.contains(sid));
        self.prune_sidebar_file_sessions(&valid_session_ids, cx);
    }

    pub(super) fn sync_side_panel_live_snapshot(&mut self, cx: &App) {
        use crate::chrome::side_panel::state::SidePanelLiveSnapshot;
        let Some(active_tab) = self.active_work_tab().cloned() else {
            self.side_panel_state.focused_session_protocol = None;
            self.side_panel_state.remote_desktop_companion_sftp = false;
            self.side_panel_state
                .live_store
                .update(SidePanelLiveSnapshot {
                    tab_id: self.active_tab_id.clone(),
                    ..Default::default()
                });
            return;
        };
        let focused_session_id = self
            .workspace_controller
            .focused_session_id(&active_tab.id, cx);
        let session_ref = focused_session_id
            .as_deref()
            .and_then(|sid| self.workspace_controller.sessions.get_session(sid));
        let (focused_host_id, focused_host_label, focused_protocol, active_terminal_cwd) =
            if let Some(entity) = session_ref.as_ref() {
                let s = entity.read(cx);
                (
                    s.host_id.clone().or_else(|| active_tab.host_id.clone()),
                    Some(s.label.clone()),
                    Some(s.protocol.clone()),
                    s.renderer_cwd_for_files().map(str::to_owned),
                )
            } else {
                (
                    active_tab.host_id.clone(),
                    Some(active_tab.title.clone()),
                    Some(
                        match active_tab.kind {
                            WorkTabKind::Ssh => "ssh",
                            WorkTabKind::Local => "local",
                            WorkTabKind::Rdp => "rdp",
                            WorkTabKind::Vnc => "vnc",
                            WorkTabKind::Log => "log",
                        }
                        .to_owned(),
                    ),
                    None,
                )
            };
        let active_terminal_cwd_trusted = focused_session_id.as_deref().is_some_and(|sid| {
            self.ssh_accepts_directory_probe(sid)
                || self.workspace_controller.sessions.local_shell_pid(sid).is_some()
        });
        let sftp_active_tab = self
            .sidebar_files
            .active
            .as_deref()
            .and_then(|sid| self.sidebar_files.tabs.get(sid));
        let appearance_target = self.focused_appearance_target(cx);
        let appearance_theme_id = appearance_target
            .as_ref()
            .map(|t| t.list_selected_theme_id.clone());
        let focused_host_ref = appearance_target.as_ref().and_then(|t| t.focused_host.as_ref());
        let session_font_size = focused_session_id
            .as_deref()
            .and_then(|id| self.workspace_controller.sessions.get_session(id))
            .and_then(|session| session.read(cx).session_font_size);

        let snapshot = SidePanelLiveSnapshot {
            tab_id: active_tab.id.clone(),
            sftp_active_host_id: sftp_active_tab.map(|t| t.host_id.clone()),
            sftp_active_host_label: sftp_active_tab.map(|t| t.label.clone()),
            active_terminal_session_id_for_sftp: self.sidebar_terminal_id(cx),
            active_terminal_cwd,
            active_terminal_cwd_trusted,
            active_workspace_id: self
                .is_workspace_add_target(&active_tab.id, cx)
                .then(|| active_tab.id.clone()),
            active_terminal_session_for_system: focused_session_id.clone(),
            active_system_session_host_id: focused_host_id.clone(),
            focused_host_id,
            focused_host_label,
            focused_session_id: focused_session_id.clone(),
            history_session_id: focused_session_id,
            focused_protocol,
            remote_desktop_companion_sftp: self.remote_desktop_companion_sftp_for_tab(&active_tab),
            previewed_or_visible_theme_id: appearance_theme_id,
            focused_font_family_id: appearance_target
                .as_ref()
                .map(|t| t.focused_font_family_id.clone()),
            focused_font_family_overridden: netcatty_domain::appearance::has_host_font_family_override(
                focused_host_ref,
            ),
            focused_font_size: appearance_target.as_ref().map(|t| t.focused_font_size),
            focused_font_size_overridden: appearance_target.as_ref().is_some_and(|t| {
                if t.has_active_workspace || t.is_focused_host_ephemeral {
                    session_font_size.is_some()
                } else {
                    netcatty_domain::appearance::has_host_font_size_override(
                        t.focused_host.as_ref(),
                    )
                }
            }),
            focused_font_weight: appearance_target.as_ref().map(|t| t.focused_font_weight),
            focused_font_weight_overridden: netcatty_domain::appearance::has_host_font_weight_override(
                focused_host_ref,
            ),
            focused_theme_overridden: netcatty_domain::appearance::has_host_theme_override(
                focused_host_ref,
            ),
        };
        self.side_panel_state.focused_session_protocol = snapshot.focused_protocol.clone();
        self.side_panel_state.remote_desktop_companion_sftp = snapshot.remote_desktop_companion_sftp;
        self.side_panel_state.live_store.update(snapshot);
    }

    /// Official `createRemoteDesktopSession` sets `remoteDesktopCompanion` when
    /// the saved host protocol is not the desktop protocol being opened
    /// (`host.protocol !== protocol`, including an unset protocol). The side
    /// panel uses that flag to keep companion SFTP on the RDP/VNC toolbar.
    pub(super) fn remote_desktop_companion_sftp_for_tab(&self, tab: &WorkTabItem) -> bool {
        let Some(desktop) = tab.kind.remote_desktop_protocol() else {
            return false;
        };
        let Some(host_id) = tab.host_id.as_deref() else {
            return false;
        };
        if let Some(target) = self.desktop_targets.get(&tab.id) {
            if !target.is_companion() {
                return false;
            }
            let Some(host) = self.vault_runtime.as_ref().and_then(|v| v.find_domain_host(host_id)) else {
                return false;
            };
            return matches!(host.protocol.as_ref().map(|p| p.as_str()), None | Some("ssh" | "mosh" | "et"));
        }
        if let Some(host) = self
            .vault_runtime
            .as_ref()
            .and_then(|vault| vault.find_domain_host(host_id))
        {
            return host
                .protocol
                .as_ref()
                .map(|protocol| protocol.as_str() != desktop.as_str())
                .unwrap_or(true);
        }
        if let Some(entry) = self.host_by_id(host_id) {
            return entry.protocol.as_str() != desktop.as_str();
        }
        if let Some(host) = self.transient_hosts.get(&tab.id) {
            return host
                .protocol
                .as_ref()
                .map(|protocol| protocol.as_str() != desktop.as_str())
                .unwrap_or(true);
        }
        false
    }

    pub(super) fn delete_hosts_by_id(&mut self, selected: &[String]) -> Result<(), String> {
        let ids: std::collections::HashSet<_> = selected.iter().cloned().collect();
        if let Some(vault) = self.vault_runtime.as_mut() {
            vault.remove_groups(&[], false, &ids, &[]).map_err(|e| e.to_string())?;
            let mut groups = vault.to_ui_host_groups();
            self.ungrouped_hosts = groups.iter().find(|g|g.path.is_empty()).map(|g|g.hosts.clone()).unwrap_or_default();
            groups.retain(|g|!g.path.is_empty());
            self.groups = groups;
        } else {
            for group in &mut self.groups { group.hosts.retain(|h| !ids.contains(&h.id)); }
            self.ungrouped_hosts.retain(|h| !ids.contains(&h.id));
        }
        self.vault_selected_hosts.retain(|id| !ids.contains(id));
        self.close_deleted_host_editors();
        self.sync_known_hosts_active_hosts();
        Ok(())
    }

    pub(super) fn open_host_copy_draft(
        &mut self,
        copy: netcatty_domain::models::Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_host_editor_surface(cx);
        let ui_entry = crate::runtime::vault_runtime::domain_host_to_ui(&copy);
        if matches!(ui_entry.protocol, HostProtocol::Local | HostProtocol::Serial) {
            self.open_device_form(&copy, window, cx);
            self.aside_editing_host_id = None;
            self.host_copy_draft = Some(copy);
            if self.work_editor_active {
                self.work_editor_opened = None;
            }
            cx.notify();
            return;
        }
        self.vault_dropdown = None;
        self.open_vault_aside(VaultAsideKind::Host, cx);
        self.aside_editing_host_id = None;
        self.aside_protocol = ui_entry.protocol;
        self.aside_group = copy.group.clone().unwrap_or_default();
        let port_str = if ui_entry.port > 0 {
            ui_entry.port.to_string()
        } else {
            String::new()
        };
        self.aside_label_input
            .update(cx, |s, cx| s.set_value(ui_entry.label, window, cx));
        self.aside_hostname_input
            .update(cx, |s, cx| s.set_value(ui_entry.hostname, window, cx));
        self.aside_port_input
            .update(cx, |s, cx| s.set_value(port_str, window, cx));
        self.aside_username_input
            .update(cx, |s, cx| s.set_value(ui_entry.username, window, cx));
        let password = if netcatty_domain::plugin_connection::provider_id(copy.protocol.as_ref()).is_some() {
            String::new()
        } else {
            copy.password.clone().unwrap_or_default()
        };
        self.aside_password_input
            .update(cx, |s, cx| s.set_value(password, window, cx));
        self.aside_domain_input
            .update(cx, |s, cx| s.set_value(ui_entry.domain.unwrap_or_default(), window, cx));
        HostAsideInteractiveState::reset_for_host(
            ui_entry.tags,
            None,
            self.all_host_labels(),
            window,
            cx,
        );
        self.host_copy_draft = Some(copy);
        let copy_ref = self.host_copy_draft.clone();
        self.hydrate_host_form(copy_ref.as_ref(), window, cx);
        if self.work_editor_active {
            self.work_editor_opened = None;
        }
        cx.notify();
    }

    pub(super) fn duplicate_host_by_id(&mut self,host_id:&str,window:&mut Window,cx:&mut Context<Self>){
        let Some(vault)=self.vault_runtime.as_ref() else{return;};
        let Some(mut copy)=vault.find_domain_host(host_id).cloned() else{return;};
        let proto = crate::runtime::vault_runtime::domain_host_to_ui(&copy).protocol;
        if proto == HostProtocol::Serial {
            match vault.host_serial_password(&copy) {
                Ok(password) => copy.password = password,
                Err(error) => { toast_error(error.to_string(), None); return; }
            }
        } else if !matches!(proto, HostProtocol::Local)
            && netcatty_domain::plugin_connection::provider_id(copy.protocol.as_ref()).is_none()
        {
            match vault.load_secret(&format!("host:password:{host_id}")) {
                Ok(value) => copy.password = value.or(copy.password),
                Err(error) => { toast_error(error.to_string(), None); return; }
            }
        }
        match vault.host_telnet_password(&copy){Ok(value)=>copy.telnet_password=value, Err(error)=>{toast_error(error.to_string(),None);return;}}
        copy.extras.remove("gpuiTelnetPassword");copy.extras.remove("gpuiHostPassword");
        if let Some(p)=&mut copy.proxy_config{
            match vault.host_proxy_password(host_id,p){Ok(value)=>p.password=value,Err(error)=>{toast_error(error.to_string(),None);return;}}
            p.extras.remove("gpuiHostProxyPassword");
        }
        copy.id=uuid::Uuid::new_v4().to_string();
        copy.created_at=Some(chrono::Utc::now().timestamp_millis());copy.pinned=None;copy.last_connected_at=None;
        copy.label=format!("{} ({})",copy.label,crate::chrome::i18n::Messages::current(cx).text("action.copy"));
        self.open_host_copy_draft(copy, window, cx);
    }

}
