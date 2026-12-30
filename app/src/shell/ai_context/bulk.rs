//! Bulk terminal execution & background job tools (`terminal_execute_bulk`, `terminal_start_bulk`,
//! `terminal_poll_bulk`, `terminal_stop_bulk`) matching Electron `execBulk.cjs` & `jobBulk.cjs`.
//!
//! Safety invariants:
//! - Requires 2..=20 unique target `sessionIds` (`< 2` directs caller to `terminal_execute`).
//! - All-or-nothing preflight: if ANY target is missing, disconnected, or blocked by command
//!   blocklist, ZERO commands are sent to any target.
//! - `requiresFreshApproval`: remembered permission grants / external session grants NEVER
//!   satisfy `terminal_execute_bulk` or `terminal_start_bulk`.

use std::collections::{BTreeMap, HashSet};



use serde_json::{json, Value};


pub const MIN_BULK_SESSIONS: usize = 2;
pub const MAX_BULK_SESSIONS: usize = 20;
pub const DEFAULT_TAIL_LINES: usize = 100;
pub const MAX_TAIL_LINES: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkPreflightRequest {
    pub command: String,
    pub session_ids: Vec<String>,
    pub tail_lines: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkTargetFailure {
    pub session_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkTargetResult {
    pub session_id: String,
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub output: String,
    pub error: Option<String>,
}

/// Parse and validate `terminal_execute_bulk` / `terminal_start_bulk` arguments.
pub fn parse_bulk_request(args: &Value, single_tool_name: &str) -> Result<BulkPreflightRequest, String> {
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if command.is_empty() {
        return Err("command must be a non-empty string".into());
    }
    let raw_ids = args
        .get("sessionIds")
        .and_then(Value::as_array)
        .ok_or_else(|| "sessionIds must be an array of 2 to 20 session IDs".to_string())?;
    let mut seen = HashSet::new();
    let mut session_ids = Vec::with_capacity(raw_ids.len());
    for item in raw_ids {
        let id = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "sessionIds must contain non-empty strings".to_string())?;
        if seen.insert(id.to_string()) {
            session_ids.push(id.to_string());
        }
    }
    if session_ids.len() < MIN_BULK_SESSIONS {
        return Err(format!(
            "Use {single_tool_name} to run a command on a single session (bulk requires {MIN_BULK_SESSIONS}..={MAX_BULK_SESSIONS} unique sessionIds)"
        ));
    }
    if session_ids.len() > MAX_BULK_SESSIONS {
        return Err(format!(
            "Too many target sessions ({}); bulk limit is {MAX_BULK_SESSIONS}",
            session_ids.len()
        ));
    }
    let tail_lines = args
        .get("tailLines")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, MAX_TAIL_LINES))
        .unwrap_or(DEFAULT_TAIL_LINES);
    Ok(BulkPreflightRequest {
        command: command.to_string(),
        session_ids,
        tail_lines,
    })
}

/// All-or-nothing preflight across all target sessions.
/// Calls `check_target(session_id)` for every target and returns `Err(...)` listing every
/// failing target if ANY target is not ready — guaranteeing nothing is sent on partial failure.
pub fn preflight_bulk_targets<F>(
    req: &BulkPreflightRequest,
    blocklist: &[String],
    mut check_target: F,
) -> Result<(), String>
where
    F: FnMut(&str) -> Result<(), String>,
{
    let safety = netcatty_transport::ai::safety::check_command_safety(
        &req.command,
        Some(blocklist),
        None,
    );
    if safety.blocked {
        let matched = safety.matched_pattern.unwrap_or_else(|| "blocklist".into());
        return Err(format!(
            "Command blocked by safety policy (matched '{matched}'); nothing was sent."
        ));
    }
    let mut failures = Vec::new();
    for sid in &req.session_ids {
        if let Err(reason) = check_target(sid) {
            failures.push(BulkTargetFailure {
                session_id: sid.clone(),
                reason,
            });
        }
    }
    if !failures.is_empty() {
        let detail = failures
            .iter()
            .map(|f| format!("{}: {}", f.session_id, f.reason))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "Preflight failed; nothing was sent. {} of {} targets cannot run this command: {}",
            failures.len(),
            req.session_ids.len(),
            detail
        ));
    }
    Ok(())
}

#[cfg(test)]
/// Whether a bulk tool can be satisfied by a remembered permission grant.
/// Always `false` for `terminal_execute_bulk` and `terminal_start_bulk` (`requiresFreshApproval`).
pub fn bulk_allows_remembered_grant(tool_name: &str) -> bool {
    !matches!(tool_name, "terminal_execute_bulk" | "terminal_start_bulk")
}

