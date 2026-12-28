use super::*;
use netcatty_domain::models::{Host, SftpFileProtocol};
use sha2::{Digest, Sha256};

pub(super) type ResumeConfig = (
    netcatty_transport::SshConnectConfig,
    netcatty_transport::sftp::SftpOpenOptions,
);

/// Same projection as Electron sharedRemoteHostCache.buildCacheKey, encoded without
/// exposing addresses or user names in the persisted file-transfer identifiers.
fn endpoint_key(host: &Host) -> String {
    endpoint_key_for(host, &host.hostname, &host.username, super::host_protocol::ssh_dial_port(host))
}

fn endpoint_key_for(host: &Host, hostname: &str, username: &str, port: u16) -> String {
    let details = serde_json::to_vec(&(
        hostname,
        port,
        host.protocol.as_ref().map(|p| p.as_str()),
        host.sftp_sudo.unwrap_or(false),
        username,
        host.sftp_file_protocol
            .as_ref()
            .filter(|p| !matches!(p, SftpFileProtocol::Auto)),
    ))
    .expect("serializable endpoint fields");
    format!("host:{}#sftp={:x}", host.id, Sha256::digest(details))
}

impl NetcattyShell {
    pub(super) fn sftp_resume_config(&self, key: &str) -> Result<ResumeConfig, &'static str> {
        use crate::runtime::sftp_runtime::RECONNECT_ENDPOINTS;
        let (id, _) = key.strip_prefix("host:").and_then(|key| key.rsplit_once("#sftp="))
            .ok_or(RECONNECT_ENDPOINTS)?;
        if let Some(reason) = self.host_execution_error("", id) {
            return Err(reason);
        }
        let entry = self.host_by_id(id).ok_or(RECONNECT_ENDPOINTS)?;
        let host = self.resolved_session_host("", id).ok_or(RECONNECT_ENDPOINTS)?;
        if endpoint_key(&host) != key {
            return Err(RECONNECT_ENDPOINTS);
        }
        let mut config = self.sftp_ssh_config(entry, "").ok_or(RECONNECT_ENDPOINTS)?;
        fn require_trusted_keys(config: &mut netcatty_transport::SshConnectConfig) {
            config.host_key_policy = netcatty_transport::types::HostKeyPolicy::Strict;
            for jump in &mut config.jump_chain {
                require_trusted_keys(jump);
            }
        }
        require_trusted_keys(&mut config);
        let options = Self::sftp_open_options(
            Some(&host), netcatty_transport::types::SftpFilenameEncoding::Utf8, &config,
        );
        Ok((config, options))
    }

    pub(super) fn apply_sftp_reconnect_verification(&self, config: &mut netcatty_transport::SshConnectConfig) {
        let Some(settings) = &self.settings_runtime else {
            return;
        };
        let current = SettingsRuntime::open_in_dir(settings.root_dir().to_owned()).ok();
        let verify = current
            .as_ref()
            .unwrap_or(settings)
            .settings()
            .terminal_settings
            .verify_host_keys;
        fn restore_prompt(config: &mut netcatty_transport::SshConnectConfig) {
            use netcatty_transport::types::HostKeyPolicy;
            if matches!(config.host_key_policy, HostKeyPolicy::AcceptAll) {
                config.host_key_policy = HostKeyPolicy::Prompt;
            }
            for jump in &mut config.jump_chain {
                restore_prompt(jump);
            }
        }
        if verify {
            restore_prompt(config);
        }
        crate::runtime::terminal_runtime::environment::apply_verify_host_keys(config, verify);
    }

    pub(super) fn sftp_ssh_config(&self, host: &HostEntry, terminal_tab: &str) -> Option<netcatty_transport::SshConnectConfig> {
        let mut target = host.clone();
        target.protocol = HostProtocol::Ssh;
        let password = self.quick_session_password(terminal_tab, &host.id);
        let TerminalLaunchSpec::Ssh(mut config) =
            self.terminal_launch_for_host(terminal_tab, &target, password)?
        else {
            return None;
        };
        if let Some(settings) = &self.settings_runtime {
            crate::runtime::terminal_runtime::environment::apply_verify_host_keys(
                &mut config, settings.settings().terminal_settings.verify_host_keys,
            );
        }
        config.session_id = format!("sftp-{}", host.id);
        Some(config)
    }

    pub(super) fn sftp_ssh_source(
        &self,
        host: &HostEntry,
        terminal_tab: &str,
        cx: &App,
    ) -> Option<(
        netcatty_transport::SshConnectConfig,
        Option<Arc<netcatty_transport::ssh::SshClientConnection>>,
        bool,
    )> {
        self.sftp_ssh_source_for_session(host, terminal_tab, None, cx)
    }

    pub(super) fn sftp_ssh_source_for_session(
        &self,
        host: &HostEntry,
        terminal_tab: &str,
        preferred_session_id: Option<&str>,
        cx: &App,
    ) -> Option<(
        netcatty_transport::SshConnectConfig,
        Option<Arc<netcatty_transport::ssh::SshClientConnection>>,
        bool,
    )> {
        // A Connected row represents a specific terminal. Its vault record can
        // now point somewhere else, including a different jump chain or login.
        let config = if let Some(id) = preferred_session_id {
            if self.host_execution_error(terminal_tab, &host.id).is_some() || self.session_execution_error(id, cx).is_some() {
                return None;
            }
            let sessions = &self.workspace_controller.sessions;
            let session = sessions.get_session(id)?;
            let session = session.read(cx);
            let TerminalLaunchSpec::Ssh(original) = sessions.session_launch_spec(id)? else {
                return None;
            };
            if session.host_id.as_deref() != Some(&host.id)
                || session.status != netcatty_terminal::SessionStatus::Connected
                || original.hostname != host.hostname
                || original.username != host.username
                || original.port != host.port
            {
                return None;
            }
            let mut pinned = original.clone();
            pinned.session_id = format!("sftp-{}", host.id);
            self.apply_sftp_reconnect_verification(&mut pinned);
            pinned
        } else {
            self.sftp_ssh_config(host, terminal_tab)?
        };
        let resolved_host = self.resolved_session_host(terminal_tab, &host.id);
        let force_dedicated = crate::chrome::sftp::transfer_center::sftp_requires_dedicated_login(
            resolved_host.as_ref().and_then(|h| h.device_type.as_deref()),
            None,
        );
        let current = if force_dedicated {
            None
        } else {
            let known = self.workspace_controller.sessions.host_key_store().records_for_reuse();
            if let Some(sid) = preferred_session_id {
                // Exact-source-session binding (`11a1-016`): never silently borrow a sibling
                // session's transport when the caller pinned a specific terminal session.
                self.workspace_controller
                    .sessions
                    .get_ssh_connection(sid)
                    .filter(|conn| {
                        conn.allows_directory_probe()
                            && conn.can_reuse_for(
                                &config,
                                &known,
                                netcatty_transport::ssh::pool::ReuseKind::Channel,
                            )
                    })
            } else {
                self.workspace_controller
                    .sessions
                    .reusable_sftp_connection(&host.id, &config, cx)
            }
        };
        Some((config, current, force_dedicated))
    }

    pub(super) fn sftp_connected_hosts(
        &self,
        cx: &App,
    ) -> Vec<crate::chrome::sftp::connected_hosts::SftpConnectedHostEntry> {
        use crate::chrome::sftp::connected_hosts::{
            SftpPickerSessionFields, list_sftp_connected_hosts,
        };
        let hosts_by_id: std::collections::HashMap<String, HostEntry> = self
            .all_hosts_flat()
            .into_iter()
            .map(|h| (h.id.clone(), h))
            .collect();
        let mut sessions = Vec::new();
        for tab in &self.tabs {
            let Some(workspace) = self.workspace_controller.get_workspace(&tab.id) else {
                continue;
            };
            let ws = workspace.read(cx);
            for sid in ws.root.collect_session_ids() {
                let Some(entity) = self.workspace_controller.sessions.get_session(&sid) else {
                    continue;
                };
                let session = entity.read(cx);
                let Some(host_id) = session.host_id.clone() else {
                    continue;
                };
                let spec = self.workspace_controller.sessions.session_launch_spec(&sid);
                let (mosh_enabled, et_enabled, hostname, username, port) = match spec {
                    Some(TerminalLaunchSpec::Ssh(cfg)) => (
                        false,
                        false,
                        cfg.hostname.clone(),
                        cfg.username.clone(),
                        Some(cfg.port),
                    ),
                    Some(TerminalLaunchSpec::Mosh(cfg)) => (
                        true,
                        false,
                        cfg.hostname.clone(),
                        cfg.username.clone(),
                        Some(cfg.port),
                    ),
                    Some(TerminalLaunchSpec::EternalTerminal(cfg)) => (
                        false,
                        true,
                        cfg.hostname.clone(),
                        cfg.username.clone(),
                        cfg.ssh_port,
                    ),
                    _ => {
                        let host = hosts_by_id.get(&host_id);
                        (
                            false,
                            false,
                            host.map(|h| h.hostname.clone()).unwrap_or_default(),
                            host.map(|h| h.username.clone()).unwrap_or_default(),
                            host.map(|h| h.port),
                        )
                    }
                };
                sessions.push(SftpPickerSessionFields {
                    id: sid,
                    host_id,
                    protocol: Some(session.protocol.clone()),
                    connected: session.status == netcatty_terminal::SessionStatus::Connected,
                    mosh_enabled,
                    et_enabled,
                    hostname,
                    username,
                    port,
                });
            }
        }
        list_sftp_connected_hosts(&sessions, &hosts_by_id)
    }

    pub(super) fn sftp_file_protocol(host: Option<&Host>) -> netcatty_transport::scp_protocol::FileProtocolPreference {
        use netcatty_transport::scp_protocol::FileProtocolPreference;
        match host.and_then(|host| host.sftp_file_protocol) {
            Some(SftpFileProtocol::Scp) => FileProtocolPreference::Scp,
            Some(SftpFileProtocol::Sftp) => FileProtocolPreference::Sftp,
            _ => FileProtocolPreference::Auto,
        }
    }

    pub(super) fn sftp_open_options(
        host: Option<&Host>,
        encoding: netcatty_transport::SftpFilenameEncoding,
        ssh_cfg: &netcatty_transport::SshConnectConfig,
    ) -> netcatty_transport::sftp::SftpOpenOptions {
        netcatty_transport::sftp::SftpOpenOptions {
            protocol: Self::sftp_file_protocol(host),
            sudo: host.and_then(|h| h.sftp_sudo).unwrap_or(false),
            sudo_password: ssh_cfg
                .password
                .as_ref()
                .map(|pw| zeroize::Zeroizing::new(pw.clone())),
            single_channel_ssh: ssh_cfg.single_channel_ssh,
            encoding,
        }
    }

    pub(super) fn take_orphaned_sftp_session(
        &self,
        fs_key: &str,
    ) -> Option<Arc<dyn netcatty_transport::SftpSession>> {
        if fs_key == crate::chrome::sftp::state::LOCAL_FS_KEY || fs_key.is_empty() {
            return None;
        }
        let still_used = self
            .sftp_state
            .left
            .tabs
            .iter()
            .chain(self.sftp_state.right.tabs.iter())
            .any(|t| t.fs_key == fs_key);
        if still_used {
            return None;
        }
        self.sftp_controller.release_browse_session(fs_key)
    }

    pub(super) fn disconnect_orphaned_sftp_session(
        &self,
        fs_key: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.take_orphaned_sftp_session(fs_key) {
            TokioRuntime::handle(cx).spawn(async move {
                let _ = session.close().await;
            });
        }
    }

    pub(super) fn sftp_endpoint_key(&self, entry: &HostEntry) -> String {
        self.sftp_picker_endpoint_key(entry, false)
    }

    /// The file read belongs to its originating pane, even when focus moves.
    /// Sidebar files retain the separate editor loading surface.
    pub(super) fn loading_editor_pane(&self) -> Option<SftpPaneSide> {
        let modal = self.editor_state.modal.as_ref().filter(|m| m.loading)?;
        [SftpPaneSide::Left, SftpPaneSide::Right].into_iter().find(|&side| {
            self.sftp_state.pane(side).tabs.iter().any(|tab| tab.id == modal.sftp_tab_id)
        })
    }

    pub(super) fn sftp_picker_endpoint_key(&self, entry: &HostEntry, live: bool) -> String {
        let host = self
            .resolved_session_host("", &entry.id)
            .unwrap_or_else(|| Host {
                id: entry.id.clone(),
                hostname: entry.hostname.clone(),
                port: Some(entry.port),
                username: entry.username.clone(),
                ..Default::default()
            });
        if live {
            endpoint_key_for(&host, &entry.hostname, &entry.username, entry.port)
        } else {
            endpoint_key(&host)
        }
    }

    pub(super) fn open_dual_pane_sftp(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.show_sftp_tab { return; }
        if let Some(reason) = self.host_execution_error("", id) {
            toast_error(reason, None);
            return;
        }
        let Some((host, _)) = self.find_host_with_group(id) else {
            return;
        };
        // A queued action can outlive the menu that checked the host protocol.
        let saved = self.vault_runtime.as_ref().and_then(|vault| vault.find_domain_host(id));
        let protocol = saved.as_ref().and_then(|h| h.protocol.as_ref())
            .map(|p| p.as_str()).unwrap_or(host.protocol.as_str());
        if protocol.starts_with("plugin:") || matches!(protocol, "local" | "serial" | "rdp" | "vnc" | "plugin") {
            return;
        }
        let host = host.clone();
        let endpoint = self.sftp_endpoint_key(&host);
        let had_local = self.sftp_state.reusable_left_local().is_some();
        let connect = self.sftp_state.select_dual_pane_host(&host, &endpoint);
        if !had_local { self.sftp_local_loaded = false; }
        self.select_tab(SFTP_TAB_ID.to_owned(), window, cx);
        if connect {
            self.connect_sftp_host_tab(SftpPaneSide::Right, host, cx);
        } else if let Some(tab) = self.sftp_state.right.active_tab().filter(|tab|
            tab.connection_status == crate::chrome::sftp::SftpConnectionStatus::Connected)
        {
            let tab_id = tab.id.clone();
            let ctrl = self.sftp_controller.clone();
            let key = endpoint.clone();
            let probe = TokioRuntime::handle(cx).spawn(async move { ctrl.check_session(&key).await });
            cx.spawn(async move |this, cx| {
                if matches!(probe.await, Ok(false)) {
                    let _ = this.update(cx, |shell, cx| {
                        let active = [SftpPaneSide::Right, SftpPaneSide::Left].into_iter().find(|side| {
                            shell.sftp_state.pane(*side).active_tab().is_some_and(|tab|
                                tab.id == tab_id && tab.fs_key == endpoint
                                    && tab.connection_status == crate::chrome::sftp::SftpConnectionStatus::Connected)
                        });
                        if let Some(side) = active.filter(|_| shell.sftp_controller.session(&endpoint).is_err()) {
                            shell.sftp_state.cancel_browse_reconnect(side, &tab_id);
                            shell.connect_sftp_host_tab(side, host, cx);
                        }
                    });
                }
            }).detach();
        }
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "sftp_dual_pane_tests.rs"]
mod selection_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use crate::chrome::sftp::SftpConnectionStatus;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn resume_config_for_saved_host_requires_original_key_and_pinned_trust() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let host = Host {
                    id: "resume".into(),
                    hostname: "127.0.0.1".into(),
                    username: "fixture".into(),
                    port: Some(22447),
                    ..Default::default()
                };
                s.vault_runtime.as_mut().unwrap()
                    .save_host_form_with_password(host.clone(), None).unwrap();
                let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
                s.insert_host_in_group(entry.clone(), "");
                let key = s.sftp_endpoint_key(&entry);
                let (config, _) = s.sftp_resume_config(&key).unwrap();
                assert_eq!(config.host_key_policy, netcatty_transport::types::HostKeyPolicy::Strict);
                assert!(s.sftp_resume_config("host:resume").is_err());
                let mut changed = s.resolved_session_host("", "resume").unwrap();
                changed.port = Some(22448);
                assert!(s.sftp_resume_config(&endpoint_key(&changed)).is_err());
            });
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    #[ignore = "requires the isolated SSH fixture on 127.0.0.1:22222"]
    fn repeated_host_menu_sftp_reuses_only_the_same_live_endpoint() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        let host = Host {
            id: "lab".into(),
            hostname: "127.0.0.1".into(),
            username: "testuser".into(),
            label: "Lab".into(),
            port: Some(22222),
            ..Default::default()
        };
        let open = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.select_tab(VAULT_TAB_ID.into(), w, cx);
                    s.handle_vault_action(VaultAction::OpenHostContextMenu("lab".into()), w, cx);
                })
            });
            ui.update(|w, cx| w.render_frame(cx));
            click(ui, "host-ctx-sftp");
        };
        let wait = |ui: &mut VisualTestContext, expected| {
            let start = std::time::Instant::now();
            loop {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                if ui.debug_bounds("sftp-host-key-save").is_some() {
                    click(ui, "sftp-host-key-save");
                }
                let status = ui.update(|_, cx| {
                    shell
                        .read(cx)
                        .sftp_state
                        .right
                        .active_tab()
                        .unwrap()
                        .connection_status
                });
                if status == expected {
                    break;
                }
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(18),
                    "expected {expected:?}, received {status:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .save_host_form_with_password(host.clone(), Some(std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap_or_else(|_| "netcatty-test-pw".into())))
                    .unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.sftp_state.magnified_side = Some(SftpPaneSide::Right);
            })
        });
        open(&mut ui);
        // The second request may arrive before trust or authentication completes.
        open(&mut ui);
        wait(&mut ui, SftpConnectionStatus::Connected);
        let first = ui.update(|_, cx| {
            let s = shell.read(cx);
            assert!(s.sftp_state.left.active_tab().unwrap().is_local);
            assert!(s.sftp_state.magnified_side.is_none());
            assert_eq!(s.sftp_state.right.tabs.len(), 1);
            let tab = s.sftp_state.right.active_tab().unwrap();
            assert!(
                s.sftp_state
                    .visible_entries_for_tab(tab, &tab.current_path)
                    .iter()
                    .any(|e| e.name == "sftp-fixtures")
            );
            (tab.id.clone(), tab.fs_key.clone())
        });
        // The host's standalone file browser has no terminal session to borrow.
        // Drop only this test's SFTP channel after opening a draft, then save through
        // the real modal. The independent connection must authenticate again.
        let (ctrl, runtime, home) = ui.update(|_, cx| {
            let shell = shell.read(cx);
            (shell.sftp_controller.clone(), TokioRuntime::handle(cx),
             shell.sftp_state.right.active_tab().unwrap().home_path.clone())
        });
        let filename = format!("netcatty-editor-{}.txt", uuid::Uuid::new_v4());
        let path = format!("{home}/{filename}");
        struct RemoteFile<'a>(&'a Arc<LiveSftpController>, &'a tokio::runtime::Handle, &'a str, &'a str);
        impl Drop for RemoteFile<'_> {
            fn drop(&mut self) { let _ = self.1.block_on(self.0.delete(self.2, self.3, false)); }
        }
        let _file = RemoteFile(&ctrl, &runtime, &first.1, &path);
        // Resolve "./" against the SFTP session, even when the source is
        // nested. The editor below must subsequently open the moved file.
        let nested = format!("{home}/sftp-fixtures/{filename}");
        let _nested = RemoteFile(&ctrl, &runtime, &first.1, &nested);
        runtime.block_on(ctrl.write_text_file(&first.1, &nested, "original draft")).unwrap();
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::OpenMoveCopyModal {
                side: SftpPaneSide::Right, names: vec![nested.clone()], is_copy: false,
            }, cx);
            s.handle_sftp_action(SftpAction::SetMoveCopyTarget("./".into()), cx);
            s.handle_sftp_action(SftpAction::SubmitMoveCopy, cx);
        }));
        crate::shell::ui_test_support::wait(&mut ui, "move to SFTP working directory", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        let children = runtime.block_on(ctrl.list_dir(&first.1, &format!("{home}/sftp-fixtures"))).unwrap();
        assert!(!children.iter().any(|entry| entry.name == filename));
        let entries = runtime.block_on(ctrl.list_dir(&first.1, &home)).unwrap();
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.sftp_state.set_directory_entries(&first.1, &home, entries);
            s.handle_sftp_action(SftpAction::OpenEntryInEditor {
                side: SftpPaneSide::Right, name: filename.clone(),
            }, cx);
        }));
        let wait_modal = |ui: &mut VisualTestContext, attempted_save: bool| {
            let start = std::time::Instant::now();
            loop {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                if ui.update(|_, cx| shell.read(cx).editor_state.modal.as_ref().is_some_and(|m|
                    !m.loading && !m.is_saving() && (!attempted_save || !m.is_dirty() || m.save_error.is_some()))) { break; }
                assert!(start.elapsed() < std::time::Duration::from_secs(20), "editor did not settle");
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        };
        wait_modal(&mut ui, false);
        ui.update(|_, cx| {
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.content, "original draft");
            assert!(!modal.is_dirty());
        });
        runtime.block_on(ctrl.disconnect_session(&first.1)).unwrap();
        ui.update(|_, cx| shell.update(cx, |s, cx| s.handle_editor_action(
            EditorAction::UpdateModalContent { content: "restored standalone editor".into(), view_state: None }, cx)));
        click(&mut ui, "editor-btn-save");
        wait_modal(&mut ui, true);
        ui.update(|_, cx| {
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.content, "restored standalone editor");
            assert!(!modal.is_dirty(), "save error: {:?}", modal.save_error);
            assert!(modal.save_error.is_none());
        });
        assert_eq!(runtime.block_on(ctrl.read_text_file(&first.1, &path, 100)).unwrap(), "restored standalone editor");
        drop(_file);
        click(&mut ui, "editor-btn-modal-close");
        open(&mut ui);
        ui.update(|_, cx| assert_eq!(shell.read(cx).sftp_state.right.active_tab_id, first.0));
        let closed = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let v = s.vault_runtime.as_mut().unwrap();
                let mut updated = host.clone();
                updated.port = Some(closed);
                v.save_edited_host(updated, None).unwrap();
            })
        });
        open(&mut ui);
        wait(&mut ui, SftpConnectionStatus::Failed);
        let failed = ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_eq!(s.sftp_state.right.tabs.len(), 2);
            let current = s.sftp_state.right.active_tab().unwrap();
            assert!(current.error.is_some());
            assert_ne!(current.fs_key, first.1);
            assert!(s.sftp_controller.session(&first.1).is_ok());
            current.id.clone()
        });
        open(&mut ui);
        wait(&mut ui, SftpConnectionStatus::Failed);
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                assert_eq!(s.sftp_state.right.active_tab_id, failed);
                assert_eq!(s.sftp_state.right.tabs.len(), 2);
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .save_edited_host(host.clone(), None)
                    .unwrap();
            })
        });
        open(&mut ui);
        ui.update(|_, cx| assert_eq!(shell.read(cx).sftp_state.right.active_tab_id, first.0));
        // A failed reconnect to this endpoint must not discard Back or Forward.
        runtime.block_on(ctrl.disconnect_session(&first.1)).unwrap();
        let nested = format!("{home}/sftp-fixtures");
        let stack = vec![home.clone(), nested.clone(), "/".into()];
        ui.update(|_, cx| shell.update(cx, |s, _| {
            let tab = s.sftp_state.right.active_tab_mut().unwrap();
            tab.current_path.clone_from(&nested);
            tab.history.clone_from(&stack);
            tab.history_index = 1;
            tab.connection_status = SftpConnectionStatus::Failed;
        }));
        open(&mut ui);
        wait(&mut ui, SftpConnectionStatus::Connected);
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.right.active_tab().unwrap();
            assert_eq!(tab.id, first.0);
            assert_eq!(tab.current_path, nested);
            assert_eq!(tab.history, stack);
            assert_eq!(tab.history_index, 1);
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn sftp_zoom_shortcut_and_palette_restore_the_original_split() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
        let mut settings = netcatty_domain::models::AppSettings::default();
        settings.extras.insert("hotkeyScheme".into(), "pc".into());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                s.sftp_state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
                s.sftp_state.apply(SftpAction::FocusPane(SftpPaneSide::Right));
                s.sftp_state.apply(SftpAction::SetSplitRatio(0.38));
                s.focus_handle.focus(w, cx);
                cx.notify();
            });
            crate::chrome::settings::font_zoom::publish(Some(&settings), cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("alt-m");
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let s = shell.read(cx);
            assert_eq!(s.sftp_state.magnified_side, Some(SftpPaneSide::Right));
            assert!(s.quick_switcher_pane_magnify(cx).unwrap().0);
        });
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(150));
        ui.update(|w, cx| w.render_frame(cx));
        let hint = ui.debug_bounds("sftp-magnification-hint").unwrap();
        let pane = ui.debug_bounds("sftp-magnified-pane-overlay").unwrap();
        assert_eq!(pane.right() - hint.right(), px(4.));
        assert_eq!(pane.bottom() - hint.bottom(), px(4.));
        for (elapsed, shown) in [(1649, true), (1, false)] {
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(elapsed));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert_eq!(ui.debug_bounds("sftp-magnification-hint").is_some(), shown);
            assert!(ui.debug_bounds("sftp-magnified-pane-overlay").is_some());
        }
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.toggle_pane_magnify_from_switcher(w, cx);
            assert_eq!(s.sftp_state.magnified_side, None);
            assert!(!s.quick_switcher_pane_magnify(cx).unwrap().0);
            s.sftp_state.apply(SftpAction::FocusPane(SftpPaneSide::Left));
            s.toggle_pane_magnify_from_switcher(w, cx);
            assert_eq!(s.sftp_state.magnified_side, Some(SftpPaneSide::Left));
        }));
        settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
            "toggle-pane-zoom": {"pc": "Ctrl + Shift + M"}
        })).unwrap();
        ui.update(|w, cx| {
            crate::chrome::settings::font_zoom::publish(Some(&settings), cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("alt-m");
        ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.magnified_side, Some(SftpPaneSide::Left)));
        ui.simulate_keystrokes("ctrl-shift-m");
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.magnified_side, None);
            assert_eq!(state.split_ratio, 0.38);
        });
        assert!(ui.debug_bounds("sftp-magnification-hint").is_none());

        // Electron accepts zoom even when the filter input owns the keyboard.
        click(&mut ui, "sftp-filter-left");
        ui.simulate_input("report");
        ui.run_until_parked();
        ui.simulate_keystrokes("ctrl-shift-m");
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.magnified_side, Some(SftpPaneSide::Left));
            assert_eq!(state.left.active_tab().unwrap().filter_query, "report");
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn sftp_toolbar_more_tracks_each_pane_across_split_changes() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                s.sftp_state.connect_initial_local_if_empty();
                s.sftp_state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
                let tab = s.sftp_state.right.active_tab_mut().unwrap();
                tab.is_local = false;
                tab.show_hidden = false;
                s.sftp_state.apply(SftpAction::SetSplitRatio(0.75));
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        let toolbar = ui.debug_bounds("sftp-toolbar-actions-row-right").unwrap();
        assert!(toolbar.size.width < px(400.));
        assert!(ui.debug_bounds("sftp-more-right").unwrap().right() <= toolbar.right());
        let refresh = ui.debug_bounds("sftp-refresh-right").unwrap();
        assert!(refresh.right() <= ui.debug_bounds("sftp-more-right").unwrap().left());
        assert!(refresh.top() >= toolbar.top() && refresh.bottom() <= toolbar.bottom());
        assert!(ui.debug_bounds("sftp-refresh-left").is_some());
        click(&mut ui, "sftp-more-right");
        assert_eq!(ui.debug_bounds("sftp-refresh-right"), Some(refresh));
        let mut bottom = toolbar.bottom();
        for id in [
            "sftp-new-folder-right", "sftp-new-file-right", "sftp-hidden-right",
            "sftp-encoding-right",
        ] {
            let row = ui.debug_bounds(id).unwrap();
            assert!(row.top() >= bottom && row.right() <= toolbar.right(), "{id}: {row:?}");
            bottom = row.bottom();
        }
        click(&mut ui, "sftp-hidden-right");
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert!(state.active_popover.is_none());
            assert!(state.right.active_tab().unwrap().show_hidden);
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::SetSplitRatio(0.25));
                s.sftp_state.apply(SftpAction::SetToolbarLayout(serde_json::json!({
                    "order": ["refresh", "newFolder", "bookmark"]
                })));
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        let refresh = ui.debug_bounds("sftp-refresh-left").unwrap();
        assert!(refresh.right() <= ui.debug_bounds("sftp-bookmarks-left").unwrap().left());
        assert!(ui.debug_bounds("sftp-new-folder-left").is_none());
        assert!(ui.debug_bounds("sftp-new-folder-right").is_some());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::SetToolbarLayout(serde_json::json!({
                    "placement": {"refresh": "collapse"}
                })));
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        assert!(ui.debug_bounds("sftp-refresh-right").is_none());
        assert!(ui.debug_bounds("sftp-refresh-left").is_none());
        click(&mut ui, "sftp-more-left");
        assert!(ui.debug_bounds("sftp-refresh-left").is_some());
        assert!(ui.debug_bounds("sftp-encoding-left").is_none());
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn sftp_toolbar_stacks_two_rows_and_host_picker_keyboard_and_dismiss_work() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                for (id, label, host) in [
                    ("h-alpha", "Alpha Box", "10.0.0.1"),
                    ("h-beta", "Beta Box", "10.0.0.2"),
                ] {
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&Host {
                            id: id.into(),
                            label: label.into(),
                            hostname: host.into(),
                            username: "ops".into(),
                            port: Some(22),
                            ..Default::default()
                        }),
                        "",
                    );
                }
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();

        // sftp-183: verify two-row stacked toolbar geometry (path row above actions row)
        let path_row = ui
            .debug_bounds("sftp-toolbar-path-row-left")
            .expect("path row rendered");
        let actions_row = ui
            .debug_bounds("sftp-toolbar-actions-row-left")
            .expect("actions row rendered");
        assert!(
            actions_row.top() >= path_row.bottom() - px(1.0),
            "actions row ({:?}) must stack below path row ({:?})",
            actions_row,
            path_row
        );
        assert!(path_row.size.height >= px(26.0) && path_row.size.height <= px(30.0));
        assert!(actions_row.size.height >= px(26.0) && actions_row.size.height <= px(30.0));
        assert!(ui.debug_bounds("sftp-more-left").is_none());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
                s.sftp_state.pane_mut(SftpPaneSide::Right).active_tab_mut().unwrap().is_local = false;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        click(&mut ui, "sftp-more-right");
        assert!(ui.debug_bounds("sftp-enc-opt-right-GB18030").is_none());
        click(&mut ui, "sftp-encoding-right");
        click(&mut ui, "sftp-enc-opt-right-GB18030");
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert!(state.active_popover.is_none());
            assert_eq!(state.pane(SftpPaneSide::Right).active_tab().unwrap().encoding, crate::chrome::sftp::SftpEncoding::Gb18030);
        });

        // sftp-275 / sftp-277 / sftp-222: HostPicker open, keyboard nav at the list edges, Escape & outside-click dismiss
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::AddEmptyTab(SftpPaneSide::Left));
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.host_picker_selected_index.get()), 0);

        // Up on the first item stays on Local. Down then selects the first saved host.
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::HostPickerStep {
                    delta: -1,
                    item_count: 3,
                });
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.host_picker_selected_index.get()), 0);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::HostPickerStep {
                    delta: 1,
                    item_count: 3,
                });
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.host_picker_selected_index.get()), 1);

        // Closing the dialog keeps the newly created empty tab.
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::ClosePopover);
                assert!(s.sftp_state.left.active_tab().unwrap().is_disconnected_placeholder());
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| shell.read(cx).sftp_state.active_popover.is_none()));

        // Reopen and dismiss via Escape keystroke (`sftp-277`)
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::TogglePopover(
                    crate::chrome::sftp::state::SftpPopover::HostPicker(
                        SftpPaneSide::Left,
                        crate::chrome::sftp::state::HostPickerEntry::SwitchTab,
                    ),
                ));
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
        assert!(ui.read(|cx| shell.read(cx).sftp_state.active_popover.is_none()));

        // Reopen Left HostPicker and click outside on Right pane -> must dismiss (`sftp-222`, `sftp-277`)
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
                s.sftp_state.apply(SftpAction::TogglePopover(
                    crate::chrome::sftp::state::SftpPopover::HostPicker(
                        SftpPaneSide::Left,
                        crate::chrome::sftp::state::HostPickerEntry::SwitchTab,
                    ),
                ));
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| shell.read(cx).sftp_state.active_popover.is_some()));
        let right_toolbar = ui
            .debug_bounds("sftp-toolbar-path-row-right")
            .expect("right pane path row rendered");
        ui.simulate_mouse_down(right_toolbar.center(), MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_up(right_toolbar.center(), MouseButton::Left, Modifiers::default());
        ui.run_until_parked();
        assert!(ui.read(|cx| shell.read(cx).sftp_state.active_popover.is_none()));

        // sftp-403: full-pane error state with expandable connection logs + toggle
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                if let Some(tab) = s.sftp_state.pane_mut(SftpPaneSide::Right).active_tab_mut() {
                    tab.current_path = "/empty-error-dir".into();
                    tab.error = Some("SSH handshake failed".into());
                    tab.connection_logs = vec![
                        "Connecting to 10.0.0.1:22".into(),
                        "Authentication rejected".into(),
                    ];
                    tab.show_error_logs = true;
                }
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sftp-error-right").is_some());
        assert!(ui.debug_bounds("sftp-error-logs-right").is_some());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::ToggleErrorLogs(SftpPaneSide::Right));
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sftp-error-logs-right").is_none());

        app.quit();
    }
}

mod exact_session;

#[cfg(all(test, feature = "ui-tests"))]
mod responsive_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod editor_loading_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod live_picker_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod breadcrumb_tests;
