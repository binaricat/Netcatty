//! AI-initiated automation scripts (`scripts_run`) and their lifecycle tools, the native half of
//! `vaultAgentBridgeClient.ts` `scripts.run` and `scripts.runs.list` / `scripts.run.*`.
//! Permission checks, the script runtime and output triggers are shared with user and automatic runs.

use netcatty_domain::models::SnippetKind;
use netcatty_domain::script_permission::ScriptInitiator;
use netcatty_transport::script_runner::{
    ScriptRunHandle, ScriptRunStatus, ScriptRunner, RunAction, list_runs_reply, run_action,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::super::NetcattyShell;
use gpui_kit::Context;

impl NetcattyShell {
    pub(super) fn start_ai_script(
        &mut self,
        workspace: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<ScriptRunHandle, String> {
        let script_id = args["scriptId"].as_str().unwrap_or_default().trim();
        let session_id = args["sessionId"].as_str().unwrap_or_default().trim();
        if session_id.is_empty() {
            return Err("sessionId is required.".into());
        }
        self.ensure_session_scope(workspace, session_id, cx)?;
        let snippet = self
            .vault_runtime
            .as_ref()
            .ok_or("Vault is unavailable.")?
            .payload()
            .snippets
            .iter()
            .find(|snippet| snippet.id == script_id && snippet.kind == Some(SnippetKind::Script))
            .cloned()
            .ok_or_else(|| format!("Script \"{script_id}\" was not found."))?;
        self.start_scoped_script_as(session_id, &snippet, ScriptInitiator::Ai, cx)
    }
}

pub(super) fn lifecycle_reply(runner: &ScriptRunner, name: &str, args: &Value) -> Option<Value> {
    let run_id = args["runId"].as_str().unwrap_or_default();
    Some(match name {
        "scripts_runs_list" => list_runs_reply(runner, args["sessionId"].as_str()),
        "scripts_run_stop" => run_action(runner, RunAction::Stop, run_id),
        "scripts_run_pause" => run_action(runner, RunAction::Pause, run_id),
        "scripts_run_resume" => run_action(runner, RunAction::Resume, run_id),
        _ => return None,
    })
}

pub(super) fn wait_requested(args: &Value) -> bool {
    match &args["wait"] {
        Value::Bool(value) => *value,
        Value::String(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes"
        ),
        _ => false,
    }
}

pub(super) async fn run_reply(
    run: ScriptRunHandle,
    session_id: String,
    wait: bool,
    cancel: CancellationToken,
) -> Value {
    let run_id = run.run_id().to_owned();
    let snippet_id = run.summary().script_id;
    let mut reply = json!({
        "ok": true,
        "sessionId": session_id,
        "snippetId": snippet_id,
        "runId": run_id,
        "kind": "script",
    });
    if !wait {
        return reply;
    }
    let summary = tokio::select! {
        _ = cancel.cancelled() => {
            run.stop();
            return json!({"ok": false, "error": "Turn stopped.", "runId": run_id});
        }
        summary = run.wait() => summary,
    };
    let status = match summary.status {
        ScriptRunStatus::Completed => "completed",
        ScriptRunStatus::Failed => "failed",
        ScriptRunStatus::Cancelled => "cancelled",
        ScriptRunStatus::Running => "running",
        ScriptRunStatus::Paused => "paused",
    };
    reply["status"] = json!(status);
    if summary.status != ScriptRunStatus::Completed {
        reply["ok"] = json!(false);
        reply["error"] = json!(summary.error.unwrap_or_else(|| "Script failed".into()));
    } else if let Some(error) = summary.error {
        reply["error"] = json!(error);
    }
    reply
}
