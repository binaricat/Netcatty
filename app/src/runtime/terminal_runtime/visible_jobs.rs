use super::*;
use netcatty_transport::ai::secret_redaction::redact_secrets_for_model;
use netcatty_transport::ai::tool_executors::{
    preflight_terminal_execute, ExecutorContext, TerminalExecOutput,
};
use netcatty_transport::types::AiPermissionMode;
use serde_json::{json, Value};
use std::time::Instant;

mod output;
mod monitor;
#[cfg(all(test, feature = "ui-tests", any(target_os = "linux", target_os = "macos")))]
mod pty_tests;
#[cfg(test)]
mod tests;
use output::Output;
pub(crate) use output::PollReplay;

const RETAIN: Duration = Duration::from_secs(600);
const IDLE_TIMEOUT: Duration = Duration::from_secs(3600);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(30);
const NOT_FOUND: &str = "Background job not found";
const POLL_MS: u64 = 30_000;

#[derive(Clone, Copy)]
pub(crate) struct Scope<'a> {
    pub chat: &'a str,
    pub context: &'a ExecutorContext,
}

pub(crate) struct Start<'a> {
    pub scope: Scope<'a>,
    pub session: &'a str,
    pub generation: u64,
    pub command: &'a str,
    pub mode: AiPermissionMode,
    pub approved: bool,
    pub blocklist: &'a [String],
    pub cancel: CancellationToken,
}

#[derive(Default)]
pub(super) struct Registry(Arc<Mutex<HashMap<String, Arc<Job>>>>);

// Issued only by a scoped poll. A card cannot keep a job or an output window alive.
pub(crate) struct PollCard {
    registry: std::sync::Weak<Mutex<HashMap<String, Arc<Job>>>>,
    id: String,
    start: u64,
    end: u64,
}

impl PollCard {
    pub(crate) fn is_live(&self) -> bool {
        let Some(registry) = self.registry.upgrade() else { return false };
        let jobs = registry.lock();
        let Some(job) = jobs.get(&self.id) else { return false };
        let state = job.state.lock();
        !job.card_expiry.is_cancelled() && !state.expired() && self.start >= state.output.base()
    }

    pub(crate) fn text(&self) -> Option<(String, CancellationToken)> {
        let registry = self.registry.upgrade()?;
        let jobs = registry.lock();
        let job = jobs.get(&self.id)?;
        let state = job.state.lock();
        if job.cancelled() || state.expired() {
            return None;
        }
        let text = state.output.card_text(self.start, self.end)?;
        Some((text, job.card_expiry.clone()))
    }
}

impl Registry {
    pub(super) fn busy(&self, session: &str, epoch: u64) -> bool {
        self.0
            .lock()
            .values()
            .any(|j| j.session == session && j.epoch == epoch && !j.state.lock().status.completed())
    }

    pub(super) fn forget_terminal(&mut self, session: &str) {
        self.0.lock().retain(|_, job| {
            if job.session == session {
                job.card_expiry.cancel();
                return false;
            }
            true
        });
    }
}

#[derive(PartialEq, Eq, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Running,
    Stopping,
    Cancelled,
    Failed,
    Completed,
}

impl Status {
    fn completed(self) -> bool {
        !matches!(self, Self::Running | Self::Stopping)
    }
}

struct State {
    monitor: Option<monitor::Guard>,
    status: Status,
    output: Output,
    error: Option<String>,
    code: Option<i32>,
    updated: i64,
    finished: Option<Instant>,
}

pub(super) struct Job {
    chat: String,
    workspace: String,
    session: String,
    epoch: u64,
    command: String,
    started: i64,
    state: Mutex<State>,
    card_expiry: CancellationToken,
    stop: CancellationToken,
    ready: CancellationToken,
    progress: tokio::sync::Notify,
    cancel: CancellationToken,
}

impl Job {
    pub(super) fn started(&self) {
        self.ready.cancel();
    }

    pub(super) fn cancelled(&self) -> bool {
        self.stop.is_cancelled() || self.cancel.is_cancelled()
    }

    pub(super) async fn interrupt_requested(&self) {
        self.stop.cancelled().await;
        self.ready.cancelled().await;
    }

    pub(super) fn append(&self, bytes: &[u8]) {
        self.state.lock().output.feed(bytes);
        self.progress.notify_one();
    }

    pub(super) fn withhold(&self) {
        self.state.lock().output.withhold();
        self.card_expiry.cancel();
    }

    pub(super) fn user_interrupt(&self) {
        self.state.lock().stopping();
        self.signal_stop();
    }

