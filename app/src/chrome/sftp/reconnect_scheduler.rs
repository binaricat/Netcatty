//! Single-timer per-tab SFTP browse reconnect scheduler (`sftp-445`, `sftp-501`,
//! `sftp-729`, `10d1-051`, `10d1-055`, Electron `#4815`):
//! prevents competing reconnect timers per tab/pane, binds retries to the exact
//! original `(side, tab_id, fs_key, endpoint_key)` identity, preserves
//! `current_path` and `nav_history`, and cancels cleanly on tab close or switch.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::state::SftpPaneSide;

/// Default delay before an automatic browse reconnect attempt (`useSftpSession.ts`, 1s).
pub const SFTP_BROWSE_RECONNECT_DELAY: Duration = Duration::from_secs(1);

/// Classification of an SFTP browse/list error to decide whether it indicates a
/// dropped session that should enter automatic reconnect (`isSessionError`).
pub fn is_sftp_browse_session_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("disconnected")
        || lower.contains("channel closed")
        || lower.contains("channel is closed")
        || lower.contains("sftp session not found")
        || lower.contains("connection lost")
        || lower.contains("broken pipe")
        || lower.contains("connection reset")
        || lower.contains("transport dropped")
        || lower.contains("eof")
        || lower.contains("timed out")
}

/// Scheduled browse reconnect token bound to one tab and its original endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledBrowseReconnect {
    pub generation: u64,
    pub side: SftpPaneSide,
    pub tab_id: String,
    pub fs_key: String,
    pub preserved_path: String,
    pub fire_at: Instant,
}

/// Per-tab single-timer registry ensuring competing reconnect timers never race
/// for the same SFTP pane tab (`#4815`).
#[derive(Debug, Clone, Default)]
pub struct SftpBrowseReconnectScheduler {
    next_gen: u64,
    pending: HashMap<(SftpPaneSide, String), ScheduledBrowseReconnect>,
}

impl SftpBrowseReconnectScheduler {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Schedule (or replace any competing timer for) a browse reconnect on `(side, tab_id)`.
    /// Returns the unique generation token that callers must verify when the timer fires.
    pub fn schedule(
        &mut self,
        side: SftpPaneSide,
        tab_id: impl Into<String>,
        fs_key: impl Into<String>,
        preserved_path: impl Into<String>,
        now: Instant,
    ) -> ScheduledBrowseReconnect {
        self.next_gen = self.next_gen.wrapping_add(1);
        let tab_id = tab_id.into();
        let entry = ScheduledBrowseReconnect {
            generation: self.next_gen,
            side,
            tab_id: tab_id.clone(),
            fs_key: fs_key.into(),
            preserved_path: preserved_path.into(),
            fire_at: now + SFTP_BROWSE_RECONNECT_DELAY,
        };
        self.pending.insert((side, tab_id), entry.clone());
        entry
    }

    /// Consume a scheduled reconnect ONLY if its `generation` and `fs_key` still
    /// match the active pending entry (rejecting superseded or cancelled timers).
    pub fn take_if_current(
        &mut self,
        side: SftpPaneSide,
        tab_id: &str,
        generation: u64,
        current_fs_key: &str,
    ) -> Option<ScheduledBrowseReconnect> {
        let key = (side, tab_id.to_string());
        let matches = self
            .pending
            .get(&key)
            .is_some_and(|e| e.generation == generation && e.fs_key == current_fs_key);
        if matches {
            self.pending.remove(&key)
        } else {
            None
        }
    }

    /// Cancel any pending browse reconnect when a tab closes, disconnects manually,
    /// or switches host.
    pub fn cancel(&mut self, side: SftpPaneSide, tab_id: &str) -> bool {
        self.pending.remove(&(side, tab_id.to_string())).is_some()
    }

