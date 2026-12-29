//! AI lifecycle tools for automation runs: `scripts_runs_list`, `scripts_run_stop`,
//! `scripts_run_pause` and `scripts_run_resume`. Ports the `scripts.runs.list` and
//! `scripts.run.stop|pause|resume` branches of `vaultAgentBridgeClient.ts` and the run
//! serialization of `electron/bridges/scriptBridge.cjs` (`serializeRun`).

use chrono::Utc;
use serde_json::{json, Map, Value};

use super::{ScriptRunHandle, ScriptRunStatus, ScriptRunSummary, ScriptRunner};

const RUN_LOG_LIMIT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunAction {
    Stop,
    Pause,
    Resume,
}

impl RunAction {
    fn failure_verb(self) -> &'static str {
        match self {
            Self::Stop => "stopped",
            Self::Pause => "paused",
            Self::Resume => "resumed",
        }
    }
}

pub fn list_runs_reply(runner: &ScriptRunner, session_id: Option<&str>) -> Value {
    let session_id = session_id.map(str::trim).filter(|id| !id.is_empty());
    let handles = runner.runs.lock().clone();
    let now = Utc::now().timestamp_millis();
    let runs: Vec<Value> = handles
        .iter()
        .filter(|handle| handle.started())
        .filter_map(|handle| {
            let summary = handle.summary();
            if session_id.is_some_and(|id| summary.session_id != id) {
                return None;
            }
            Some(run_json(handle, summary, now))
        })
        .collect();
    json!({"ok": true, "runs": runs})
}

pub fn run_action(runner: &ScriptRunner, action: RunAction, run_id: &str) -> Value {
    if run_id.is_empty() {
        return json!({"ok": false, "error": "runId is required."});
    }
    let found = runner
        .get_run(run_id)
        .filter(|handle| action == RunAction::Stop || handle.started());
    let Some(handle) = found else {
        return json!({
            "ok": false,
            "error": format!(
                "Script run \"{run_id}\" was not found or could not be {}.",
                action.failure_verb()
            ),
        });
    };
    if !matches!(handle.status(), ScriptRunStatus::Running | ScriptRunStatus::Paused) {
        return json!({"ok": false, "error": format!("Script run \"{run_id}\" has already ended.")});
    }
    match action {
        RunAction::Stop => handle.stop(),
        RunAction::Pause => handle.pause(),
        RunAction::Resume => handle.resume(),
    }
    json!({"ok": true, "runId": run_id})
}

fn status_name(status: ScriptRunStatus) -> &'static str {
    match status {
        ScriptRunStatus::Running => "running",
        ScriptRunStatus::Paused => "paused",
        ScriptRunStatus::Completed => "completed",
        ScriptRunStatus::Failed | ScriptRunStatus::Cancelled => "failed",
    }
}

