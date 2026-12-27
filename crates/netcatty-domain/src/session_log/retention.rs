//! Electron useVaultState and connectionLogTerminalData keep separate limits
//! for the connection list and terminal replay. Never remove a recording's owner.
use crate::models::ConnectionLog;
use std::cmp::Reverse;

const RECENT_ROWS: usize = 500;
const RECENT_TRANSCRIPTS: usize = 50;

pub fn apply_connection_history_limits(logs: &mut Vec<ConnectionLog>, inserted: bool) {
    apply_connection_history_limits_with_replays(
        logs,
        inserted,
        |log| log.terminal_data.is_some(),
        |log| log.terminal_data = None,
    );
}

/// The native side store can identify and clear persisted replays without loading
/// their text. Keep one retention policy for inline and externalized recordings.
pub fn apply_connection_history_limits_with_replays(
    logs: &mut Vec<ConnectionLog>,
    inserted: bool,
    has_replay: impl Fn(&ConnectionLog) -> bool,
    clear_replay: impl Fn(&mut ConnectionLog),
) {
    // A long-running connection can finish after many newer connections.
    // Use the start time, not completion order, and preserve ties.
    logs.sort_by_key(|log| Reverse(log.start_time));
    let mut rows = 0;
    let mut replays = 0;
    logs.retain_mut(|log| {
        if log.saved {
            return true;
        }
        if has_replay(log) {
            replays += 1;
            if replays > RECENT_TRANSCRIPTS {
                clear_replay(log);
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


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_replays_use_same_retention_without_hydration() {
        let mut logs: Vec<ConnectionLog> = (0..57).map(|n| {
            serde_json::from_value(serde_json::json!({
                "id":n.to_string(), "hostId":"h", "hostLabel":"H", "hostname":"example.invalid",
                "username":"u", "protocol":"ssh", "startTime":n,
                "localUsername":"u", "localHostname":"local", "saved":n == 0,
                "externalReplay": true
            })).unwrap()
        }).collect();
        apply_connection_history_limits_with_replays(&mut logs, true,
            |log| log.extras.get("externalReplay").and_then(serde_json::Value::as_bool) == Some(true),
            |log| { log.extras.remove("externalReplay"); },
        );
        assert_eq!(logs.len(), 57);
        assert!(logs.iter().all(|log| log.terminal_data.is_none()));
        assert_eq!(logs.iter().filter(|log| !log.saved && log.extras.contains_key("externalReplay")).count(), 50);
        assert!(logs.iter().find(|log| log.saved).unwrap().extras.contains_key("externalReplay"));
        assert!(!logs.iter().find(|log| log.id == "1").unwrap().extras.contains_key("externalReplay"));
    }
}
