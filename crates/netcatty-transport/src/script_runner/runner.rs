use super::*;

/// Manages active/completed automation script runs across terminal sessions.
pub struct ScriptRunner {
    pub(super) changes: tokio::sync::watch::Sender<TimestampMs>,
    pub(super) prompts: Option<async_channel::Sender<ScriptTextPrompt>>,
    pub(super) dialogs: Option<async_channel::Sender<ScriptDialogRequest>>,
    pub(super) hooks: ScriptSessionHooks,
    pub(super) dialog_timeout_ms: u64,
    pub(super) runs: Mutex<Vec<ScriptRunHandle>>,
    pub(super) session_queues: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Default for ScriptRunner {
    fn default() -> Self {
        Self {
            changes: tokio::sync::watch::channel(0).0,
            prompts: None,
            dialogs: None,
            hooks: ScriptSessionHooks::default(),
            dialog_timeout_ms: DEFAULT_DIALOG_TIMEOUT_MS,
            runs: Mutex::new(Vec::new()),
            session_queues: Mutex::new(HashMap::new()),
        }
    }
}

impl ScriptRunner {
    pub fn with_prompts(mut self, prompts: async_channel::Sender<ScriptTextPrompt>) -> Self {
        self.prompts = Some(prompts);
        self
    }

    pub fn with_dialogs(mut self, dialogs: async_channel::Sender<ScriptDialogRequest>) -> Self {
        self.dialogs = Some(dialogs);
        self
    }

    pub fn with_session_hooks(mut self, hooks: ScriptSessionHooks) -> Self {
        self.hooks = hooks;
        self
    }

    pub fn with_dialog_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.dialog_timeout_ms = timeout_ms.max(10);
        self
    }

