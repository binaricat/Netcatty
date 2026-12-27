use super::*;
use crate::runtime::terminal_runtime::opening_identity;
use netcatty_terminal::SessionStatus;

impl NetcattyShell {
    /// One mounted browser follows focus inside a split. Never duplicate the
    /// registered file channel: retiring a second owner would close it twice.
    pub(super) fn move_split_listing(
        &mut self,
        workspace: &str,
        next: &str,
        attempt: &Arc<ScriptOutputBuffer>,
        cx: &App,
    ) {
        let Some(old) = self.sidebar_files.active.as_deref() else {
            return;
        };
        let files = &self.sidebar_files;
        let Some(tab) = files.tabs.get(old) else {
            return;
        };
        if old == next
            || !tab.attached
            || tab.parked
            || !tab.same_terminal_host
            || tab.remote_channel.is_none()
            || !self.sidebar_channel_ready(old, tab)
            || tab.key.contains("#drop=")
            || files.tabs.contains_key(next)
            || self.host_browsers.forwarded.is_some()
            || self
                .sftp_state
                .sidebar
                .tabs
                .iter()
                .any(|browser| browser.id == next)
            || [old, next].iter().any(|id| {
                files.pending_drops.contains_key(*id) || files.transfer_targets.contains_key(*id)
            })
            || self.sidebar_follow_busy(old)
            || self
                .editor_state
                .tabs
                .iter()
                .any(|editor| editor.sftp_tab_id == old && editor.session_id == tab.key)
            || Arc::strong_count(&tab.operations) > 1
            || self
                .sftp_controller
                .has_browse_dependents(&tab.key, &self.sftp_state.transfer_center)
        {
            return;
        }
        let controller = &self.workspace_controller;
        let sessions = &controller.sessions;
        for id in [old, next] {
            if controller.workspace_for_session(id, cx) != Some(workspace)
                || !sessions.get_session(id).is_some_and(|terminal| {
                    let session = terminal.read(cx);
                    session.status == SessionStatus::Connected
                        && session.protocol == "ssh"
                        && session.host_id.as_deref() == Some(tab.host_id.as_str())
                })
            {
                return;
            }
        }
        let Some(origin) = sessions.get_ssh_connection(old) else {
            return;
        };
        let Some(peer) = sessions.get_ssh_connection(next) else {
            return;
        };
        let Some(identity) = sessions.session_launch_spec(old).and_then(opening_identity) else {
            return;
        };
        let host = self.resolved_session_host(workspace, &tab.host_id);
        if origin.is_disconnected()
            || peer.is_disconnected()
            || origin.endpoint_fingerprint() != peer.endpoint_fingerprint()
            || self.sftp_controller.endpoint_identity(&tab.key) != peer.endpoint_fingerprint()
            || sessions
                .session_launch_spec(next)
                .and_then(opening_identity)
                != Some(identity)
            || !sessions
                .get_script_output_buffer(old)
                .is_some_and(|live| Weak::ptr_eq(&tab.attempt, &Arc::downgrade(&live)))
            || self.file_panel_endpoint(next, &tab.host_id, "ssh", host.as_ref(), true)
                != tab.selected_endpoint
        {
            return;
        }
        let Some(browser) = self
            .sftp_state
            .sidebar
            .tabs
            .iter_mut()
            .find(|browser| browser.id == old && browser.fs_key == tab.key)
        else {
            return;
        };
        let Some(mount) = sessions.mount_sequence(next) else {
            return;
        };
        let old = old.to_owned();
        let mut listing = self.sidebar_files.tabs.remove(&old).unwrap();
        if let Some(owner) = &mut listing.standalone {
            owner.mount = mount;
        } else {
            listing
                .split_transport
                .get_or_insert_with(|| Arc::downgrade(&origin));
        }
        listing.attempt = Arc::downgrade(attempt);
        listing.pending_follow_probe = None;
        listing.pending_split_home = listing.initial_follow_requested;
        listing.pending_live_target = None;
        listing.follow_sync_generation = listing.follow_sync_generation.wrapping_add(1);
        listing.handled_follow = None;
        listing.blocked_follow = None;
        browser.id = next.to_owned();
        self.sidebar_files.tabs.insert(next.to_owned(), listing);
    }
}
