//! Live automatic SFTP browse reconnect wiring using `SftpBrowseReconnectScheduler`
//! (`sftp-403`, `sftp-438`, `sftp-445`, `sftp-501`, `sftp-729`, `10d1-051`, `10d1-055`, `#4815`).

use std::time::Instant;

use super::*;
use crate::chrome::sftp::reconnect_scheduler::{
    is_sftp_browse_session_error, SFTP_BROWSE_RECONNECT_DELAY,
};

impl NetcattyShell {
    /// Report a live SFTP browse/list error on `(side, tab_id)`.
    /// If the error indicates a dropped session/channel (`is_sftp_browse_session_error`),
    /// enters `reconnecting` state while preserving `current_path`, `history`, and
    /// `expanded_tree_paths`, and schedules a single deduplicated 1s reconnect timer.
    pub(in crate::shell) fn report_sftp_browse_error(
        &mut self,
        side: SftpPaneSide,
        tab_id: &str,
        fs_key: &str,
        error_message: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if side == SftpPaneSide::Sidebar || !is_sftp_browse_session_error(error_message) {
            return false;
        }
        let Some(preserved_path) = self
            .sftp_state
            .pane(side)
            .tabs
            .iter()
            .find(|t| {
                t.id == tab_id
                    && t.fs_key == fs_key
                    && !t.is_local
                    && !t.is_disconnected_placeholder()
                    && t.connect_request.is_none()
            })
            .map(|t| t.current_path.clone())
        else {
            return false;
        };

        let scheduled = self.sftp_state.schedule_browse_reconnect(
            side,
            tab_id,
            fs_key,
            &preserved_path,
            Instant::now(),
        );
        cx.notify();

        let tab_id_owned = scheduled.tab_id.clone();
        let generation = scheduled.generation;
        let timer = cx.background_executor().timer(SFTP_BROWSE_RECONNECT_DELAY);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |shell, cx| {
                let Some(entry) = shell.sftp_state.take_browse_reconnect_if_current(
                    side,
                    &tab_id_owned,
                    generation,
                ) else {
                    return;
                };
                shell.execute_scheduled_browse_reconnect(entry, cx);
            });
        })
        .detach();
        true
    }

    /// Execute a validated scheduled browse reconnect for the exact original tab
    /// and endpoint, preserving `current_path`, `history`, and `expanded_tree_paths`.
    fn execute_scheduled_browse_reconnect(
        &mut self,
        entry: crate::chrome::sftp::reconnect_scheduler::ScheduledBrowseReconnect,
        cx: &mut Context<Self>,
    ) {
        let Some((source, host_id)) = self
            .sftp_state
            .pane(entry.side)
            .tabs
            .iter()
            .find(|t| t.id == entry.tab_id && t.fs_key == entry.fs_key)
            .map(|t| (t.source_session_id.clone(), t.host_id.clone()))
        else {
            return;
        };

        // Ensure the target tab is restored to its preserved path before reconnecting.
        if let Some(tab) = self
            .sftp_state
            .pane_mut(entry.side)
            .tabs
            .iter_mut()
            .find(|t| t.id == entry.tab_id && t.fs_key == entry.fs_key)
        {
            tab.current_path = entry.preserved_path.clone();
            tab.path_input = entry.preserved_path.clone();
        }

        let host = host_id
            .as_deref()
            .and_then(|id| {
                if let Some(sid) = &source {
                    self.sftp_connected_hosts(cx)
                        .into_iter()
                        .find(|h| h.session_id == *sid && h.host.id == id)
                        .map(|h| h.host)
                } else {
                    self.find_host_with_group(id).map(|(h, _)| h.clone())
                }
            })
            .filter(|host| {
                self.sftp_picker_endpoint_key(host, source.is_some()) == entry.fs_key
            });

        if let Some(host) = host {
            // Release any stale dead browse session handle before re-attaching.
            let old = self.sftp_controller.release_browse_session(&entry.fs_key);
            self.connect_sftp_host_tab_with_source(entry.side, host, source, old, cx);
        } else if let Some(tab) = self
            .sftp_state
            .pane_mut(entry.side)
            .tabs
            .iter_mut()
            .find(|t| t.id == entry.tab_id)
        {
            tab.reconnecting = false;
            tab.error = Some("sftp.error.connectionLostManual".into());
        }
        cx.notify();
    }
}