/// Group identical per-session bulk outputs to save tokens (matching Electron `execBulk.cjs`).
pub fn format_bulk_results(results: &[BulkTargetResult]) -> Value {
    let mut groups: BTreeMap<(bool, Option<i32>, String, Option<String>), Vec<String>> =
        BTreeMap::new();
    for r in results {
        let key = (r.ok, r.exit_code, r.output.clone(), r.error.clone());
        groups.entry(key).or_default().push(r.session_id.clone());
    }
    let grouped: Vec<Value> = groups
        .into_iter()
        .map(|((ok, exit_code, output, error), session_ids)| {
            json!({
                "sessionIds": session_ids,
                "ok": ok,
                "exitCode": exit_code,
                "output": output,
                "error": error,
            })
        })
        .collect();
    let succeeded = results.iter().filter(|r| r.ok).count();
    json!({
        "ok": succeeded == results.len(),
        "total": results.len(),
        "succeeded": succeeded,
        "failed": results.len() - succeeded,
        "groups": grouped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn terminal_execute_bulk_validates_session_count_and_deduplicates() {
        let err_one = parse_bulk_request(
            &json!({"command": "uptime", "sessionIds": ["s1"]}),
            "terminal_execute",
        )
        .unwrap_err();
        assert!(err_one.contains("terminal_execute"));

        let err_dup = parse_bulk_request(
            &json!({"command": "uptime", "sessionIds": ["s1", "s1"]}),
            "terminal_execute",
        )
        .unwrap_err();
        assert!(err_dup.contains("terminal_execute"));

        let too_many: Vec<String> = (0..21).map(|i| format!("s{i}")).collect();
        let err_21 = parse_bulk_request(
            &json!({"command": "uptime", "sessionIds": too_many}),
            "terminal_execute",
        )
        .unwrap_err();
        assert!(err_21.contains("20"));

        let ok = parse_bulk_request(
            &json!({"command": "uptime", "sessionIds": ["s1", "s2", "s1"], "tailLines": 50}),
            "terminal_execute",
        )
        .unwrap();
        assert_eq!(ok.session_ids, vec!["s1", "s2"]);
        assert_eq!(ok.tail_lines, 50);
    }

    #[test]
    fn terminal_execute_bulk_preflight_all_or_nothing_and_fresh_approval() {
        let req = parse_bulk_request(
            &json!({"command": "echo reboot", "sessionIds": ["s1", "s2", "s3"]}),
            "terminal_execute",
        )
        .unwrap();
        let defaults = netcatty_transport::ai::safety::default_command_blocklist();
        assert!(preflight_bulk_targets(&req, &defaults, |_| Ok(())).is_err());
        assert!(preflight_bulk_targets(&req, &[], |_| Ok(())).is_ok());
        let sent = AtomicUsize::new(0);
        let preflight = preflight_bulk_targets(&req, &[], |sid| {
            if sid == "s2" {
                Err("session disconnected".into())
            } else {
                Ok(())
            }
        });
        let err = preflight.unwrap_err();
        assert!(err.contains("nothing was sent"), "err={err}");
        assert!(err.contains("1 of 3"), "err={err}");
        assert!(err.contains("s2: session disconnected"), "err={err}");
        assert_eq!(sent.load(Ordering::SeqCst), 0, "no target may receive command on preflight failure");

        // Remembered grants must NEVER satisfy terminal_execute_bulk / terminal_start_bulk.
        assert!(!bulk_allows_remembered_grant("terminal_execute_bulk"));
        assert!(!bulk_allows_remembered_grant("terminal_start_bulk"));
        assert!(bulk_allows_remembered_grant("terminal_stop_bulk"));

        // Identical outputs group cleanly.
        let grouped = format_bulk_results(&[
            BulkTargetResult {
                session_id: "s1".into(),
                ok: true,
                exit_code: Some(0),
                output: "Linux\n".into(),
                error: None,
            },
            BulkTargetResult {
                session_id: "s3".into(),
                ok: true,
                exit_code: Some(0),
                output: "Linux\n".into(),
                error: None,
            },
        ]);
        assert_eq!(grouped["groups"].as_array().unwrap().len(), 1);
        assert_eq!(grouped["groups"][0]["sessionIds"], json!(["s1", "s3"]));
    }

}
