use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptLanguage {
    JavaScript,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptRunStatus {
    Running,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptHostMetadata {
    pub label: String,
    pub hostname: String,
    pub username: String,
    pub port: u16,
    pub protocol: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptLogLine {
    pub timestamp_ms: TimestampMs,
    pub level: String, // "info" | "warn" | "error" | "step"
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptNotification {
    pub timestamp_ms: TimestampMs,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct ScriptRunRequest {
    pub script_id: String,
    pub script_label: String,
    pub language: ScriptLanguage,
    pub source: String,
    pub session_id: String,
    pub host: ScriptHostMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRunSummary {
    pub run_id: String,
    pub script_id: String,
    pub script_label: String,
    pub session_id: String,
    pub language: ScriptLanguage,
    pub status: ScriptRunStatus,
    pub started_at: TimestampMs,
    pub ended_at: Option<TimestampMs>,
    pub logs: Vec<ScriptLogLine>,
    pub notifications: Vec<ScriptNotification>,
    pub error: Option<String>,
}

/// A script pauses until the user responds to its native text prompt.
#[derive(Clone)]
pub struct ScriptTextPrompt {
    pub id: Uuid,
    pub message: String,
    pub default_value: String,
    pub sensitive: bool,
    pub response: async_channel::Sender<Option<String>>,
}

pub use netcatty_domain::script_form::{ScriptFormField, FormLabels};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptDialogKind {
    Alert,
    Confirm,
    Prompt {
        default_value: String,
        sensitive: bool,
    },
    Form {
        fields: Vec<ScriptFormField>,
        labels: FormLabels,
    },
    WaitForTimeout {
        pattern: String,
        timeout_ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScriptDialogReply {
    Submitted(Value),
    Cancelled,
}

#[derive(Clone)]
pub struct ScriptDialogRequest {
    pub id: Uuid,
    pub run_id: String,
    pub kind: ScriptDialogKind,
    pub message: String,
    pub response: async_channel::Sender<ScriptDialogReply>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptRunMode {
    Parallel,
    Sequential,
}

/// Live terminal viewport snapshot exposed to `nct.screen.{getText,rows,cols,currentRow}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScriptScreenSnapshot {
    pub lines: Vec<String>,
    pub rows: u16,
    pub cols: u16,
    pub current_row: u16,
}

/// Host-side session action callbacks for `nct.session.*`, live screen snapshots,
/// and sensitive-write session-log rewrites.
#[derive(Clone, Default)]
pub struct ScriptSessionHooks {
    pub app_version: Option<String>,
    pub get_screen_snapshot:
        Option<Arc<dyn Fn(&str) -> Option<ScriptScreenSnapshot> + Send + Sync>>,
    pub start_session_log:
        Option<Arc<dyn Fn(&str, Option<String>) -> Result<u64, String> + Send + Sync>>,
    pub stop_session_log: Option<Arc<dyn Fn(&str, u64) -> Result<(), String> + Send + Sync>>,
    pub disconnect_session: Option<Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>>,
    pub on_sensitive_write: Option<Arc<dyn Fn(&str, &str) + Send + Sync>>,
}

pub(super) struct ScriptRunShared {
    pub(super) observer: bool,
    pub(super) timeout_dialogs: std::sync::atomic::AtomicUsize,
    pub(super) log_token: Mutex<Option<u64>>,
    pub(super) prompts: Option<async_channel::Sender<ScriptTextPrompt>>,
    pub(super) dialogs: Option<async_channel::Sender<ScriptDialogRequest>>,
    pub(super) hooks: ScriptSessionHooks,
    pub(super) dialog_timeout_ms: u64,
    pub(super) run_id: String,
    pub(super) script_id: String,
    pub(super) script_label: String,
    pub(super) session_id: String,
    pub(super) language: ScriptLanguage,
    pub(super) host: ScriptHostMetadata,
    pub(super) started_at: TimestampMs,
    pub(super) status: Mutex<ScriptRunStatus>,
    pub(super) activity: Mutex<ScriptActivity>,
    pub(super) changes: tokio::sync::watch::Sender<TimestampMs>,
    pub(super) ended_at: Mutex<Option<TimestampMs>>,
    pub(super) logs: Mutex<VecDeque<ScriptLogLine>>,
    pub(super) notifications: Mutex<Vec<ScriptNotification>>,
    pub(super) error: Mutex<Option<String>>,
    pub(super) stopped: AtomicBool,
    pub(super) paused: AtomicBool,
    pub(super) started: AtomicBool,
    pub(super) settled: AtomicBool,
    pub(super) pause_notify: Notify,
    pub(super) cancel: CancellationToken,
    pub(super) log_tx: async_channel::Sender<ScriptLogLine>,
    pub(super) log_rx: async_channel::Receiver<ScriptLogLine>,
}

impl ScriptRunShared {
    pub(super) fn stop_owned_log(&self) -> Result<(), String> {
        let token = self.log_token.lock().take();
        if let (Some(id), Some(stop)) = (token, &self.hooks.stop_session_log) {
            stop(&self.session_id, id)?;
        }
        Ok(())
    }

    pub(super) fn publish(&self) { self.changes.send_replace(Utc::now().timestamp_millis()); }

    pub(super) fn push_log(&self, level: &str, message: impl Into<String>) {
        let entry = ScriptLogLine {
            timestamp_ms: Utc::now().timestamp_millis(),
            level: level.to_string(),
            message: message.into(),
        };
        {
            let mut logs = self.logs.lock();
            if logs.len() >= MAX_LOG_LINES {
                logs.pop_front();
            }
            logs.push_back(entry.clone());
        }
        let _ = self.log_tx.try_send(entry);
    }

    pub(super) fn push_notification(&self, title: impl Into<String>, body: impl Into<String>) {
        self.notifications.lock().push(ScriptNotification {
            timestamp_ms: Utc::now().timestamp_millis(),
            title: title.into(),
            body: body.into(),
        });
    }

    pub(super) async fn wait_if_paused(&self) -> Result<(), TransportError> {
        loop {
            let notified = self.pause_notify.notified();
            if !self.paused.load(Ordering::SeqCst) { break; }
            tokio::select! {
                _ = self.cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = notified => {}
            }
        }
        if self.cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        Ok(())
    }

    pub(super) fn finish(&self, status: ScriptRunStatus, error: Option<String>) {
        {
            let mut current = self.status.lock();
            let mut ended_at = self.ended_at.lock();
            if ended_at.is_none() {
                *current = status;
                *self.error.lock() = error;
                *ended_at = Some(Utc::now().timestamp_millis());
            }
        }
        self.paused.store(false, Ordering::SeqCst);
        self.pause_notify.notify_waiters();
        self.activity.lock().waiting_for = None;
        self.settled.store(true, Ordering::SeqCst);
        self.publish();
    }

    fn visible_status(&self) -> ScriptRunStatus {
        let status = *self.status.lock();
        if status == ScriptRunStatus::Running && self.timeout_dialogs.load(Ordering::SeqCst) > 0 {
            ScriptRunStatus::Paused
        } else {
            status
        }
    }

    pub(super) fn summary(&self) -> ScriptRunSummary {
        ScriptRunSummary {
            run_id: self.run_id.clone(),
            script_id: self.script_id.clone(),
            script_label: self.script_label.clone(),
            session_id: self.session_id.clone(),
            language: self.language,
            status: self.visible_status(),
            started_at: self.started_at,
            ended_at: *self.ended_at.lock(),
            logs: self.logs.lock().iter().cloned().collect(),
            notifications: self.notifications.lock().clone(),
            error: self.error.lock().clone(),
        }
    }
}

/// Live handle to a running or finished automation script.
#[derive(Clone)]
pub struct ScriptRunHandle {
    pub(super) shared: Arc<ScriptRunShared>,
}

impl ScriptRunHandle {
    pub fn activity(&self) -> ScriptActivity { self.shared.activity.lock().clone() }

    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<TimestampMs> { self.shared.changes.subscribe() }

    pub fn published_at(&self) -> TimestampMs { *self.shared.changes.borrow() }

    pub fn run_id(&self) -> &str {
        &self.shared.run_id
    }

    pub fn status(&self) -> ScriptRunStatus {
        self.shared.visible_status()
    }

    /// `false` while the run waits behind an earlier run on the same session.
    pub fn started(&self) -> bool {
        self.shared.started.load(Ordering::SeqCst)
    }

    pub fn logs(&self) -> Vec<ScriptLogLine> {
        self.shared.logs.lock().iter().cloned().collect()
    }

    pub fn notifications(&self) -> Vec<ScriptNotification> {
        self.shared.notifications.lock().clone()
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().clone()
    }

    pub fn subscribe_logs(&self) -> async_channel::Receiver<ScriptLogLine> {
        self.shared.log_rx.clone()
    }

    pub fn pause(&self) {
        let mut status = self.shared.status.lock();
        if *status == ScriptRunStatus::Running {
            *status = ScriptRunStatus::Paused;
            self.shared.paused.store(true, Ordering::SeqCst);
            self.shared.push_log("info", "Script paused");
            self.shared.publish();
        }
    }

    pub fn resume(&self) {
        let mut status = self.shared.status.lock();
        if *status == ScriptRunStatus::Paused {
            *status = ScriptRunStatus::Running;
            self.shared.paused.store(false, Ordering::SeqCst);
            self.shared.pause_notify.notify_waiters();
            self.shared.push_log("info", "Script resumed");
            self.shared.publish();
        }
    }

    /// The wire status stays Failed. A script can throw the same text as STOP_REASON.
    pub fn was_stopped(&self) -> bool {
        self.shared.stopped.load(Ordering::SeqCst)
    }

    /// Mark a running or paused script failed at once, then cancel it. The worker
    /// exits and cleans up in the background; `wait` returns after that.
    pub fn stop(&self) {
        {
            let mut status = self.shared.status.lock();
            if matches!(*status, ScriptRunStatus::Running | ScriptRunStatus::Paused) {
                let mut ended_at = self.shared.ended_at.lock();
                self.shared.stopped.store(true, Ordering::SeqCst);
                *status = ScriptRunStatus::Failed;
                *self.shared.error.lock() = Some(STOP_REASON.into());
                *ended_at = Some(Utc::now().timestamp_millis());
            }
        }
        self.shared.cancel.cancel();
        self.shared.paused.store(false, Ordering::SeqCst);
        self.shared.pause_notify.notify_waiters();
        self.shared.publish();
    }

    /// Snapshot summary of current run state.
    pub fn summary(&self) -> ScriptRunSummary {
        self.shared.summary()
    }

    /// Await the end of the run, including worker exit and cleanup.
    pub async fn wait(&self) -> ScriptRunSummary {
        let mut changes = self.subscribe();
        loop {
            if self.shared.settled.load(Ordering::SeqCst) {
                return self.shared.summary();
            }
            let _ = changes.changed().await;
        }
    }
}