    #[cfg(test)]
    pub fn has_pending(&self, side: SftpPaneSide, tab_id: &str) -> bool {
        self.pending.contains_key(&(side, tab_id.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn browse_reconnect_scheduler_replaces_competing_timers_and_verifies_endpoint() {
        let mut sched = SftpBrowseReconnectScheduler::new();
        let now = Instant::now();
        let first = sched.schedule(SftpPaneSide::Right, "tab-1", "host:a#sftp=1", "/var/log", now);
        let second = sched.schedule(SftpPaneSide::Right, "tab-1", "host:a#sftp=1", "/var/log", now);
        assert_ne!(first.generation, second.generation);

        // Stale first timer is rejected (no competing reconnects).
        assert!(sched
            .take_if_current(SftpPaneSide::Right, "tab-1", first.generation, "host:a#sftp=1")
            .is_none());
        // Wrong endpoint key is rejected even with matching generation.
        assert!(sched
            .take_if_current(SftpPaneSide::Right, "tab-1", second.generation, "host:b#sftp=2")
            .is_none());
        // Current generation + endpoint succeeds and preserves current path.
        let taken = sched
            .take_if_current(SftpPaneSide::Right, "tab-1", second.generation, "host:a#sftp=1")
            .expect("current timer should fire");
        assert_eq!(taken.preserved_path, "/var/log");
        assert!(!sched.has_pending(SftpPaneSide::Right, "tab-1"));
    }

    #[::core::prelude::v1::test]
    fn browse_session_error_classifier_distinguishes_channel_loss_from_file_errors() {
        assert!(is_sftp_browse_session_error("SFTP channel closed during stat"));
        assert!(is_sftp_browse_session_error("SFTP stat timed out after 15s"));
        assert!(is_sftp_browse_session_error("SFTP transport disconnected"));
        assert!(!is_sftp_browse_session_error("Permission denied"));
        assert!(!is_sftp_browse_session_error("No such file or directory"));
    }

    #[::core::prelude::v1::test]
    fn workspace_state_browse_reconnect_preserves_path_and_clears_on_listing() {
        use super::super::state::{SftpWorkspaceState, SftpFileEntry, SftpEntryKind};
        let mut ws = SftpWorkspaceState::seeded_for_test();
        let tab = ws.right.active_tab_mut().expect("right tab");
        let tab_id = tab.id.clone();
        tab.is_local = false;
        tab.fs_key = "host:prod#sftp=1".into();
        tab.current_path = "/var/log/nginx".into();
        tab.history = vec!["/".into(), "/var/log/nginx".into()];
        tab.history_index = 1;
        tab.expanded_tree_paths.insert("/var/log/nginx/sub".into());

        let now = Instant::now();
        let t1 = ws.schedule_browse_reconnect(
            SftpPaneSide::Right,
            &tab_id,
            "host:prod#sftp=1",
            "/var/log/nginx",
            now,
        );
        let t2 = ws.schedule_browse_reconnect(
            SftpPaneSide::Right,
            &tab_id,
            "host:prod#sftp=1",
            "/var/log/nginx",
            now,
        );
        assert!(ws.right.active_tab().unwrap().reconnecting);
        assert_eq!(ws.right.active_tab().unwrap().current_path, "/var/log/nginx");
        assert_eq!(ws.right.active_tab().unwrap().history.len(), 2);
        assert!(ws
            .right
            .active_tab()
            .unwrap()
            .expanded_tree_paths
            .contains("/var/log/nginx/sub"));

        // Superseded timer is rejected; current timer fires once.
        assert!(ws
            .take_browse_reconnect_if_current(SftpPaneSide::Right, &tab_id, t1.generation)
            .is_none());
        let fired = ws
            .take_browse_reconnect_if_current(SftpPaneSide::Right, &tab_id, t2.generation)
            .expect("latest timer must fire");
        assert_eq!(fired.preserved_path, "/var/log/nginx");

        // Fresh directory listing clears reconnecting state cleanly.
        ws.set_directory_entries(
            "host:prod#sftp=1",
            "/var/log/nginx",
            vec![SftpFileEntry {
                name: "access.log".into(),
                kind: SftpEntryKind::File,
                size: 128,
                modified_ts: 0,
                modified_label: String::new(),
                mode: 0o644,
                owner: "root".into(),
                group: "root".into(),
                hidden: false,
                symlink_target: None,
                symlink_is_dir: false,
            }],
        );
        assert!(!ws.right.active_tab().unwrap().reconnecting);
        assert!(!ws.browse_reconnect.has_pending(SftpPaneSide::Right, &tab_id));
    }
}
