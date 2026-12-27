//! Electron useVaultState and connectionLogTerminalData keep separate limits
//! for the connection list and terminal replay. Never remove a recording's owner.
use crate::models::ConnectionLog;
use std::cmp::Reverse;

const RECENT_ROWS: usize = 500;
const RECENT_TRANSCRIPTS: usize = 50;

pub fn apply_connection_history_limits(logs: &mut Vec<ConnectionLog>, inserted: bool) {
    // A long-running connection can finish after many newer connections.
    // Use the start time, not completion order, and preserve ties.
    logs.sort_by_key(|log| Reverse(log.start_time));
    let mut rows = 0;
    let mut replays = 0;
    logs.retain_mut(|log| {
        if log.saved {
            return true;
        }
        if log.terminal_data.is_some() {
            replays += 1;
            if replays > RECENT_TRANSCRIPTS {
                log.terminal_data = None;
            }
        }
        if !inserted
            || log.recording_id.is_some()
            || log
                .recordings
                .as_ref()
                .is_some_and(|clips| !clips.is_empty())
        {
            return true;
        }
        rows += 1;
        rows <= RECENT_ROWS
    });
}