    pub(super) fn queue_for_session(&self, session_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut queues = self.session_queues.lock();
        Arc::clone(
            queues
                .entry(session_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    pub fn list_runs(&self) -> Vec<ScriptRunSummary> {
        self.runs.lock().iter().map(ScriptRunHandle::summary).collect()
    }

    pub fn get_run(&self, run_id: &str) -> Option<ScriptRunHandle> {
        self.runs
            .lock()
            .iter()
            .find(|r| r.run_id() == run_id)
            .cloned()
    }

    pub fn stop_run(&self, run_id: &str) -> bool {
        if let Some(h) = self.get_run(run_id) {
            h.stop();
            true
        } else {
            false
        }
    }

    pub fn stop_all_for_session(&self, session_id: &str) {
        let handles: Vec<ScriptRunHandle> = self
            .runs
            .lock()
            .iter()
            .filter(|r| r.shared.session_id == session_id)
            .cloned()
            .collect();
        for h in handles {
            h.stop();
        }
    }

    /// Run an embedded JavaScript automation script attached to
    /// `transport` and `output_buffer`, serialized per `session_id` via a FIFO mutex.
    pub fn start(
        &self,
        request: ScriptRunRequest,
        transport: Arc<dyn TerminalTransport>,
        output_buffer: Arc<ScriptOutputBuffer>,
    ) -> Result<ScriptRunHandle, TransportError> {
        self.start_with_run_id(None, request, transport, output_buffer)
    }

    /// Spawn a script with an optional caller-provided `run_id` (`<= 128` chars, unique).
    pub fn start_with_run_id(
        &self,
        requested_run_id: Option<String>,
        request: ScriptRunRequest,
        transport: Arc<dyn TerminalTransport>,
        output_buffer: Arc<ScriptOutputBuffer>,
    ) -> Result<ScriptRunHandle, TransportError> {
        self.start_scoped(requested_run_id, request, transport, output_buffer, self.hooks.clone(), false)
    }

    /// Bind the session and effective permission to this run, including queued runs.
    pub fn start_scoped(
        &self,
        requested_run_id: Option<String>,
        request: ScriptRunRequest,
        transport: Arc<dyn TerminalTransport>,
        output_buffer: Arc<ScriptOutputBuffer>,
        hooks: ScriptSessionHooks,
        observer: bool,
    ) -> Result<ScriptRunHandle, TransportError> {
        if request.session_id.trim().is_empty() {
            return Err(TransportError::Protocol(
                "No target session for script run".into(),
            ));
        }
        if request.source.trim().is_empty() {
            return Err(TransportError::Protocol("Script content is empty".into()));
        }

        let run_id = match requested_run_id {
            Some(raw) => {
                let trimmed = raw.trim().to_string();
                if trimmed.is_empty() || trimmed.len() > 128 {
                    return Err(TransportError::Protocol("Invalid script run id".into()));
                }
                trimmed
            }
            None => Uuid::new_v4().to_string(),
        };

        let (log_tx, log_rx) = async_channel::bounded(256);
        let shared = Arc::new(ScriptRunShared {
            log_token: Mutex::default(),
            prompts: self.prompts.clone(),
            dialogs: self.dialogs.clone(),
            hooks,
            observer,
            timeout_dialogs: Default::default(),
            dialog_timeout_ms: self.dialog_timeout_ms,
            run_id: run_id.clone(),
            script_id: request.script_id.clone(),
            script_label: request.script_label.clone(),
            session_id: request.session_id.clone(),
            language: request.language,
            host: request.host.clone(),
            started_at: Utc::now().timestamp_millis(),
            status: Mutex::new(ScriptRunStatus::Running),
            activity: Mutex::default(),
            changes: self.changes.clone(),
            ended_at: Mutex::new(None),
            logs: Mutex::new(VecDeque::new()),
            notifications: Mutex::new(Vec::new()),
            error: Mutex::new(None),
            stopped: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            started: AtomicBool::new(false),
            settled: AtomicBool::new(false),
            pause_notify: Notify::new(),
            cancel: CancellationToken::new(),
            log_tx,
            log_rx,
        });

        let handle = ScriptRunHandle {
            shared: Arc::clone(&shared),
        };
        {
            let mut runs = self.runs.lock();
            if runs.iter().any(|r| r.run_id() == run_id) {
                return Err(TransportError::Protocol(format!(
                    "Script run id already exists: {run_id}"
                )));
            }
            runs.push(handle.clone());
            if runs.len() > 100 {
                runs.remove(0);
            }
        }

        shared.publish();
        let queue = self.queue_for_session(&request.session_id);

        tokio::spawn(async move {
            let _session_guard = tokio::select! {
                biased;
                _ = shared.cancel.cancelled() => {
                    shared.push_log("warn", "Stopped by user");
                    shared.finish(ScriptRunStatus::Cancelled, Some(STOP_REASON.into()));
                    return;
                }
                guard = queue.lock() => guard,
            };
            if shared.cancel.is_cancelled() {
                shared.push_log("warn", "Stopped by user");
                shared.finish(ScriptRunStatus::Cancelled, Some(STOP_REASON.into()));
                return;
            }
            shared.started.store(true, Ordering::SeqCst);
            let state = shared.clone();
            let result = tokio::task::spawn_blocking(move || {
                let result = javascript::execute(request, transport, output_buffer, state.clone());
                // Flush before releasing the session queue, including failed and stopped runs.
                let cleanup = state.stop_owned_log();
                result.and(cleanup)
            }).await;
            match result {
                _ if shared.cancel.is_cancelled() => {
                    shared.finish(ScriptRunStatus::Cancelled, Some(STOP_REASON.into()));
                }
                Ok(Ok(())) => {
                    shared.push_log("info", "Script completed successfully");
                    shared.finish(ScriptRunStatus::Completed, None);
                }
                Ok(Err(message)) => {
                    shared.push_log("error", &message);
                    shared.finish(ScriptRunStatus::Failed, Some(message));
                }
                Err(error) => shared.finish(ScriptRunStatus::Failed, Some(error.to_string())),
            }
        });

        Ok(handle)
    }

    /// Execute a script across multiple target sessions in `Parallel` or `Sequential` mode.
    pub async fn start_multi(
        &self,
        mode: ScriptRunMode,
        targets: Vec<(ScriptRunRequest, Arc<dyn TerminalTransport>, Arc<ScriptOutputBuffer>)>,
    ) -> Result<Vec<ScriptRunHandle>, TransportError> {
        if targets.is_empty() {
            return Err(TransportError::Protocol(
                "No target session for script run".into(),
            ));
        }
        let mut handles = Vec::with_capacity(targets.len());
        match mode {
            ScriptRunMode::Parallel => {
                for (req, transport, buf) in targets {
                    handles.push(self.start(req, transport, buf)?);
                }
            }
            ScriptRunMode::Sequential => {
                for (req, transport, buf) in targets {
                    let h = self.start(req, transport, buf)?;
                    let _ = h.wait().await;
                    handles.push(h);
                }
            }
        }
        Ok(handles)
    }
}

pub(super) async fn dispatch_script_dialog(
    shared: &Arc<ScriptRunShared>,
    kind: ScriptDialogKind,
    message: String,
) -> Result<Value, TransportError> {
    let default_when_headless = |k: &ScriptDialogKind| -> Value {
        match k {
            ScriptDialogKind::Alert => Value::Null,
            ScriptDialogKind::Confirm => Value::Bool(false),
            ScriptDialogKind::Prompt { default_value, .. } => Value::String(default_value.clone()),
            ScriptDialogKind::Form { .. } => json!({}),
            ScriptDialogKind::WaitForTimeout { .. } => Value::String("abort".into()),
        }
    };

    if let Some(dialog_tx) = shared.dialogs.as_ref() {
        // Timeout dialogs present as paused independently of a manual pause.
        // A losing Promise.race branch may be dropped without a reply.
        struct TimeoutGuard<'a>(&'a ScriptRunShared);
        impl Drop for TimeoutGuard<'_> {
            fn drop(&mut self) {
                self.0.timeout_dialogs.fetch_sub(1, Ordering::SeqCst);
                self.0.publish();
            }
        }
        let _timeout_guard = matches!(kind, ScriptDialogKind::WaitForTimeout { .. }).then(|| {
            shared.timeout_dialogs.fetch_add(1, Ordering::SeqCst);
            shared.publish();
            TimeoutGuard(shared)
        });
        let (response, answer) = async_channel::bounded(1);
        let req = ScriptDialogRequest {
            id: Uuid::new_v4(),
            run_id: shared.run_id.clone(),
            kind: kind.clone(),
            message,
            response,
        };
        dialog_tx
            .try_send(req)
            .map_err(|_| TransportError::Protocol("script dialog host is busy or closed".into()))?;
        let timeout = Duration::from_millis(shared.dialog_timeout_ms);
        return tokio::select! {
            _ = shared.cancel.cancelled() => Err(TransportError::Cancelled),
            _ = tokio::time::sleep(timeout) => Err(TransportError::Timeout("Dialog timed out".into())),
            reply = answer.recv() => match reply {
                Ok(ScriptDialogReply::Submitted(val)) => Ok(val),
                Ok(ScriptDialogReply::Cancelled) | Err(_) => Err(TransportError::Protocol("Dialog cancelled".into())),
            },
        };
    }

    if let ScriptDialogKind::Prompt {
        default_value,
        sensitive,
    } = &kind
    {
        if let Some(host) = shared.prompts.as_ref() {
            let (response, answer) = async_channel::bounded(1);
            let prompt = ScriptTextPrompt {
                id: Uuid::new_v4(),
                message,
                default_value: default_value.clone(),
                sensitive: *sensitive,
                response,
            };
            host.try_send(prompt).map_err(|_| {
                TransportError::Protocol("script dialog host is busy or closed".into())
            })?;
            let timeout = Duration::from_millis(shared.dialog_timeout_ms);
            return tokio::select! {
                _ = shared.cancel.cancelled() => Err(TransportError::Cancelled),
                _ = tokio::time::sleep(timeout) => Err(TransportError::Timeout("Dialog timed out".into())),
                value = answer.recv() => match value {
                    Ok(Some(v)) => Ok(Value::String(v)),
                    Ok(None) | Err(_) => Err(TransportError::Protocol("Dialog cancelled".into())),
                },
            };
        }
    }

    Ok(default_when_headless(&kind))
}

pub(super) fn prompt_wait_error(error: TransportError, operation: usize) -> TransportError {
    match error {
        TransportError::Timeout(_) => TransportError::Timeout(format!(
            "Step {operation}: shell prompt timed out. No later input was sent."
        )),
        other => other,
    }
}
