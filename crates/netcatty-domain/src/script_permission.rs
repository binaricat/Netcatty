//! AI / automatic / user script permission matrix
//! (`application/state/scriptAutomationCoordinator.ts`).
//!
//! A direct user action runs write scripts as `auto` even in Observer. Automatic
//! and AI write scripts are rejected in Observer. AI read-only scripts keep Observer.

use crate::models::Snippet;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptInitiator {
    User,
    Automatic,
    Ai,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptPermissionMode {
    Observer,
    Confirm,
    Auto,
}

pub const OBSERVER_WRITE_BLOCKED: &str = "Observer mode blocks scripts that write to the terminal.";

/// Same pattern as `domain/snippetScript.ts` `SCRIPT_WRITE_PATTERN`: whitespace is allowed before `(`.
pub fn script_contains_write_operations(content: &str) -> bool {
    static WRITE_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"nct\.screen\.(send(?:Line)?|clear)\s*\(|nct\.session\.(disconnect|startLog)\s*\(")
            .expect("valid script write pattern")
    });
    WRITE_PATTERN.is_match(content)
}

pub fn authorize_script_run(
    initiator: ScriptInitiator,
    stored_mode: ScriptPermissionMode,
    source: &str,
) -> Result<ScriptPermissionMode, &'static str> {
    let effective = if initiator == ScriptInitiator::User {
        ScriptPermissionMode::Auto
    } else {
        stored_mode
    };
    if effective == ScriptPermissionMode::Observer && script_contains_write_operations(source) {
        return Err(OBSERVER_WRITE_BLOCKED);
    }
    Ok(effective)
}

pub fn authorize_snippet(
    initiator: ScriptInitiator,
    stored_mode: ScriptPermissionMode,
    snippet: &Snippet,
) -> Result<ScriptPermissionMode, &'static str> {
    authorize_script_run(initiator, stored_mode, &snippet.command)
}

/// A script `Error('Aborted')` is not cancellation unless the connect-script
/// signal itself aborted. Only the queue's own `runId` may be stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectScriptFailure {
    Cancelled,
    ScriptFailed,
}

pub fn classify_connect_script_failure(signal_aborted: bool, _error_message: &str) -> ConnectScriptFailure {
    if signal_aborted {
        ConnectScriptFailure::Cancelled
    } else {
        ConnectScriptFailure::ScriptFailed
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectScriptQueue {
    pub session_id: String,
    pub run_ids: Vec<String>,
    pub current: Option<String>,
    pub stopped_run_id: Option<String>,
}

impl ConnectScriptQueue {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            run_ids: Vec::new(),
            current: None,
            stopped_run_id: None,
        }
    }

    pub fn begin(&mut self, run_id: impl Into<String>) {
        let run_id = run_id.into();
        self.current = Some(run_id.clone());
        self.run_ids.push(run_id);
    }

    /// Stop only the run this queue started. Unrelated active runs stay running.
    pub fn stop_current(&mut self) -> Option<String> {
        let run_id = self.current.clone()?;
        self.stopped_run_id = Some(run_id.clone());
        Some(run_id)
    }

    pub fn finish_current(&mut self) {
        self.current = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_writes_run_as_auto_while_ai_and_automatic_writes_throw_in_observer() {
        let write = "await nct.screen.sendLine('uptime')";
        let read = "await nct.screen.waitForPrompt(1000)";
        assert_eq!(
            authorize_script_run(ScriptInitiator::User, ScriptPermissionMode::Observer, write).unwrap(),
            ScriptPermissionMode::Auto
        );
        assert_eq!(
            authorize_script_run(ScriptInitiator::Ai, ScriptPermissionMode::Observer, write),
            Err(OBSERVER_WRITE_BLOCKED)
        );
        assert_eq!(
            authorize_script_run(ScriptInitiator::Automatic, ScriptPermissionMode::Observer, write),
            Err(OBSERVER_WRITE_BLOCKED)
        );
        assert_eq!(
            authorize_script_run(ScriptInitiator::Ai, ScriptPermissionMode::Observer, read).unwrap(),
            ScriptPermissionMode::Observer
        );
    }

    #[test]
    fn write_detector_matches_the_official_pattern_including_whitespace_before_paren() {
        assert!(script_contains_write_operations("nct.screen.send ('x')"));
        assert!(script_contains_write_operations("await nct.screen.sendLine\n('uptime')"));
        assert!(script_contains_write_operations("nct.screen.clear()"));
        assert!(script_contains_write_operations("nct.session.disconnect ()"));
        assert!(script_contains_write_operations("nct.session.startLog('/tmp/x')"));
        assert!(!script_contains_write_operations("await nct.screen.waitForPrompt(1000)"));
        assert!(!script_contains_write_operations("nct.screen.getText()"));
        assert!(!script_contains_write_operations("nct.session.sleep(10)"));
    }

    #[test]
    fn script_error_aborted_is_not_cancellation_and_stop_targets_only_this_run() {
        assert_eq!(
            classify_connect_script_failure(false, "Aborted"),
            ConnectScriptFailure::ScriptFailed
        );
        assert_eq!(
            classify_connect_script_failure(true, "Aborted"),
            ConnectScriptFailure::Cancelled
        );
        let mut queue = ConnectScriptQueue::new("sess-1");
        queue.begin("run-a");
        queue.finish_current();
        queue.begin("run-b");
        assert_eq!(queue.stop_current().as_deref(), Some("run-b"));
        assert!(!queue.run_ids.iter().any(|id| id == "other-session-run"));
        assert_eq!(queue.stopped_run_id.as_deref(), Some("run-b"));
    }
}
