//! Live `SftpBrowseReconnectScheduler` integration on `SftpWorkspaceState`
//! (`sftp-445`, `sftp-501`, `sftp-729`, `10d1-051`, `10d1-055`, Electron `#4815`).

use std::time::Instant;

use super::super::reconnect_scheduler::ScheduledBrowseReconnect;
use super::*;

impl SftpWorkspaceState {
    /// Schedule (replacing any competing timer) an automatic browse reconnect for
    /// `(side, tab_id)` while preserving `current_path`, `history`, and `expanded_tree_paths`.
    pub fn schedule_browse_reconnect(
        &mut self,
        side: SftpPaneSide,
        tab_id: &str,
        fs_key: &str,
        preserved_path: &str,
        now: Instant,
    ) -> ScheduledBrowseReconnect {
        if let Some(tab) = self
            .pane_mut(side)
            .tabs
            .iter_mut()
            .find(|t| t.id == tab_id && t.fs_key == fs_key)
        {
            tab.reconnecting = true;
            tab.loading = false;
            tab.error = None;
        }
        self.browse_reconnect
            .schedule(side, tab_id, fs_key, preserved_path, now)
    }

    /// Consume a pending browse reconnect ONLY if its generation and `fs_key`
    /// still match the live tab (preventing stale or superseded timers from firing).
    pub fn take_browse_reconnect_if_current(
        &mut self,
        side: SftpPaneSide,
        tab_id: &str,
        generation: u64,
    ) -> Option<ScheduledBrowseReconnect> {
        let current_fs_key = self
            .pane(side)
            .tabs
            .iter()
            .find(|t| t.id == tab_id && !t.is_disconnected_placeholder())
            .map(|t| t.fs_key.clone())?;
        self.browse_reconnect
            .take_if_current(side, tab_id, generation, &current_fs_key)
    }

    /// Cancel any pending browse reconnect for `(side, tab_id)` and clear `reconnecting`.
    pub fn cancel_browse_reconnect(&mut self, side: SftpPaneSide, tab_id: &str) -> bool {
        if let Some(tab) = self.pane_mut(side).tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.reconnecting = false;
        }
        self.browse_reconnect.cancel(side, tab_id)
    }

    /// Clear `reconnecting` and cancel pending browse reconnects for all tabs bound
    /// to `fs_key` once a fresh directory listing succeeds.
    pub(super) fn clear_browse_reconnect_for_fs(&mut self, fs_key: &str) {
        let mut to_cancel = Vec::new();
        for side in [SftpPaneSide::Left, SftpPaneSide::Right, SftpPaneSide::Sidebar] {
            for tab in &mut self.pane_mut(side).tabs {
                if tab.fs_key == fs_key {
                    tab.reconnecting = false;
                    to_cancel.push((side, tab.id.clone()));
                }
            }
        }
        for (side, tab_id) in to_cancel {
            self.browse_reconnect.cancel(side, &tab_id);
        }
    }
}
