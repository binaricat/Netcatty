use super::*;
use netcatty_transport::{traits::SftpSession, TransportError};

#[cfg(test)]
#[path = "listing_failure_tests.rs"]
mod listing_failure_tests;

fn listing_lost_session(error: &TransportError) -> bool {
    // A cancelled publication means a newer channel owns the key.
    !matches!(error, TransportError::Cancelled)
        && crate::runtime::sftp_runtime::mutation_session_lost(error)
}

fn failed_listing_is_current(
    controller: &LiveSftpController,
    key: &str,
    owner: Option<&Weak<dyn SftpSession>>,
    request_channel: Option<&Weak<dyn SftpSession>>,
) -> bool {
    let (Some(owner), Some(channel)) = (owner, request_channel) else { return false };
    key != LOCAL_FS_KEY && Weak::ptr_eq(owner, channel)
        && controller.session(key).is_ok_and(|live| Weak::ptr_eq(channel, &Arc::downgrade(&live)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FollowSource {
    /// Continuous updates must still have a live terminal report at completion.
    Live,
    /// The first-open backend probe can supply the only available path.
    InitialProbe,
    Manual,
}

impl NetcattyShell {
    pub(in crate::shell) fn list_sidebar_directory(
        &mut self,
        id: &str,
        path: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.sidebar_files.tabs.get_mut(id) {
            tab.pending_split_home = false;
            // An explicit navigation supersedes an in-flight live report. Do
            // not replay that same report after publishing the user's folder.
            if let Some((generation, terminal_cwd)) = tab.pending_live_target.take() {
                if tab.follow_loading && generation == tab.follow_sync_generation {
                    tab.handled_follow = Some(crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock {
                        connection_id: tab.key.clone(),
                        terminal_cwd,
                    });
                }
            }
        }
        self.list_sidebar_directory_inner(id, path, None, cx);
    }

    pub(super) fn list_sidebar_directory_follow(
        &mut self,
        id: &str,
        path: String,
        sync_generation: u64,
        expected_connection_id: String,
        expected_terminal_cwd: String,
        cx: &mut Context<Self>,
    ) {
        self.list_sidebar_directory_inner(
            id,
            path,
            Some((sync_generation, expected_connection_id, expected_terminal_cwd, FollowSource::Live)),
            cx,
        );
    }

    pub(super) fn list_sidebar_directory_inner(
        &mut self,
        id: &str,
        path: String,
        follow_guard: Option<(u64, String, String, FollowSource)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.sidebar_files.tabs.get_mut(id) {
            tab.pending_live_target = match &follow_guard {
                Some((generation, _, cwd, FollowSource::Live)) => Some((*generation, cwd.clone())),
                _ => None,
            };
        }
        self.list_sidebar_with_fallback(id, path, follow_guard, None, cx);
    }

    pub(super) fn list_sidebar_with_fallback(
        &mut self,
        id: &str,
        path: String,
        follow_guard: Option<(u64, String, String, FollowSource)>,
        fallback_home: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let observation = follow_guard.as_ref()
            .and_then(|_| self.sidebar_cwd_observation(id, cx));
        let Some(tab) = self.sidebar_files.tabs.get_mut(id) else {
            return;
        };
        let request = uuid::Uuid::new_v4();
        tab.request = request;
        if follow_guard.is_none() {
            // Manual navigation invalidates any in-flight follow sync.
            if let Some(browser) = self.sftp_state.sidebar.tabs.iter_mut().find(|t| t.id == id) {
                browser.listing_request = Some(request);
            }
            tab.pending_follow_probe = None;
            tab.follow_sync_generation = tab.follow_sync_generation.wrapping_add(1);
        }
        tab.follow_loading = true;
        let quiet = follow_guard.as_ref().is_some_and(|guard| guard.3 != FollowSource::Manual);
        if !quiet {
            tab.state.status_notice = Some("Loading files…".into());
        }
        let key = tab.key.clone();
        let id = id.to_owned();
        // Bind the read before yielding. A reconnect can reuse the filesystem key.
        let channel = self.sftp_controller.session(&key);
        let request_channel = channel.as_ref().ok().map(Arc::downgrade);
        let task = TokioRuntime::handle(cx).spawn(async move {
            let channel = channel?;
            let mut target = path;
            let mut result = LiveSftpController::read_listing(&target, channel.clone()).await;
            // Only an initial browse may recover from a stale directory.
            // Manual navigation and upload destinations must stay exact.
            if let Some(home) = fallback_home {
                for candidate in [home, "/".to_owned()] {
                    if result.as_ref().err().is_none_or(listing_lost_session) {
                        break;
                    }
                    if candidate == target {
                        continue;
                    }
                    target = candidate;
                    result = LiveSftpController::read_listing(&target, channel.clone()).await;
                }
            }
            result.map(|entries| (target, channel, entries))
        });
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r.map_err(anyhow::Error::from));
            let _ = this.update(cx, |s, cx| {
                // A split focus change can move a browser while its directory is
                // loading. Only that exact request and channel may follow it.
                let id = if s.sidebar_files.tabs.get(&id).is_some_and(|t| t.request == request) {
                    id
                } else if let Some((next, _)) = s.sidebar_files.tabs.iter()
                    .find(|(_, tab)| tab.key == key && tab.request == request)
                {
                    next.clone()
                } else {
                    return;
                };
                let source_changed = observation.is_some_and(|(entity, revision)| {
                    let Some((current, latest)) = s.sidebar_cwd_observation(&id, cx) else {
                        return true;
                    };
                    // A live follow also checks the resolved path below, so
                    // identical repeated OSC 7 reports must not starve it.
                    current != entity || (latest != revision && follow_guard.as_ref()
                        .is_some_and(|guard| guard.3 != FollowSource::Live))
                });
                let live_cwd = s
                    .workspace_controller
                    .sessions
                    .get_session(&id)
                    .and_then(|sess| sess.read(cx).trusted_cwd_for_files().map(str::to_owned));
                // The selected host or its launch overrides can change while
                // the listing is pending. Recheck eligibility as well as preference.
                let (origin_active, live_follow) = if follow_guard.is_some() {
                    s.sidebar_terminal_controls(cx)
                } else {
                    (false, None)
                };
                let live_active_session = s.sidebar_files.active.clone();
                let busy = quiet && s.sidebar_follow_busy(&id);
                let Some(tab) = s
                    .sidebar_files
                    .tabs
                    .get_mut(&id)
                    .filter(|t| t.request == request && t.key == key)
                else {
                    return;
                };
                tab.follow_loading = false;
                tab.pending_live_target = None;
                if let Some((sync_gen, ref expected_conn, ref expected_cwd, source)) = follow_guard {
                    let manual = source == FollowSource::Manual;
                    use crate::chrome::sftp::follow_cwd::{
                        should_apply_follow_terminal_cwd_sync_result,
                        SftpFollowTerminalCwdSyncResultContext,
                    };
                    let live_cwd = live_cwd.as_deref().map(|cwd| tab.resolve_follow_path(cwd));
                    if busy || source_changed || !should_apply_follow_terminal_cwd_sync_result(
                        &SftpFollowTerminalCwdSyncResultContext {
                            sync_generation: sync_gen,
                            current_generation: tab.follow_sync_generation,
                            follow_enabled: manual || live_follow == Some(true),
                            can_follow: tab.attached && origin_active && (manual || tab.accepts_terminal_cwd),
                            expected_session_id: Some(Some(id.as_str())),
                            live_session_id: Some(live_active_session.as_deref()),
                            expected_connection_id: Some(Some(expected_conn.as_str())),
                            live_connection_id: Some(Some(tab.key.as_str())),
                            pane_connection_id: Some(Some(tab.key.as_str())),
                            expected_terminal_cwd: (!manual).then_some(Some(expected_cwd.as_str())),
                            live_terminal_cwd: live_cwd.as_deref(),
                            require_live_terminal_cwd: source == FollowSource::Live,
                        },
                    ) {
                        // The request ID still matches, but a session change
                        // invalidated the target. Do not clear a newer notice.
                        if manual && tab.state.status_notice.as_deref() == Some("Loading files…") {
                            tab.state.status_notice = None;
                            if live_active_session.as_deref() == Some(id.as_str()) {
                                s.display_sidebar_file_state();
                            }
                        }
                        // A newer trusted cwd may have arrived while the old
                        // listing kept automatic navigation busy.
                        cx.notify();
                        return;
                    }
                }
                let result = result.and_then(|(path, channel, entries)| {
                    s.sftp_controller.publish_listing(&key, &path, &channel, &entries)?;
                    Ok((path, entries))
                });
                match result {
                    Ok((path, entries)) => {
                        if tab.key != LOCAL_FS_KEY && tab.attached {
                            tab.paths.remember(&tab.selected_endpoint, &path);
                        }
                        tab.apply_entries(
                            &path,
                            &entries,
                            s.settings_runtime
                                .as_ref()
                                .is_some_and(|v| v.settings().sftp_show_hidden_files),
                        );
                        if let Some((_, expected_conn, expected_cwd, source)) = follow_guard {
                            if source == FollowSource::Manual {
                                tab.blocked_follow = None;
                            }
                            tab.handled_follow = Some(
                                crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock {
                                    connection_id: expected_conn,
                                    terminal_cwd: expected_cwd,
                                },
                            );
                        }
                        if crate::chrome::sftp::follow_cwd::should_clear_blocked_follow_on_reach(
                            tab.blocked_follow.as_ref(),
                            Some(tab.key.as_str()),
                            Some(path.as_str()),
                            false,
                        ) {
                            tab.handled_follow = tab.blocked_follow.take();
                        }
                        if let Some(browser) =
                            s.sftp_state.sidebar.tabs.iter_mut().find(|t| t.id == id)
                        {
                            browser.navigate_to(&path);
                            browser.confirm_directory();
                        }
                        s.sftp_state.set_directory_entries(&tab.key, &path, entries);
                    }
                    Err(e) => {
                        // An independent file channel can die while the terminal stays
                        // connected. Retire only the failed login, even for quiet follow.
                        if tab.attached && key != LOCAL_FS_KEY && tab.remote_channel.is_some()
                            && e.downcast_ref::<TransportError>().is_some_and(listing_lost_session)
                        {
                            if !failed_listing_is_current(
                                &s.sftp_controller, &key, tab.remote_channel.as_ref(), request_channel.as_ref(),
                            ) {
                                // Do not roll back the new owner's path or display a stale error.
                                cx.notify();
                                return;
                            }
                            tab.state.status_notice = Some(e.to_string());
                            s.detach_sidebar_channel(&id, cx);
                            s.display_sidebar_file_state();
                            cx.notify();
                            return;
                        }
                        if let Some((_, expected_conn, expected_cwd, _)) = follow_guard
                            .filter(|guard| guard.3 != FollowSource::Manual)
                        {
                            tab.blocked_follow = Some(
                                crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock {
                                    connection_id: expected_conn,
                                    terminal_cwd: expected_cwd,
                                },
                            );
                        }
                        if quiet {
                            return;
                        }
                        tab.state.status_notice = Some(e.to_string());
                        if let Some(t) = s.sftp_state.sidebar.tabs.iter_mut().find(|t| t.id == id) {
                            t.restore_directory();
                        }
                    }
                }
                s.display_sidebar_file_state();
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::shell) fn handle_sidebar_file_action(
        &mut self,
        action: &SidePanelAction,
        cx: &mut Context<Self>,
    ) -> bool {
        use SidePanelAction::*;
        if matches!(action, SftpGoToTerminalDirectory | SftpToggleTerminalDirectoryFollow) {
            if let Some(id) = self.sidebar_files.active.clone() {
                if matches!(action, SftpGoToTerminalDirectory) {
                    self.probe_sidebar_terminal_directory(&id, false, cx);
                } else {
                    self.toggle_sidebar_follow(&id, cx);
                }
            }
            return true;
        }
        if matches!(action, SftpToggleHostPicker | SftpToggleQueueCollapsed) {
            self.side_panel_state.apply(action.clone());
            cx.notify();
            return true;
        }
        if let SftpSwitchHost(host_id) = action {
            self.side_panel_state.apply(action.clone());
            if let Some(id) = self.sidebar_files.active.clone() {
                match host_id {
                    Some(hid) => {
                        self.sidebar_files.transfer_targets.insert(
                            id,
                            transfer_target::Navigation {
                                host_id: hid.clone(),
                                path: None,
                            },
                        );
                    }
                    None => {
                        self.sidebar_files.transfer_targets.remove(&id);
                    }
                }
                self.sync_sidebar_files(cx);
                cx.notify();
            }
            return true;
        }
        if !matches!(
            action,
            SftpSelectEntry(_)
                | SftpNavigateParent
                | SftpNavigateHome
                | SftpOpenEntry(_)
                | SftpRefresh
                | SftpUpload
                | SftpDownload(_)
        ) {
            return false;
        }
        let Some(id) = self.sidebar_files.active.clone() else {
            return true;
        };
        if !self.sidebar_source_available(&id, cx)
            && !(matches!(action, SftpRefresh) && self.can_retry_offline_files(&id, cx))
        {
            return true;
        }
        let Some(tab) = self.sidebar_files.tabs.get_mut(&id) else {
            return true;
        };
        if !tab.attached {
            if matches!(action, SftpRefresh) {
                // Invalidate the failed open without dropping this pane's
                // confirmed history for other endpoints.
                tab.attempt = Weak::new();
                self.sync_sidebar_files(cx);
                cx.notify();
            }
            return true;
        }
        match action {
            SftpSelectEntry(name) => {
                if tab.rows.iter().any(|e| e.name == *name) {
                    tab.state.selected_entry = Some(name.clone());
                }
            }
            SftpNavigateParent | SftpNavigateHome | SftpRefresh => {
                let path = match action {
                    SftpRefresh => tab.folder.clone(),
                    SftpNavigateHome => tab.home_dir.clone().unwrap_or_else(|| "/".into()),
                    _ => parent_posix_path(&tab.folder),
                };
                self.list_sidebar_directory(&id, path, cx);
            }
            SftpOpenEntry(name) => {
                let Some(item) = tab.rows.iter().find(|e| e.name == *name) else {
                    return true;
                };
                let path = join_posix_path(&tab.folder, name);
                if item.is_navigable_dir() {
                    self.list_sidebar_directory(&id, path, cx);
                } else {
                    let req = OpenEditorRequest {
                        title: name.clone(),
                        path,
                        host_label: tab.label.clone(),
                        fs_key: tab.key.clone(),
                        owner_tab_id: id.clone(),
                        host_id: tab.host_id.clone(),
                        size: item.size,
                        encoding: self.sftp_state.sidebar.active_tab()
                            .filter(|browser| browser.id == id && browser.fs_key == tab.key)
                            .map_or("UTF-8", |browser| browser.text_encoding)
                            .into(),
                    };
                    if self.settings_runtime.as_ref().is_some_and(|runtime| {
                        runtime.settings().sftp_double_click_behavior == "transfer"
                    }) {
                        return self
                            .handle_sidebar_file_action(&SftpDownload(Some(name.clone())), cx);
                    }
                    self.open_sftp_editor(req, true, cx);
                }
            }
            SftpUpload | SftpDownload(_) => {
                let key = tab.key.clone();
                let attempt = tab.attempt.clone();
                let upload = matches!(action, SftpUpload).then(|| (tab.folder.clone(), false));
                let sources = match action {
                    SftpDownload(Some(name)) => vec![join_posix_path(&tab.folder, name)],
                    SftpDownload(None) => self.sftp_state.selected_paths(SftpPaneSide::Sidebar),
                    _ => vec![],
                };
                if upload.is_some() || !sources.is_empty() {
                    self.sidebar_file_picker(id, attempt, key, upload, sources, cx);
                }
            }
            _ => unreachable!(),
        }
        self.display_sidebar_file_state();
        cx.notify();
        true
    }
}

