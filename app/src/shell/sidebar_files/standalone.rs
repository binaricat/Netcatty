use super::*;
use netcatty_terminal::SessionStatus;

impl NetcattyShell {
    pub(super) fn standalone_sidebar_matches(&self, id: &str, tab: &Listing, cx: &App) -> bool {
        let Some(owner) = &tab.standalone else {
            return false;
        };
        let sessions = &self.workspace_controller.sessions;
        let Some(terminal) = sessions.get_session(id) else {
            return false;
        };
        let terminal = terminal.read(cx);
        let target = self
            .sidebar_files
            .transfer_targets
            .get(id)
            .map(|nav| nav.host_id.as_str())
            .or(terminal.host_id.as_deref());
        if !tab.attached
            || tab.parked
            || tab.remote_channel.is_none()
            || sessions.mount_sequence(id) != Some(owner.mount)
            || self.workspace_controller.workspace_for_session(id, cx)
                != Some(owner.workspace.as_str())
            || terminal.host_id != owner.terminal_host
            || target != Some(tab.host_id.as_str())
            || !self.sidebar_channel_ready(id, tab)
        {
            return false;
        }
        let Some(saved) = self.resolved_session_host(&owner.workspace, &tab.host_id) else {
            return false;
        };
        self.file_panel_endpoint(
            id,
            &tab.host_id,
            &terminal.protocol,
            Some(&saved),
            tab.same_terminal_host,
        ) == tab.selected_endpoint
    }

    pub(super) fn sidebar_source_available(&self, id: &str, cx: &App) -> bool {
        self.workspace_controller
            .sessions
            .get_session(id)
            .is_some_and(|terminal| {
                terminal.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    || self
                        .sidebar_files
                        .tabs
                        .get(id)
                        .is_some_and(|tab| self.standalone_sidebar_matches(id, tab, cx))
            })
    }

    // Only a visible file panel can open a standalone login. Terminal drops
    // are pinned to the originating transport and cannot use this fallback.
    pub(super) fn can_open_offline_files(
        &self,
        id: &str,
        status: SessionStatus,
        protocol: &str,
        switching_host: bool,
    ) -> bool {
        !self.app_locked
            && matches!(status, SessionStatus::Disconnected | SessionStatus::Error)
            && (switching_host || matches!(protocol, "ssh" | "mosh" | "et"))
            && self
                .sidebar_files
                .pending_drops
                .get(id)
                .is_none_or(|drops| drops.is_empty())
    }

    pub(super) fn can_retry_offline_files(&self, id: &str, cx: &App) -> bool {
        let Some(entity) = self.workspace_controller.sessions.get_session(id) else {
            return false;
        };
        let session = entity.read(cx);
        self.sidebar_files.tabs.get(id).is_some_and(|listing| {
            !listing.attached
                && self.can_open_offline_files(
                    id,
                    session.status,
                    &session.protocol,
                    !listing.same_terminal_host,
                )
        })
    }
}
