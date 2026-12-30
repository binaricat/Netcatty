use super::*;
use std::time::Duration;

const HISTORY_TTL: Duration = Duration::from_secs(10 * 60);

// Only retain directory and filename metadata, never rows or login material.
pub(super) struct ReopenState {
    pub paths: path_memory::EndpointPaths,
    pub endpoint: FilePanelEndpoint,
    pub attempt: Weak<ScriptOutputBuffer>,
    pub encoding: Option<SftpFilenameEncoding>,
    pub detector: Option<netcatty_transport::sftp::ParkedFilenameEncoding>,
}

pub(super) enum Retention {
    Mounted,
    Busy,
    Waiting { _timer: gpui_kit::Task<()> },
}

impl Listing {
    pub(super) fn observe_follow_cwd(&mut self, cwd: Option<&str>, trusted: bool, visible: bool) {
        use crate::chrome::sftp::follow_cwd::should_invalidate_follow_bookkeeping_on_cwd_change;
        let trust_changed = cwd.is_some() && self.follow_last_trusted != trusted;
        if !trust_changed && !should_invalidate_follow_bookkeeping_on_cwd_change(
            cwd, self.follow_last_cwd.as_deref(), visible,
        ) {
            return;
        }
        self.follow_sync_generation = self.follow_sync_generation.wrapping_add(1);
        self.handled_follow = None;
        self.blocked_follow = None;
        self.follow_last_cwd = cwd.map(str::to_owned);
        self.follow_last_trusted = trusted;
        if trusted && cwd.is_some() {
            self.initial_follow_ready = true;
        }
    }
}

impl NetcattyShell {
    pub(super) fn interrupt_sidebar_follow(&mut self) {
        let Some(previous) = self.sidebar_files.active.take() else { return };
        if let Some(tab) = self.sidebar_files.tabs.get_mut(&previous) {
            // Dropping the attempt ID also cancels any queued retry. Keep
            // initial_follow_requested set while the owner is still open.
            tab.pending_follow_probe = None;
            tab.follow_sync_generation = tab.follow_sync_generation.wrapping_add(1);
        }
    }

    pub(super) fn park_idle_sidebar_files(&mut self, cx: &mut Context<Self>) {
        let panel = &self.side_panel_state;
        let mounted = panel.mounted_tabs_by_tool.get(&SidePanelTool::Sftp);
        let mut expired = Vec::new();
        for (id, tab) in &mut self.sidebar_files.tabs {
            let owner = if self.host_browsers.forwarded.as_deref() == Some(id) {
                panel.active_tab_id.as_str()
            } else {
                self.workspace_controller
                    .workspace_for_session(id, cx)
                    .unwrap_or(id)
            };
            let current = owner == panel.active_tab_id;
            let open = if current {
                panel.open
            } else {
                panel.tab_open_tools.contains_key(owner)
            };
            // Switching tabs hides a mounted panel without closing it. Only
            // closing its owner should rearm first-open directory discovery.
            if !open {
                tab.initial_follow_requested = false;
                tab.initial_follow_ready = false;
                tab.pending_split_home = false;
            }
            if open
                && ((current && panel.has_tool(SidePanelTool::Sftp))
                    || mounted.is_some_and(|tabs| tabs.iter().any(|tab| tab == owner)))
            {
                // Reopening the file tool or applying a preset cancels its timer.
                tab.retention = Retention::Mounted;
                continue;
            }
            if self
                .editor_state
                .tabs
                .iter()
                .any(|editor| editor.sftp_tab_id == *id && editor.session_id == tab.key)
                || self
                    .editor_state
                    .modal
                    .as_ref()
                    .is_some_and(|editor| editor.sftp_tab_id == *id && editor.session_id == tab.key)
                || self
                    .editor_open_request
                    .as_ref()
                    .is_some_and(|request| request.owner_tab_id == *id && request.fs_key == tab.key)
                || self.sidebar_files.pending_drops.contains_key(id)
                || Arc::strong_count(&tab.operations) > 1
                || (tab.key != LOCAL_FS_KEY
                    && self
                        .sftp_controller
                        .has_browse_dependents(&tab.key, &self.sftp_state.transfer_center))
            {
                if !open || !matches!(tab.retention, Retention::Mounted) {
                    tab.retention = Retention::Busy;
                }
                continue;
            }

            // A closed split pane can release its channel without discarding
            // the browser. Only closing the entire dock unmounts its state.
            if !tab.parked && tab.key != LOCAL_FS_KEY {
                tab.parked = true;
                tab.attached = false;
                tab.request = uuid::Uuid::new_v4();
                tab.follow_loading = false;
                self.sftp_state.forget_directory_cache(&tab.key);
                if let Some(old) = self.sftp_controller.release_browse_session(&tab.key) {
                    tab.parked_encoding = old
                        .filename_detector()
                        .and_then(|d| d.park_directory(&tab.folder));
                    TokioRuntime::handle(cx).spawn(async move {
                        let _ = old.close().await;
                    });
                }
            }
            match tab.retention {
                Retention::Mounted if !open => expired.push((id.clone(), owner.to_owned())),
                Retention::Busy => {
                    let id = id.clone();
                    let timer = cx.background_executor().timer(HISTORY_TTL);
                    let task = cx.spawn(async move |shell, cx| {
                        timer.await;
                        let _ = shell.update(cx, |shell, cx| {
                            let Some(tab) = shell.sidebar_files.tabs.get_mut(&id) else {
                                return;
                            };
                            // Recheck work and visibility at expiry. Dropping this
                            // listing or reopening earlier drops the task itself.
                            tab.retention = Retention::Mounted;
                            shell.park_idle_sidebar_files(cx);
                            cx.notify();
                        });
                    });
                    tab.retention = Retention::Waiting { _timer: task };
                }
                _ => {}
            }
        }
        for (id, owner) in expired {
            let Some(mut tab) = self.sidebar_files.tabs.remove(&id) else {
                continue;
            };
            let encoding = self.sftp_state.sidebar.tabs.iter()
                .find(|browser| browser.id == id && browser.fs_key == tab.key)
                .map(|browser| browser.encoding.to_transport());
            if tab.key == LOCAL_FS_KEY || encoding.is_some() {
                tab.paths.remember(&tab.selected_endpoint, &tab.folder);
            }
            self.sidebar_files.closed.insert(id.clone(), ReopenState {
                paths: tab.paths,
                endpoint: tab.selected_endpoint,
                attempt: tab.attempt,
                encoding,
                detector: tab.parked_encoding,
            });
            if !self.side_panel_state.tab_open_tools.contains_key(&owner) {
                self.side_panel_state.tab_sftp_states.remove(&owner);
            }
            self.sidebar_files.transfer_targets.remove(&id);
            let sidebar = &mut self.sftp_state.sidebar;
            sidebar.tabs.retain(|browser| browser.id != id);
            if sidebar.active_tab_id == id {
                sidebar.active_tab_id.clear();
                if self.side_panel_state.active_tab_id == owner {
                    self.side_panel_state.sftp = SftpPanelState::default();
                }
            }
            if self.sidebar_files.active.as_ref() == Some(&id) {
                self.sidebar_files.active = None;
            }
        }
        self.sync_file_panel_mounts(cx);
    }
}