    fn signal_stop(&self) {
        self.stop.cancel();
        self.card_expiry.cancel();
    }

    fn finish(&self, result: Result<TerminalExecOutput, String>) -> Instant {
        let mut state = self.state.lock();
        state.updated = now_millis();
        let finished = Instant::now();
        state.finished = Some(finished);
        if result.is_ok() {
            state.output.finish();
        }
        state.code = result.as_ref().ok().and_then(|out| out.exit_code);
        if let Some(reason) = state.output.withheld() {
            state.status = Status::Failed;
            state.error = Some(reason.into());
        } else if state.status == Status::Stopping || self.cancelled() {
            state.status = Status::Cancelled;
            state.code = result.is_ok().then_some(130);
            state.error = Some(
                if result.is_err() && self.ready.is_cancelled() {
                    "Cancelled (forced — process may still be running)"
                } else {
                    "Cancelled"
                }
                .into(),
            );
        } else if let Err(error) = result {
            state.status = Status::Failed;
            state.error = Some(redact_secrets_for_model(&error, None));
        } else if let Some(code) = state.code.filter(|code| *code != 0) {
            state.status = Status::Failed;
            state.error = Some(format!("Command exited with code {code}"));
        } else {
            state.status = Status::Completed;
        }
        finished
    }

    async fn collect(&self, rx: async_channel::Receiver<Result<TerminalExecOutput, String>>) -> Instant {
        let result = loop {
            tokio::select! {
                biased;
                result = rx.recv() => break result,
                _ = self.stop.cancelled() => {
                    match tokio::time::timeout(CANCEL_TIMEOUT, rx.recv()).await {
                        Ok(result) => break result,
                        Err(_) => {
                            {
                                let mut state = self.state.lock();
                                state.error = Some("Cancellation timed out; process may still be running.".into());
                                state.updated = now_millis();
                            }
                            break rx.recv().await;
                        }
                    }
                }
                _ = self.cancel.cancelled() => self.request_stop(),
                _ = self.progress.notified() => continue,
                _ = tokio::time::sleep(IDLE_TIMEOUT) => self.request_stop(),
            }
        };
        self.finish(result.unwrap_or_else(|_| Err("Terminal disconnected.".into())))
    }

    fn request_stop(&self) {
        if self.state.lock().stopping() {
            self.signal_stop();
        }
    }

    fn snapshot(&self, id: &str, offset: u64, stop: bool) -> Result<(Value, std::ops::Range<u64>), String> {
        let mut state = self.state.lock();
        if state.expired() {
            return Err(NOT_FOUND.into());
        }
        if stop && state.stopping() {
            self.signal_stop();
        }
        let mut text = state.output.read(offset);
        if !stop && !text.trim().is_empty() && !state.status.completed() {
            if let Some(guard) = &mut state.monitor {
                if guard.process(Instant::now(), &mut text) && state.stopping() {
                    self.signal_stop();
                }
            }
        }
        let output = &state.output;
        let result = json!({
            "ok":true, "jobId":id, "sessionId":self.session, "command":self.command,
            "status":state.status, "completed":state.status.completed(),
            "exitCode":state.code, "error":state.error, "startedAt":self.started,
            "updatedAt":state.updated, "output":text,
            "nextOffset":output.end(), "totalOutputChars":output.end(),
            "outputBaseOffset":output.base(), "outputTruncated":output.base() != 0,
            "recommendedPollIntervalMs":POLL_MS
        });
        Ok((result, offset.max(output.base())..output.end()))
    }
}

impl State {
    fn stopping(&mut self) -> bool {
        if self.status != Status::Running {
            return false;
        }
        self.status = Status::Stopping;
        self.error = Some("Cancellation requested".into());
        self.updated = now_millis();
        true
    }

    fn expired(&self) -> bool {
        self.finished.is_some_and(|t| t.elapsed() >= RETAIN)
    }
}