fn run_json(handle: &ScriptRunHandle, summary: ScriptRunSummary, now: i64) -> Value {
    let activity = handle.activity();
    let mut run = Map::new();
    run.insert("runId".into(), json!(summary.run_id));
    run.insert("scriptId".into(), json!(summary.script_id));
    run.insert("scriptLabel".into(), json!(summary.script_label));
    run.insert("sessionId".into(), json!(summary.session_id));
    run.insert("status".into(), json!(status_name(summary.status)));
    run.insert("startedAt".into(), json!(summary.started_at));
    run.insert(
        "elapsedMs".into(),
        json!((summary.ended_at.unwrap_or(now) - summary.started_at).max(0)),
    );
    if let Some(ended_at) = summary.ended_at {
        run.insert("endedAt".into(), json!(ended_at));
    }
    run.insert("stepIndex".into(), json!(activity.operations));
    run.insert(
        "progressMode".into(),
        json!(if activity.progress.is_some() { "determinate" } else { "activity" }),
    );
    if !activity.label.is_empty() {
        run.insert("activityLabel".into(), json!(activity.label));
        run.insert("currentStep".into(), json!(activity.label));
    }
    if let Some(progress) = activity.progress {
        run.insert("progressLabel".into(), json!(progress.label));
        run.insert("progressCurrent".into(), json!(progress.current));
        run.insert("progressTotal".into(), json!(progress.total));
    }
    if let Some(waiting_for) = activity.waiting_for {
        run.insert("waitingFor".into(), json!(waiting_for));
    }
    if let Some(error) = summary.error {
        run.insert("error".into(), json!(error));
    }
    let logs: Vec<Value> = summary
        .logs
        .iter()
        .rev()
        .take(RUN_LOG_LIMIT)
        .rev()
        .map(|line| json!({"at": line.timestamp_ms, "message": line.message}))
        .collect();
    run.insert("logs".into(), Value::Array(logs));
    Value::Object(run)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bytes::Bytes;
    use serde_json::json;

    use super::*;
    use crate::script_runner::{ScriptHostMetadata, ScriptLanguage, ScriptOutputBuffer, ScriptRunRequest};
    use crate::traits::TerminalTransport;
    use crate::types::{ExecOutput, TransportError, TransportEvent};

    struct NullTransport(String);

    #[async_trait::async_trait]
    impl TerminalTransport for NullTransport {
        fn session_id(&self) -> &str {
            &self.0
        }
        fn events(&self) -> async_channel::Receiver<TransportEvent> {
            let (_tx, rx) = async_channel::bounded(1);
            rx
        }
        async fn write(&self, _data: Bytes) -> Result<(), TransportError> {
            Ok(())
        }
        async fn resize(&self, _cols: u16, _rows: u16) -> Result<(), TransportError> {
            Ok(())
        }
        async fn interrupt(&self) -> Result<(), TransportError> {
            Ok(())
        }
        async fn exec_one_shot(&self, _command: &str) -> Result<ExecOutput, TransportError> {
            Err(TransportError::Unsupported("null".into()))
        }
        async fn close(&self) -> Result<(), TransportError> {
            Ok(())
        }
    }

    fn start(runner: &ScriptRunner, run_id: &str, session_id: &str, source: &str) -> ScriptRunHandle {
        runner
            .start_with_run_id(
                Some(run_id.into()),
                ScriptRunRequest {
                    script_id: format!("script-{run_id}"),
                    script_label: format!("label-{run_id}"),
                    language: ScriptLanguage::JavaScript,
                    source: source.into(),
                    session_id: session_id.into(),
                    host: ScriptHostMetadata::default(),
                },
                Arc::new(NullTransport(session_id.into())),
                Arc::new(ScriptOutputBuffer::default()),
            )
            .unwrap()
    }

    async fn wait_started(handle: &ScriptRunHandle) {
        while !handle.started() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    fn list_run(reply: &Value, run_id: &str) -> Value {
        reply["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|run| run["runId"] == run_id)
            .cloned()
            .unwrap_or_else(|| panic!("run {run_id} missing from {reply}"))
    }

    #[test]
    fn list_is_empty_without_runs_and_filters_nothing() {
        let runner = ScriptRunner::default();
        assert_eq!(list_runs_reply(&runner, None), json!({"ok": true, "runs": []}));
        assert_eq!(list_runs_reply(&runner, Some("sess-x")), json!({"ok": true, "runs": []}));
    }

    #[tokio::test]
    async fn list_reports_live_runs_and_filters_by_trimmed_session() {
        let runner = ScriptRunner::default();
        let a = start(&runner, "run-a", "sess-a", "await nct.sleep(5000);");
        let b = start(&runner, "run-b", "sess-b", "await nct.sleep(5000);");
        wait_started(&a).await;
        wait_started(&b).await;

        let all = list_runs_reply(&runner, None);
        assert_eq!(all["ok"], true);
        assert_eq!(all["runs"].as_array().unwrap().len(), 2);
        let run = list_run(&all, "run-a");
        assert_eq!(run["scriptId"], "script-run-a");
        assert_eq!(run["scriptLabel"], "label-run-a");
        assert_eq!(run["sessionId"], "sess-a");
        assert_eq!(run["status"], "running");
        assert_eq!(run["progressMode"], "activity");
        assert!(run["startedAt"].is_i64());
        assert!(run["elapsedMs"].as_i64().unwrap() >= 0);
        assert!(run.get("endedAt").is_none(), "{run}");
        assert!(run.get("error").is_none(), "{run}");
        assert!(run["logs"].is_array());

        let scoped = list_runs_reply(&runner, Some("  sess-a  "));
        assert_eq!(scoped["runs"].as_array().unwrap().len(), 1);
        assert_eq!(scoped["runs"][0]["runId"], "run-a");
        let unfiltered = list_runs_reply(&runner, Some("   "));
        assert_eq!(unfiltered["runs"].as_array().unwrap().len(), 2);
        assert_eq!(unfiltered["runs"][0]["runId"], all["runs"][0]["runId"]);
        assert_eq!(list_runs_reply(&runner, Some("sess-none")), json!({"ok": true, "runs": []}));

        a.stop();
        b.stop();
        a.wait().await;
        b.wait().await;
    }

    #[tokio::test]
    async fn paused_steps_and_session_close_are_isolated() {
        use tokio::time::{Duration, sleep, timeout};

        let runner = ScriptRunner::default();
        let a = start(&runner, "a", "sess", "await nct.log('step:a'); await nct.sleep(5000); await nct.log('step:late');");
        let b = start(&runner, "b", "sess-2", "await nct.log('step:b'); await nct.sleep(300); await nct.log('step:end');");
        let steps = |run: &ScriptRunHandle| {
            run.summary().logs.iter().filter(|line| line.message.starts_with("step:"))
                .map(|line| line.message.clone()).collect::<Vec<_>>()
        };
        a.pause();
        timeout(Duration::from_secs(10), async {
            wait_started(&a).await;
            while steps(&b).is_empty() {
                sleep(Duration::from_millis(5)).await;
            }
            b.pause();
            sleep(Duration::from_millis(500)).await;
            assert!(steps(&a).is_empty());
            assert_eq!(steps(&b), ["step:b"]);
            a.resume();
            a.resume();
            while steps(&a).is_empty() {
                sleep(Duration::from_millis(5)).await;
            }
            a.pause();
            runner.stop_all_for_session("sess");
            assert_eq!(a.wait().await.error.as_deref(), Some("Stopped by user"));
            assert_eq!(b.status(), ScriptRunStatus::Paused);
            b.resume();
            assert_eq!(b.wait().await.status, ScriptRunStatus::Completed);
            assert_eq!(steps(&a), ["step:a"]);
            assert_eq!(steps(&b), ["step:b", "step:end"]);
        }).await.expect("script sessions did not settle");
    }

    #[tokio::test]
    async fn stop_pause_resume_follow_the_live_run_state() {
        let runner = ScriptRunner::default();
        let handle = start(&runner, "run-live", "sess-live", "await nct.sleep(5000);");
        wait_started(&handle).await;

        assert_eq!(
            run_action(&runner, RunAction::Resume, "run-live"),
            json!({"ok": true, "runId": "run-live"}),
            "resume on a running run is a no-op"
        );
        assert_eq!(handle.status(), ScriptRunStatus::Running);

        assert_eq!(
            run_action(&runner, RunAction::Pause, "run-live"),
            json!({"ok": true, "runId": "run-live"})
        );
        assert_eq!(handle.status(), ScriptRunStatus::Paused);
        assert_eq!(list_run(&list_runs_reply(&runner, None), "run-live")["status"], "paused");
        assert_eq!(
            run_action(&runner, RunAction::Pause, "run-live"),
            json!({"ok": true, "runId": "run-live"}),
            "pause on a paused run is a no-op"
        );

        assert_eq!(
            run_action(&runner, RunAction::Resume, "run-live"),
            json!({"ok": true, "runId": "run-live"})
        );
        assert_eq!(handle.status(), ScriptRunStatus::Running);
        assert_eq!(list_run(&list_runs_reply(&runner, None), "run-live")["status"], "running");

        assert_eq!(
            run_action(&runner, RunAction::Stop, "run-live"),
            json!({"ok": true, "runId": "run-live"})
        );
        let stopped = list_run(&list_runs_reply(&runner, None), "run-live");
        assert_eq!(stopped["status"], "failed");
        assert_eq!(stopped["error"], "Stopped by user");
        let ended_at = stopped["endedAt"].clone();
        assert!(ended_at.is_i64(), "{stopped}");
        let summary = handle.wait().await;
        assert_eq!(summary.status, ScriptRunStatus::Failed);
        assert_eq!(summary.ended_at.map(|at| json!(at)), Some(ended_at));
        assert_eq!(handle.status(), ScriptRunStatus::Failed);
        assert_eq!(
            run_action(&runner, RunAction::Stop, "run-live"),
            json!({"ok": false, "error": "Script run \"run-live\" has already ended."})
        );
    }

    #[tokio::test]
    async fn stop_marks_the_run_failed_before_the_worker_exits() {
        let runner = ScriptRunner::default();
        let handle = start(&runner, "run-sync", "sess-sync", "await nct.sleep(5000);");
        wait_started(&handle).await;

        handle.stop();
        assert_eq!(handle.status(), ScriptRunStatus::Failed);
        let immediate = handle.summary();
        assert!(handle.was_stopped());
        assert_eq!(immediate.error.as_deref(), Some("Stopped by user"));
        assert!(immediate.ended_at.is_some());
        assert!(!handle.shared.settled.load(std::sync::atomic::Ordering::SeqCst));

        let settled = handle.wait().await;
        assert!(handle.shared.settled.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(settled.status, ScriptRunStatus::Failed);
        assert_eq!(settled.error.as_deref(), Some("Stopped by user"));
        assert_eq!(settled.ended_at, immediate.ended_at);
        assert_eq!(handle.status(), ScriptRunStatus::Failed);
        assert!(handle.was_stopped());
    }

    #[tokio::test]
    async fn a_script_error_is_not_a_stop_even_if_the_message_matches() {
        let runner = ScriptRunner::default();
        let handle = start(&runner, "run-error", "sess-error", "throw new Error('Stopped by user');");
        let result = handle.wait().await;
        assert_eq!(result.status, ScriptRunStatus::Failed);
        assert!(result.error.unwrap().contains("Stopped by user"));
        handle.stop();
        assert!(!handle.was_stopped());
    }

    #[tokio::test]
    async fn ended_runs_reject_every_lifecycle_action_and_keep_their_status() {
        let runner = ScriptRunner::default();
        let handle = start(&runner, "run-done", "sess-done", "await nct.log('done');");
        let summary = handle.wait().await;
        assert_eq!(summary.status, ScriptRunStatus::Completed);

        for action in [RunAction::Stop, RunAction::Pause, RunAction::Resume] {
            assert_eq!(
                run_action(&runner, action, "run-done"),
                json!({"ok": false, "error": "Script run \"run-done\" has already ended."}),
                "{action:?}"
            );
        }
        assert_eq!(handle.status(), ScriptRunStatus::Completed);
        let listed = list_run(&list_runs_reply(&runner, None), "run-done");
        assert_eq!(listed["status"], "completed");
        assert!(listed["endedAt"].is_i64(), "{listed}");
        assert!(listed.get("error").is_none(), "{listed}");
    }

    #[test]
    fn unknown_and_empty_run_ids_use_the_electron_error_text() {
        let runner = ScriptRunner::default();
        assert_eq!(
            run_action(&runner, RunAction::Stop, "missing"),
            json!({"ok": false, "error": "Script run \"missing\" was not found or could not be stopped."})
        );
        assert_eq!(
            run_action(&runner, RunAction::Pause, "missing"),
            json!({"ok": false, "error": "Script run \"missing\" was not found or could not be paused."})
        );
        assert_eq!(
            run_action(&runner, RunAction::Resume, "missing"),
            json!({"ok": false, "error": "Script run \"missing\" was not found or could not be resumed."})
        );
        for action in [RunAction::Stop, RunAction::Pause, RunAction::Resume] {
            assert_eq!(
                run_action(&runner, action, ""),
                json!({"ok": false, "error": "runId is required."})
            );
        }
    }

    #[tokio::test]
    async fn queued_runs_stay_out_of_the_list_and_only_accept_stop() {
        let runner = ScriptRunner::default();
        let first = start(&runner, "run-first", "sess-queue", "await nct.sleep(5000);");
        wait_started(&first).await;
        let queued = start(&runner, "run-queued", "sess-queue", "await nct.log('never');");
        assert!(!queued.started());

        let listed = list_runs_reply(&runner, None);
        assert_eq!(listed["runs"].as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(listed["runs"][0]["runId"], "run-first");
        assert_eq!(
            run_action(&runner, RunAction::Pause, "run-queued"),
            json!({"ok": false, "error": "Script run \"run-queued\" was not found or could not be paused."})
        );
        assert_eq!(
            run_action(&runner, RunAction::Resume, "run-queued"),
            json!({"ok": false, "error": "Script run \"run-queued\" was not found or could not be resumed."})
        );
        assert_eq!(
            run_action(&runner, RunAction::Stop, "run-queued"),
            json!({"ok": true, "runId": "run-queued"})
        );
        assert_eq!(queued.wait().await.status, ScriptRunStatus::Failed);
        assert!(!queued.started());
        assert_eq!(list_runs_reply(&runner, None)["runs"].as_array().unwrap().len(), 1);

        first.stop();
        first.wait().await;
    }

    #[tokio::test]
    async fn list_reports_electron_step_fields_for_logged_steps() {
        let runner = ScriptRunner::default();
        let handle = start(&runner, "run-steps", "sess-steps", "await nct.log('a'); await nct.log('b');");
        assert_eq!(handle.wait().await.status, ScriptRunStatus::Completed);
        let run = list_run(&list_runs_reply(&runner, None), "run-steps");
        assert_eq!(run["stepIndex"], 2);
        assert_eq!(run["activityLabel"], "log");
        assert_eq!(run["currentStep"], "log");
        assert_eq!(run["progressMode"], "activity");
        assert!(run.get("totalSteps").is_none(), "{run}");
    }

    #[tokio::test]
    async fn list_returns_only_the_last_200_log_lines_in_order() {
        let runner = ScriptRunner::default();
        let handle = start(
            &runner,
            "run-logs",
            "sess-logs",
            "for (let i = 0; i < 250; i++) { await nct.log('line ' + i); }",
        );
        assert_eq!(handle.wait().await.status, ScriptRunStatus::Completed);
        let logs = list_run(&list_runs_reply(&runner, None), "run-logs")["logs"].clone();
        let logs = logs.as_array().unwrap();
        assert_eq!(logs.len(), RUN_LOG_LIMIT);
        let numbered: Vec<u32> = logs
            .iter()
            .filter_map(|line| line["message"].as_str()?.strip_prefix("line ")?.parse().ok())
            .collect();
        assert_eq!(numbered.last(), Some(&249));
        assert!(numbered.windows(2).all(|pair| pair[1] == pair[0] + 1), "{numbered:?}");
        assert!(numbered.first().is_some_and(|first| *first > 0), "{numbered:?}");
        assert!(logs.iter().all(|line| line["at"].is_i64()));
    }
}
