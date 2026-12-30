use super::*;

fn reset_sidebar_browser_menus(state: &mut crate::chrome::sftp::state::SftpWorkspaceState) {
    use crate::chrome::sftp::state::SftpPopover;
    if matches!(state.active_popover, Some(SftpPopover::Encoding(SftpPaneSide::Sidebar)
        | SftpPopover::ContextMenu { side: SftpPaneSide::Sidebar, .. }))
    {
        state.active_popover = None;
    }
    state.refresh_sidebar_bookmarks();
}

impl NetcattyShell {
    pub(super) fn display_sidebar_file_state(&mut self) {
        if let Some(tab) = self
            .sidebar_files
            .active
            .as_ref()
            .and_then(|id| self.sidebar_files.tabs.get(id))
        {
            let host_picker_open = self.side_panel_state.sftp.host_picker_open;
            let queue_collapsed = self.side_panel_state.sftp.queue_collapsed;
            self.side_panel_state.sftp = tab.state.clone();
            self.side_panel_state.sftp.host_picker_open = host_picker_open;
            self.side_panel_state.sftp.queue_collapsed = queue_collapsed;
        }
    }
    pub(in crate::shell) fn prune_sidebar_file_sessions(&mut self, valid_session_ids: &HashSet<String>, cx: &App) {
        self.prune_editor_channels(Some(valid_session_ids), cx);
        self.sidebar_files.closed.retain(|id, _| valid_session_ids.contains(id));
        // Explicit targets can outlive their browser while waiting for login.
        // A closed terminal must not leave a target for a later mount of its id.
        self.sidebar_files.transfer_targets.retain(|id, _| valid_session_ids.contains(id));
        self.sftp_state.sidebar.tabs.retain(|browser| valid_session_ids.contains(&browser.id));
        if !valid_session_ids.contains(&self.sftp_state.sidebar.active_tab_id) {
            self.sftp_state.sidebar.active_tab_id.clear();
        }
        if self.sidebar_files.active.as_ref().is_some_and(|id| !valid_session_ids.contains(id)) {
            self.sidebar_files.active = None;
            self.sidebar_files.pending_login = None;
        }
        // Retire file channels before pruning their only owner. The next render
        // cannot discover endpoints whose sidebar listings are already gone.
        let mut retired = Vec::new();
        self.sidebar_files.tabs.retain(|sid, tab| {
            let keep = valid_session_ids.contains(sid);
            if !keep {
                retired.push((tab.key.clone(), tab.remote_channel.clone()));
            }
            keep
        });
        for (key, channel) in retired {
            self.retire_sidebar_endpoint(&key, channel, cx);
        }
    }

    pub(super) fn retire_sidebar_endpoint(
        &mut self,
        key: &str,
        channel: Option<Weak<dyn netcatty_transport::traits::SftpSession>>,
        cx: &App,
    ) {
        let Some(channel) = channel else { return };
        self.sftp_state.forget_directory_cache(key);
        if let Some(endpoint) = self.sftp_controller.release_sidebar_session(key, &channel) {
            TokioRuntime::handle(cx).spawn(async move {
                let _ = endpoint.close().await;
            });
        }
    }
    pub(in crate::shell) fn sidebar_transfer_failed(
        &mut self,
        id: &str,
        attempt: &Weak<ScriptOutputBuffer>,
        error: String,
    ) {
        if let Some(tab) = self
            .sidebar_files
            .tabs
            .get_mut(id)
            .filter(|tab| Weak::ptr_eq(&tab.attempt, attempt))
        {
            tab.state.status_notice = Some(error);
            self.display_sidebar_file_state();
        }
    }
    pub(in crate::shell) fn sidebar_listing_changed(
        &mut self,
        key: &str,
        dir: &str,
        entries: &Arc<Vec<SftpFileEntry>>,
    ) {
        let hidden = self
            .settings_runtime
            .as_ref()
            .is_some_and(|v| v.settings().sftp_show_hidden_files);
        for tab in self
            .sidebar_files
            .tabs
            .values_mut()
            .filter(|t| t.key == key && t.folder == dir)
        {
            tab.apply_entries(dir, entries, hidden);
        }
        self.display_sidebar_file_state();
    }
    pub(in crate::shell) fn should_probe_command_cwd(&self, cx: &App) -> bool {
        let Some(settings) = &self.settings_runtime else { return false; };
        if settings.restore_terminal_cwd() { return true; }

        // As in TerminalLayer.handleCommandSubmitted, follow is decided by the
        // visible file panel, not a parked tab or the shell that just settled.
        let panel = &self.side_panel_state;
        if !panel.open || !panel.has_tool(SidePanelTool::Sftp) {
            return false;
        }
        let Some((owner, source)) = self.sidebar_terminal_source(cx) else { return false; };
        let Some(listing) = self.sidebar_files.tabs.get(&source) else { return false; };
        self.sidebar_follow_enabled(owner, &listing.host_id, listing.pinned_follow)
    }