impl TerminalSessionManager {
    pub(crate) fn start_visible_job(
        &mut self,
        request: Start<'_>,
        cx: &App,
    ) -> Result<Value, String> {
        let Start {
            scope,
            session,
            generation,
            command,
            mode,
            approved,
            blocklist,
            cancel,
        } = request;
        let workspace = scope
            .context
            .workspace_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or("Missing workspace scope.")?;
        if scope.chat.is_empty() || cancel.is_cancelled() {
            return Err("No active chat.".into());
        }
        if mode == AiPermissionMode::Confirm && !approved {
            return Err("Approval required.".into());
        }
        let mut context = scope.context.clone();
        if let Some(target) = context
            .sessions
            .iter_mut()
            .find(|s| s.session_id == session)
        {
            target.shell_type = Some("posix".into());
        }
        if preflight_terminal_execute(&context, Some(blocklist), mode, session, command)? {
            return Err("Background execution requires a writable PTY-backed shell.".into());
        }
        if self.session_generation(session) != Some(generation) {
            return Err("Terminal session changed.".into());
        }
        if self.visible_jobs.0.lock().len() >= 64 {
            return Err("Too many retained terminal jobs.".into());
        }
        let id = format!("job_{}", uuid::Uuid::new_v4().simple());
        let started = now_millis();
        let monitor = netcatty_transport::ai::is_terminal_monitor(command).then(monitor::Guard::default);
        let job = Arc::new(Job {
            chat: scope.chat.to_owned(),
            workspace: workspace.to_owned(),
            session: session.to_owned(),
            epoch: generation,
            command: redact_secrets_for_model(command, None),
            started,
            state: Mutex::new(State {
                output: if monitor.is_some() {
                    Output::default()
                } else {
                    Output::with_card()
                },
                monitor,
                status: Status::Running,
                error: None,
                code: None,
                updated: started,
                finished: None,
            }),
            card_expiry: cancel.child_token(),
            cancel,
            stop: CancellationToken::new(),
            ready: CancellationToken::new(),
            progress: tokio::sync::Notify::new(),
        });
        let rx = self.enqueue_visible_command(session, command, Some(job.clone()), cx)?;
        let start = json!({
            "ok":true,"jobId":id,"sessionId":session,"command":job.command,
            "status":"running","startedAt":started,"outputMode":"foreground-mirrored",
            "recommendedPollIntervalMs":POLL_MS
        });
        self.visible_jobs.0.lock().insert(id.clone(), job.clone());
        let registry = Arc::downgrade(&self.visible_jobs.0);
        TokioRuntime::handle(cx).spawn(async move {
            let deadline = job.collect(rx).await + RETAIN;
            drop(job);
            tokio::time::sleep_until(deadline.into()).await;
            if let Some(registry) = registry.upgrade() {
                if let Some(job) = registry.lock().remove(&id) {
                    job.card_expiry.cancel();
                }
            }
        });
        Ok(start)
    }

    /// Resolve the owning pane before normal job and boot-epoch validation.
    pub(crate) fn job_session_for_chat(&self, chat:&str, job_id:&str)->Option<String>{
        self.visible_jobs.0.lock().get(job_id).filter(|job|job.chat==chat).map(|job|job.session.clone())
    }

    fn scoped_job(&self, scope: Scope<'_>, id: &str) -> Result<Arc<Job>, String> {
        self.visible_jobs
            .0
            .lock()
            .get(id)
            .filter(|job| {
                scope.chat == job.chat
                    && scope.context.workspace_id.as_deref() == Some(&job.workspace)
                    && scope
                        .context
                        .sessions
                        .iter()
                        .any(|s| s.session_id == job.session)
                    && self.session_generation(&job.session) == Some(job.epoch)
            })
            .cloned()
            .ok_or_else(|| NOT_FOUND.into())
    }

    pub(crate) fn active_visible_jobs(&self, scope: Scope<'_>) -> Vec<String> {
        let mut ids: Vec<_> = self.visible_jobs.0.lock().keys().cloned().collect();
        ids.retain(|id| {
            self.scoped_job(scope, id)
                .is_ok_and(|job| !job.state.lock().status.completed())
        });
        ids.sort();
        ids
    }

    pub(crate) fn poll_with_card(
        &self,
        scope: Scope<'_>,
        id: &str,
        offset: u64,
    ) -> Result<(Value, PollCard), String> {
        let (result, range) = self.scoped_job(scope, id)?.snapshot(id, offset, false)?;
        let card = PollCard {
            registry: Arc::downgrade(&self.visible_jobs.0),
            id: id.to_owned(),
            start: range.start,
            end: range.end,
        };
        Ok((result, card))
    }

    #[cfg(test)]
    fn poll_visible_job(&self, scope: Scope<'_>, id: &str, offset: u64) -> Result<Value, String> {
        self.poll_with_card(scope, id, offset).map(|(result, _)| result)
    }

    pub(crate) fn stop_visible_job(&self, scope: Scope<'_>, id: &str) -> Result<Value, String> {
        self.scoped_job(scope, id)?.snapshot(id, 0, true).map(|(result, _)| result)
    }
}