    pub(in crate::shell) fn sync_sidebar_files(&mut self, cx: &mut Context<Self>) {
        self.prune_editor_channels(None, cx);
        let mut retired = Vec::new();
        // A failed terminal retry must not tear down an independent file login.
        // A separate login remains usable even during an unsuccessful redial.
        let standalone = self.sidebar_files.tabs.iter().filter_map(|(id, tab)| {
            (tab.standalone.is_some() && tab.attached
                && self.workspace_controller.sessions.get_session(id)
                    .is_some_and(|t| t.read(cx).status != netcatty_terminal::SessionStatus::Connected)
                && self.standalone_sidebar_matches(id, tab, cx)).then(|| id.clone())
        }).collect::<HashSet<_>>();
        let mut disconnected = Vec::new();
        self.sidebar_files.tabs.retain(|id, tab| {
            if standalone.contains(id) { return true; }
            let Some(terminal) = self.workspace_controller.sessions.get_session(id) else {
                retired.push((tab.key.clone(), tab.remote_channel.clone()));
                return false;
            };
            let terminal = terminal.read(cx);
            if tab.attached
                && matches!(
                    terminal.status,
                    netcatty_terminal::SessionStatus::Disconnected
                        | netcatty_terminal::SessionStatus::Error
                )
            {
                // Even a same-entity reconnect must rebind after a disconnect.
                tab.attempt = Weak::new();
                disconnected.push(id.clone());
            } else if tab.attached && tab.accepts_terminal_cwd {
                // A mounted but hidden listing still observes concrete OSC 7
                // changes, including A -> B -> A. Only the visible pass below
                // can invalidate on None or schedule navigation.
                tab.observe_follow_cwd(
                    terminal.live_cwd(), terminal.trusted_cwd_for_files().is_some(), false,
                );
            }
            true
        });
        for id in disconnected { self.detach_sidebar_channel(&id, cx); }
        self.sidebar_files.closed.retain(|id, _| self.workspace_controller.sessions.get_session(id).is_some());
        self.sidebar_files.transfer_targets.retain(|id,_| self.workspace_controller.sessions.get_session(id).is_some());
        self.sftp_state
            .sidebar
            .tabs
            .retain(|t| self.sidebar_files.tabs.contains_key(&t.id));
        for (key, channel) in retired {
            self.retire_sidebar_endpoint(&key, channel, cx);
        }
        self.sync_pending_terminal_drops(cx);
        self.park_idle_sidebar_files(cx);
        let panel_visible = self.side_panel_state.open
            && self.side_panel_state.has_tool(SidePanelTool::Sftp);
        if !panel_visible {
            self.sidebar_files.pending_login = None;
            self.interrupt_sidebar_follow();
            return;
        }
        let Some((owner_tab, id)) = self.sidebar_terminal_source(cx)
            .map(|(owner, id)| (owner.to_owned(), id)) else {
            self.interrupt_sidebar_follow();
            self.sftp_state.sidebar.active_tab_id.clear();
            self.side_panel_state.sftp = SftpPanelState::default();
            return;
        };
        let Some(session) = self.workspace_controller.sessions.get_session(&id) else {
            return;
        };
        let Some(attempt) = self
            .workspace_controller
            .sessions
            .get_script_output_buffer(&id)
        else {
            return;
        };
        let switched = self.sidebar_files.active.as_ref() != Some(&id);
        if switched {
            self.move_split_listing(&owner_tab, &id, &attempt, cx);
            self.sidebar_files.pending_login = None;
            self.side_panel_state.sftp.host_picker_open = false;
            self.interrupt_sidebar_follow();
        }
        self.sidebar_files.active = Some(id.clone());
        self.sftp_state.sidebar.active_tab_id = id.clone();
        if switched {
            reset_sidebar_browser_menus(&mut self.sftp_state);
        }
        if switched
            && self
                .sftp_state
                .active_modal
                .as_ref()
                .is_some_and(|m| m.belongs_to_sidebar())
        {
            self.sftp_state.active_modal = None;
        }
        if self.start_ready_terminal_drop(&id, cx) {
            return;
        }
        let session = session.read(cx);
        let offline = session.status != netcatty_terminal::SessionStatus::Connected;
        let target = self.sidebar_files.transfer_targets.get(&id);
        if offline {
            if standalone.contains(&id) && target.is_none_or(|t| t.path.is_none()) {
                self.display_sidebar_file_state();
                return;
            }
            let switching = target.is_some_and(|t| Some(t.host_id.as_str()) != session.host_id.as_deref());
            if !self.can_open_offline_files(&id, session.status, &session.protocol, switching) {
                self.side_panel_state.sftp = SftpPanelState {
                    status_notice: Some("Waiting for terminal connection".into()),
                    ..Default::default()
                };
                return;
            }
        }
        if target.is_none() && (session.protocol.eq_ignore_ascii_case("serial")
            || session.protocol.starts_with("plugin:"))
        {
            self.side_panel_state.sftp = SftpPanelState {
                status_notice: Some("File browsing is unavailable for this connection.".into()),
                ..Default::default()
            };
            return;
        }
        let drop = self.sidebar_files.pending_drops.get(&id).and_then(|queue| queue.front())
            .map(|drop| (drop.key.clone(), drop.host_id.clone(), drop.directory.clone(), drop.options.clone(), drop.connection.clone()));
        let terminal_host = session
            .host_id
            .clone()
            .or_else(|| self.tabs.iter().find(|tab| tab.id == owner_tab).and_then(|tab| tab.host_id.clone()))
            .unwrap_or_else(|| id.clone());
        let host_id = drop.as_ref().map(|(_,host,_,_,_)| host.clone())
            .or_else(|| target.map(|target| target.host_id.clone()))
            .unwrap_or_else(||terminal_host.clone());
        let other_host = host_id != terminal_host;
        let is_local = !other_host && session.protocol.eq_ignore_ascii_case("local");
        let opening_drop = drop.is_some();
        let target_path = drop.as_ref().map(|(_,_,directory,_,_)| directory.clone())
            .or_else(|| target.filter(|_| !is_local)?.path_for(&host_id).map(str::to_owned));
        let saved = self.resolved_session_host(&owner_tab, &host_id);
        let mut selected_endpoint = self.file_panel_endpoint(&id, &host_id, &session.protocol, saved.as_ref(), !other_host);
        if let Some((_, _, _, options, _)) = &drop {
            if options.sudo {
                selected_endpoint.sudo = Some(true);
            }
        }
        let entry = saved
            .as_ref()
            .map(crate::runtime::vault_runtime::domain_host_to_ui);
        let remote = self.workspace_controller.sessions.get_ssh_connection(&id)
            .filter(|_| !offline && !other_host);
        let previous_source = remote.as_ref().and_then(|connection| {
            if drop.is_some() {
                return None;
            }
            if self.sidebar_files.tabs.get(&id).is_some_and(|tab| {
                tab.selected_endpoint != selected_endpoint
                    || (tab.key.contains("#drop=") && !Weak::ptr_eq(&tab.attempt, &Arc::downgrade(&attempt)))
            }) {
                return None;
            }
            let (peer_host, peer_port, peer_user) = connection.peer_endpoint();
            self.sftp_state
                .sidebar
                .tabs
                .iter()
                .find(|browser| browser.id == id && browser.host_id.as_deref() == Some(&host_id))
                .filter(|browser| self.sidebar_files.tabs.get(&id).is_some_and(|t| t.key == browser.fs_key))
                .and_then(|browser| browser.browse_source.as_ref().filter(|source| source.key == browser.fs_key))
                .filter(|source| {
                    source.config.hostname.eq_ignore_ascii_case(peer_host)
                        && source.config.port == peer_port
                        && source.config.username == peer_user
                })
                .cloned()
        });
        let network_device = saved.as_ref().is_some_and(|host| {
            use netcatty_domain::host_tree::{classify_distro_id, DeviceClass};
            crate::chrome::sftp::transfer_center::sftp_requires_dedicated_login(
                host.device_type.as_deref(),
                None,
            ) || classify_distro_id(host.distro.as_deref()) == DeviceClass::NetworkDevice
        });
        let roaming_drop = drop.is_some() && !session.protocol.eq_ignore_ascii_case("ssh");
        let dedicated = offline || other_host || network_device
            || roaming_drop
            || previous_source.as_ref().is_some_and(|source| source.options.single_channel_ssh)
            || remote.as_ref().is_some_and(|conn| !conn.allows_directory_probe());
        let raw_cwd = session.live_cwd().map(str::to_owned);
        let trusted = session.trusted_cwd_for_files().is_some();
        // A dedicated SFTP login changes where the directory is listed, not
        // which terminal supplies it. Never run pwd on the selected file host.
        let accepts_terminal_cwd = !offline && !network_device && !session.is_network_device
            && match session.protocol.as_str() {
                "ssh" => self.ssh_accepts_directory_probe(&id),
                "local" | "mosh" | "et" => true,
                _ => false,
            };
        let wsl = if is_local && cfg!(windows) {
            let launch = match self.workspace_controller.sessions.session_launch_spec(&id) {
                Some(TerminalLaunchSpec::Local(config)) => Some(config),
                _ => None,
            };
            let host = saved.as_ref();
            wsl::Wsl::detect(
                cfg!(windows), &session.protocol, &host_id,
                launch.and_then(|c| c.program.as_deref())
                    .or_else(|| host?.local_shell.as_deref()).unwrap_or_default(),
                launch.map(|c| c.args.as_slice())
                    .or_else(|| host?.local_shell_args.as_deref()).unwrap_or_default(),
                host.and_then(|h| h.local_shell_name.as_deref()),
            )
        } else { None };
        let wsl_initial = wsl.as_ref().and_then(|shell| shell.initial(session.trusted_cwd_for_files()));
        let follow = (!is_local || wsl.is_some()) && accepts_terminal_cwd
            && super::follow::sidebar_follow_host_allowed(&host_id, saved.as_ref(), wsl.is_some())
            && session.display_status() == netcatty_terminal::SessionStatus::Connected
            && self.sidebar_follow_enabled(
                &owner_tab,
                &host_id,
                self.sidebar_files.tabs.get(&id)
                    .filter(|tab| tab.host_id == host_id)
                    .and_then(|tab| tab.pinned_follow),
            );
        let show_hidden = self
            .settings_runtime
            .as_ref()
            .is_some_and(|s| s.settings().sftp_show_hidden_files);
        // Do not retire a temporarily elevated upload's channel while the
        // transfer is still acquiring its lease or writing the selected files.
        if self.sidebar_files.tabs.get(&id).is_some_and(|tab| {
            (drop.is_some() || tab.selected_endpoint != selected_endpoint)
                && (self.editor_open_request.as_ref().is_some_and(|req|
                        req.owner_tab_id == id && req.fs_key == tab.key)
                    || Arc::strong_count(&tab.operations) > 1
                    || self.sftp_controller.has_browse_dependents(&tab.key, &self.sftp_state.transfer_center))
        }) {
            return;
        }
        let busy = self.sidebar_follow_busy(&id);
        // Keep a pending open (and a directory read) in flight, but never reuse
        // an attached listing on the strength of the host ID alone.
        let owner = self.sidebar_files.tabs.get(&id).filter(|tab| {
            !tab.parked && tab.host_id == host_id && tab.selected_endpoint == selected_endpoint
                && (other_host || tab.opened_offline == offline)
                && Weak::ptr_eq(&tab.attempt, &Arc::downgrade(&attempt))
                && drop.as_ref().is_none_or(|(key, _, _, _, _)| tab.key == *key)
        });
        let current = owner.is_some_and(|tab| !tab.attached || self.sidebar_channel_ready(&id, tab));
        // The editor reconnects on save and must still be able to validate its
        // mounted owner. A competing sidebar open would detach that owner.
        if !current && owner.is_some_and(|tab| {
            self.editor_state.modal.as_ref().is_some_and(|m| m.sftp_tab_id == id && m.session_id == tab.key)
                || self.editor_state.tabs.iter().any(|t| t.sftp_tab_id == id && t.session_id == tab.key)
        }) {
            return;
        }
        let start_initial = current && target_path.is_none() && follow && !busy
            && self.sidebar_terminal_controls(cx).1 == Some(true)
            && self.sidebar_files.tabs.get(&id).is_some_and(|tab|
            tab.attached && !tab.follow_loading && !tab.initial_follow_requested
        );
        if let Some(tab) = self.sidebar_files.tabs.get_mut(&id).filter(|_| current) {
            tab.observe_follow_cwd(raw_cwd.as_deref(), trusted, true);
        }
        if start_initial {
            self.probe_sidebar_terminal_directory(&id, true, cx);
            return;
        }
        if let Some(tab) = self.sidebar_files.tabs.get_mut(&id).filter(|_| current)
        {
            use crate::chrome::sftp::follow_cwd::{
                is_sftp_follow_target_path,
                should_follow_terminal_cwd_navigate,
                SftpFollowTerminalCwdContext,
            };
            let cwd = raw_cwd
                .as_deref()
                .filter(|_| trusted && tab.initial_follow_ready)
                .map(|c| tab.resolve_follow_path(c))
                .filter(|s| is_sftp_follow_target_path(s));
            tab.same_terminal_host = !other_host;
            tab.allow_terminal_paths = !offline && !network_device && !other_host;
            tab.accepts_terminal_cwd = accepts_terminal_cwd;
            let hidden_changed = tab.show_hidden != show_hidden && tab.attached;
            if hidden_changed {
                let rows = tab.rows.clone();
                tab.apply_entries(&tab.folder.clone(), &rows, show_hidden);
                if let Some(t) = self.sftp_state.sidebar.tabs.iter_mut().find(|t| t.id == id) {
                    t.show_hidden = show_hidden;
                }
            }
            // A reused split browser must not inherit another shell's folder.
            // Consume the fallback once, giving live reports and explicit paths priority.
            if !follow || cwd.is_some() || target_path.is_some() {
                tab.pending_split_home = false;
            }
            if tab.pending_split_home && tab.initial_follow_ready && tab.attached && !busy && !tab.follow_loading
                && tab.pending_follow_probe.is_none()
            {
                tab.pending_split_home = false;
                if let Some(home) = crate::chrome::sftp::follow_cwd::fallback_follow_path_for_untracked_session(
                    true, tab.home_dir.as_deref(), Some(&tab.folder),
                ) {
                    let guard = (tab.follow_sync_generation, tab.key.clone(), home.clone(),
                        super::transfers::FollowSource::InitialProbe);
                    self.list_sidebar_directory_inner(&id, home, Some(guard), cx);
                    if switched || hidden_changed {
                        self.display_sidebar_file_state();
                    }
                    return;
                }
            }
            let (next, follow_attempt) = if target_path.is_some() && tab.attached {
                // File drops own a separate exact-channel barrier. Never
                // consume an unrelated transfer target on their behalf.
                let next = if opening_drop {
                    None
                } else {
                    tab.take_initial_location(
                        self.sftp_state.sidebar.tabs.iter().find(|browser| browser.id == id),
                        self.sidebar_files.transfer_targets.get_mut(&id),
                    ).filter(|path| *path != tab.folder || tab.follow_loading)
                };
                (next, None)
            } else if follow && tab.attached && panel_visible && !tab.follow_loading
                && cwd.as_deref() == Some(tab.folder.as_str())
            {
                // A terminal report for the current folder is already handled.
                // Manual browsing should stick until a different report arrives.
                tab.handled_follow = Some(crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock {
                    connection_id: tab.key.clone(),
                    terminal_cwd: tab.folder.clone(),
                });
                tab.blocked_follow = None;
                (None, None)
            } else if should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
                follow_enabled: follow,
                is_visible: panel_visible,
                terminal_cwd: cwd.as_deref(),
                current_path: Some(tab.folder.as_str()),
                connection_id: Some(tab.key.as_str()),
                has_active_work: tab.follow_loading || tab.pending_follow_probe.is_some() || busy,
                is_connected: tab.attached,
                blocked_follow: tab.blocked_follow.as_ref(),
                handled_follow: tab.handled_follow.as_ref(),
            }) {
                let sync_gen = tab.follow_sync_generation;
                let conn_key = tab.key.clone();
                (cwd.clone(), cwd.map(|c| (sync_gen, conn_key, c)))
            } else {
                (None, None)
            };
            if let Some(path) = next {
                if let Some((sync_gen, conn_key, expected_cwd)) = follow_attempt {
                    self.list_sidebar_directory_follow(&id, path, sync_gen, conn_key, expected_cwd, cx);
                } else {
                    self.list_sidebar_directory(&id, path, cx);
                }
            }
            if switched || hidden_changed {
                self.display_sidebar_file_state();
            }
            return;
        }
        if !offline && !other_host && !is_local && session.protocol == "ssh" && remote.is_none() {
            self.side_panel_state.sftp = SftpPanelState {
                status_notice: Some("Waiting for authenticated SSH session".into()),
                ..Default::default()
            };
            return;
        }
        let terminal_host_id = session.host_id.clone();
        let label = entry.as_ref().filter(|_|other_host).map_or_else(||session.label.clone(),|host|host.label.clone());
        if !is_local && (offline || other_host || session.protocol != "ssh")
            && self.wait_for_matching_ssh(&selected_endpoint, cx)
        {
            self.side_panel_state.sftp = SftpPanelState {
                status_notice: Some("Waiting for authenticated SSH session".into()),
                ..Default::default()
            };
            return;
        }
        let explicit_initial = target_path.is_some();
        let initial = if opening_drop {
            target_path
        } else {
            // Read the latest explicit path only once login has succeeded.
            // A newer target may replace it while the channel is opening.
            self.sidebar_files.tabs.get_mut(&id).and_then(|tab| {
                if is_local {
                    return (tab.selected_endpoint == selected_endpoint && !tab.folder.is_empty())
                        .then(|| tab.folder.clone());
                }
                tab.paths.recall(&selected_endpoint)
            }).or_else(|| self.sidebar_files.closed.get_mut(&id)?.paths.recall(&selected_endpoint))
                .or(wsl_initial)
        };
        let mut key = if is_local {
            LOCAL_FS_KEY.to_owned()
        } else if let Some((key,_,_,_,_)) = &drop {
            key.clone()
        } else if let Some(source) = &previous_source {
            source.key.clone()
        } else {
            let endpoint = entry
                .as_ref()
                .map(|host| self.sftp_endpoint_key(host))
                .unwrap_or_else(|| format!("host:{host_id}"));
            let key = format!("{endpoint}#sidebar={id}");
            // A split peer may still own the original browser after detaching.
            if self.sidebar_files.tabs.iter().any(|(other, tab)| other != &id && tab.key == key) {
                format!("{endpoint}#split={}#sidebar={id}", uuid::Uuid::new_v4())
            } else {
                key
            }
        };
        let request = uuid::Uuid::new_v4();
        // A late picker result from the closed terminal must not match this login.
        if offline {
            key = format!("{key}#independent={request}");
        } else if !is_local && !other_host && !opening_drop && self.sidebar_files.tabs.get(&id)
            .is_some_and(|tab| tab.opened_offline || !Weak::ptr_eq(&tab.attempt, &Arc::downgrade(&attempt)))
        {
            // A reconnect can return to the same endpoint after an independent
            // login. Never resurrect the pre-disconnect browser identity.
            key = format!("{key}#rebind={request}");
        }
        let reopened = self.sidebar_files.tabs.get_mut(&id).filter(|tab| {
            tab.parked && tab.key == key && tab.selected_endpoint == selected_endpoint
                && Weak::ptr_eq(&tab.attempt, &Arc::downgrade(&attempt))
        });
        let preserve_browser = reopened.is_some();
        let mut reopened_encoding = None;
        if let Some(tab) = reopened {
            tab.parked = false;
            tab.opened_offline = offline;
            tab.open_error = None;
            tab.split_transport = None;
            tab.request = request;
            tab.show_hidden = show_hidden;
            tab.state.status_notice = Some("Opening files…".into());
        } else {
            if !self.retain_sidebar_editor(&id) {
                if let Some(old) = self.sidebar_files.tabs.get(&id) {
                    self.retire_sidebar_endpoint(&old.key.clone(), old.remote_channel.clone(), cx);
                }
            }
            // A previous transfer can still be reading this key. Leave it
            // registered until its last lease ends, even across a fast reopen.
            if !is_local && !opening_drop && (self.sidebar_files.editor_key_reserved(&key)
                || self.sftp_controller.session_leases().is_soft_closed(&key)) {
                key = format!("{key}#reopen={request}");
            }
            if let Some(browser) = self.sftp_state.sidebar.tabs.iter_mut()
                .find(|browser| browser.id == id && browser.fs_key != key)
            {
                browser.browse_source = None;
            }
            // Directory memory survives a panel close, but never a terminal close.
            let mut closed = self.sidebar_files.closed.remove(&id);
            let mut detector = None;
            if let Some(saved) = closed.as_mut().filter(|saved| {
                drop.is_none() && saved.endpoint == selected_endpoint
                    && Weak::ptr_eq(&saved.attempt, &Arc::downgrade(&attempt))
            }) {
                reopened_encoding = saved.encoding;
                detector = saved.detector.take();
            }
            let paths = self.sidebar_files.tabs.get_mut(&id)
                .map(|tab| std::mem::take(&mut tab.paths))
                .or_else(|| closed.map(|saved| saved.paths)).unwrap_or_default();
            self.sidebar_files.tabs.insert(
                id.clone(),
                Listing {
                    opened_offline: offline,
                    open_error: None,
                    standalone: None,
                    split_transport: None,
                    paths,
                    selected_endpoint,
                    remote_channel: None,
                    last_location: None,
                    retention: retention::Retention::Mounted,
                    parked: false,
                    parked_encoding: detector,
                    operations: Arc::default(),
                    request,
                    attempt: Arc::downgrade(&attempt),
                    key: key.clone(),
                    host_id: host_id.clone(),
                    label,
                    folder: String::new(),
                    home_dir: None,
                    wsl,
                    pinned_follow: saved.as_ref().and_then(|host| host.sftp_follow_terminal_cwd),
                    pending_split_home: false,
                    pending_live_target: None,
                    follow_sync_generation: 0,
                    follow_last_cwd: raw_cwd,
                    follow_last_trusted: trusted,
                    handled_follow: None,
                    blocked_follow: None,
                    follow_loading: false,
                    initial_follow_requested: explicit_initial,
                    // A transfer or explicit location wins over the directory
                    // already reported before the browser was opened.
                    initial_follow_ready: false,
                    pending_follow_probe: None,
                    rows: Arc::default(),
                    attached: false,
                    same_terminal_host: !other_host,
                    allow_terminal_paths: !offline && !network_device && !other_host,
                    accepts_terminal_cwd,
                    show_hidden,
                    state: SftpPanelState {
                        status_notice: Some("Opening files…".into()),
                        ..Default::default()
                    },
                },
            );
        }
        self.display_sidebar_file_state();
        // A reopened browser keeps the source used by its still-matching terminal.
        // A fresh browser reads the selected host settings.
        let mut browse_source = None;
        let route = if is_local {None} else {
            let requested = if drop.is_some() && !dedicated {
                self.workspace_controller.sessions.session_launch_spec(&id)
                    .and_then(TerminalLaunchSpec::ssh_config).cloned()
            } else if let Some(source) = &previous_source {
                let mut config = source.config.clone();
                self.apply_sftp_reconnect_verification(&mut config);
                Some(config)
            } else {
                match &entry {
                    Some(entry) => self.sftp_ssh_config(entry, &owner_tab),
                    None if !offline && !other_host => self.workspace_controller.sessions.session_launch_spec(&id)
                        .and_then(TerminalLaunchSpec::ssh_config).cloned(),
                    None => None,
                }
            };
            let source = requested.ok_or_else(|| netcatty_transport::TransportError::Connect("No SSH connection available for this host".into())).and_then(|mut cfg| {
                if !other_host {
                    self.workspace_controller.sessions.apply_session_logins_for_files(&id, &mut cfg);
                }
                if ((opening_drop && dedicated) || (offline && !other_host))
                    && !self.workspace_controller.sessions.session_launch_spec(&id)
                    .is_some_and(|spec| transfer_target::matches_dedicated_drop_route(spec, &cfg))
                {
                    return Err(netcatty_transport::TransportError::Connect(
                        if offline { "The SSH route changed after the terminal disconnected" }
                        else { "The SSH route changed after the terminal file drop" }.into(),
                    ));
                }
                let connection = if dedicated {
                    None
                } else if let Some((_, _, _, _, origin)) = &drop {
                    let exact = remote.filter(|c| origin.as_ref().is_some_and(|live| Weak::ptr_eq(live, &Arc::downgrade(c))));
                    Some(exact.ok_or_else(|| netcatty_transport::TransportError::Connect("Original SSH session no longer matches the file drop".into()))?)
                } else {
                    let known = self.workspace_controller.sessions.host_key_store().records_for_reuse();
                    remote.filter(|c| c.can_reuse_for(&cfg, &known, netcatty_transport::ssh::pool::ReuseKind::Channel))
                };
                let mut options = drop.as_ref().map(|(_,_,_,options,_)| options.clone()).unwrap_or_else(|| previous_source.as_ref().map_or_else(
                    || Self::sftp_open_options(saved.as_ref(), saved.as_ref().and_then(|h| h.sftp_encoding).unwrap_or(SftpFilenameEncoding::Auto), &cfg),
                    |source| source.options.clone(),
                ));
                // Parking closes the channel, not the pane. Reopen with
                // its live codec, including hosts reached via a dedicated login.
                // A new host or drop uses its own connection options.
                if let Some(encoding) = reopened_encoding {
                    options.encoding = encoding;
                } else if drop.is_none() && (preserve_browser || previous_source.is_some()) {
                    if let Some(tab) = self.sftp_state.sidebar.tabs.iter()
                        .find(|tab| tab.id == id && tab.fs_key == key)
                    {
                        options.encoding = tab.encoding.to_transport();
                    }
                }
                browse_source = Some(Arc::new(crate::chrome::sftp::state::SftpBrowseSource {
                    key: key.clone(), config: cfg.clone(), lifetime: Default::default(),
                    options,
                }));
                Ok((cfg, connection))
            });
            // Only a separate SSH login can survive its terminal going away.
            // A drop-specific route always belongs to the exact upload attempt.
            let independent = drop.is_none() && source.as_ref().is_ok_and(|(_, conn)| conn.is_none());
            if let Some(tab) = self.sidebar_files.tabs.get_mut(&id) {
                tab.standalone = self.workspace_controller.sessions.mount_sequence(&id)
                    .filter(|_| independent)
                    .map(|mount| StandaloneOwner {
                        mount, workspace: owner_tab.clone(), terminal_host: terminal_host_id,
                    });
            }
            Some(self.connect_file_route(host_id, source.map(Some), None, None, cx))
        };
        let controller = self.sftp_controller.clone();
        let options = browse_source.as_ref().map(|source| source.options.clone());
        let rt = TokioRuntime::handle(cx);
        let job = rt.spawn(async move {
            let (files, remote_protocol) = if is_local {
                (controller.session(LOCAL_FS_KEY)?, None)
            } else {
                let conn = match route.ok_or_else(|| anyhow::anyhow!("No SSH connection available for this host"))?.await? {
                    DesktopRoute::Ssh(conn) => conn,
                    DesktopRoute::Direct | DesktopRoute::Proxy(_) => anyhow::bail!("SSH connection unavailable"),
                };
                let fingerprint = conn.endpoint_fingerprint().to_owned();
                let options = options.ok_or_else(|| anyhow::anyhow!("SSH file options unavailable"))?;
                let (remote, protocol) = open_sftp_or_scp(conn, options).await?;
                (remote, Some((fingerprint, protocol)))
            };
            // A remembered path is a starting directory, not the account's home.
            let home = match files.home_dir().await {
                Ok(home) => home,
                Err(_) if !is_local => "/".to_owned(),
                Err(error) => return Err(error.into()),
            };
            let path = initial.unwrap_or_else(|| home.clone());
            Ok::<_, anyhow::Error>((files, remote_protocol, (path, home)))
        });
        cx.spawn(async move |this, cx| {
            let mut result = Some(job.await.map_err(anyhow::Error::from).and_then(|r| r));
            let _ = this.update(cx, |s, cx| {
                // Host, focus or panel ownership can change during the channel open.
                // Recheck the queue before the completion can start an upload.
                if s.sidebar_files.pending_drops.contains_key(&id) {
                    s.sync_pending_terminal_drops(cx);
                }
                let obsolete_drop = opening_drop && !s.sidebar_files.pending_drops.get(&id)
                    .and_then(|queue| queue.front()).is_some_and(|drop| drop.key == key);
                let Some(tab) = s
                    .sidebar_files
                    .tabs
                    .get_mut(&id)
                    .filter(|t| t.request == request)
                else {
                    return;
                };
                if !s
                    .workspace_controller
                    .sessions
                    .get_script_output_buffer(&id)
                    .is_some_and(|live| Weak::ptr_eq(&tab.attempt, &Arc::downgrade(&live)))
                {
                    return;
                }
                // A cancelled upload may have requested an elevated channel.
                // Let the unused-result cleanup close it without publishing it.
                if obsolete_drop {
                    tab.attempt = Weak::new();
                    cx.notify();
                    return;
                }
                match result.take().expect("one sidebar completion") {
                    Ok((files, remote_protocol, (path, home))) => {
                        if let Some((fingerprint, protocol)) = remote_protocol {
                            // Only the same terminal attempt, endpoint and pane can
                            // consume the parked detector. New listings start fresh.
                            if preserve_browser || reopened_encoding.is_some() {
                                if let (Some(saved), Some(codec)) = (tab.parked_encoding.take(), files.filename_detector()) {
                                    codec.restore_parked_directory(saved);
                                }
                            }
                            tab.remote_channel = Some(Arc::downgrade(&files));
                            s.sftp_controller.register_ssh_filesystem(&key, fingerprint, files, protocol);
                        }
                        let navigation = !is_local && !opening_drop
                            && s.sidebar_files.pending_drops.get(&id).is_none_or(|queue| queue.is_empty());
                        let path = s.sidebar_files.transfer_targets.get(&id)
                            .filter(|_| navigation)
                            .and_then(|target| target.path_for(&tab.host_id))
                            .map(str::to_owned).unwrap_or(path);
                        if let Some(browser) = s.sftp_state.sidebar.tabs.iter_mut().find(|t|
                            preserve_browser && t.id == id && t.fs_key == tab.key
                                && t.host_id.as_deref() == Some(tab.host_id.as_str()) && t.is_local == is_local
                        ) {
                            browser.show_hidden = tab.show_hidden;
                            browser.connection_status = crate::chrome::sftp::state::ConnectionStatus::Connected;
                        } else {
                            let mut browser = crate::chrome::sftp::state::make_tab(
                                &id,
                                &tab.label,
                                is_local,
                                Some(tab.host_id.clone()),
                                &tab.key,
                                &path,
                                tab.show_hidden,
                            );
                            browser.home_path = home.clone();
                            browser.connection_status =
                                crate::chrome::sftp::state::ConnectionStatus::Connected;
                            let display = &mut s.sftp_state.display;
                            if let Some(settings) = &s.settings_runtime {
                                display.default_tree = settings.settings().sftp_default_view_mode == "tree";
                            }
                            let browser = display.initialize(browser);
                            s.sftp_state.sidebar.tabs.retain(|t| t.id != id);
                            s.sftp_state.sidebar.tabs.push(browser);
                        }
                        if let Some(browser) = s.sftp_state.sidebar.tabs.iter_mut().find(|t| t.id == id) {
                            if let Some(source) = &browse_source {
                                browser.encoding = crate::chrome::sftp::state::SftpEncoding::from_host(
                                    Some(source.options.encoding),
                                );
                            }
                            browser.browse_source = browse_source;
                        }
                        if s.sftp_state.sidebar.active_tab_id == id {
                            reset_sidebar_browser_menus(&mut s.sftp_state);
                        }
                        tab.attached = true;
                        if navigation {
                            tab.take_initial_location(
                                s.sftp_state.sidebar.tabs.iter().find(|browser| browser.id == id),
                                s.sidebar_files.transfer_targets.get_mut(&id),
                            );
                        }
                        tab.folder = path.clone();
                        if tab.home_dir.is_none() {
                            tab.home_dir = Some(home.clone());
                        }
                        if !s.start_ready_terminal_drop(&id, cx) {
                            s.list_sidebar_with_fallback(&id, path, None, (!is_local).then_some(home), cx);
                        }
                    }
                    Err(e) => {
                        tab.open_error = Some(e.to_string());
                        tab.state.status_notice.clone_from(&tab.open_error);
                        if let Some(queue) = s.sidebar_files.pending_drops.get_mut(&id) {
                            if queue.front().is_some_and(|drop| drop.key == key) {
                                queue.pop_front();
                                s.report_terminal_drop_cancelled(cx);
                            }
                        }
                        if let Some(t) = s.sftp_state.sidebar.tabs.iter_mut().find(|t| t.id == id) {
                            t.restore_directory();
                        }
                    }
                }
                s.display_sidebar_file_state();
                cx.notify();
            });
            if let Some(Ok((files, _, _))) = result {
                if !is_local {
                    rt.spawn(async move { let _ = files.close().await; });
                }
            }
        })
        .detach();
    }
}
