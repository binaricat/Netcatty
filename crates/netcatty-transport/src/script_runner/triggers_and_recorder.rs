use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScriptTriggerKind {
    OnConnect,
    OnOutput { pattern: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptTriggerBinding {
    pub id: String,
    pub script_id: String,
    pub script_label: String,
    pub language: ScriptLanguage,
    pub source: String,
    pub host_id: Option<String>, // None = matches any host
    pub kind: ScriptTriggerKind,
    #[serde(default = "default_trigger_cooldown_ms")]
    pub cooldown_ms: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

pub(super) fn default_trigger_cooldown_ms() -> u64 {
    3_000
}

pub(super) fn default_true() -> bool {
    true
}

pub(super) struct CompiledTrigger {
    pub(super) binding: ScriptTriggerBinding,
    pub(super) regex: Option<js_pattern::JsPattern>,
}

/// Watches session connect events and live terminal output streams to fire bound scripts.
pub struct ScriptTriggerEngine {
    pub(super) triggers: Mutex<Vec<CompiledTrigger>>,
    pub(super) last_fired: Mutex<HashMap<(String, String), Instant>>, // (session_id, trigger_id) -> Instant
    pub(super) line_buffers: Mutex<HashMap<String, String>>,
    pub(super) connect_pending: Mutex<HashMap<String, Vec<String>>>,
    pub(super) output_scans: Mutex<HashMap<String, SessionOutputScan>>,
}

#[derive(Default)]
pub(super) struct SessionOutputScan {
    stream: super::stream::TerminalStream,
    pub(super) triggers: Vec<CompiledTrigger>,
    pub(super) window: crate::output_triggers::OutputTriggerScanBuffer,
    pub(super) alternate_screen: crate::output_triggers::AlternateScreenFilter,
    pub(super) echo: crate::output_triggers::InputEchoSuppressor,
    pub(super) queue: crate::output_triggers::DeferredOutputTriggerQueue,
    pub(super) last_match_end: HashMap<String, usize>,
    pub(super) run_active: bool,
    pub(super) scheduled: bool,
}

/// Result of one [`ScriptTriggerEngine::flush_output`] call. `more` means queued work remains and
/// the caller must flush again after `OUTPUT_TRIGGER_SCAN_DELAY`.
#[derive(Debug, Clone, Default)]
pub struct OutputTriggerFlush {
    pub binding: Option<ScriptTriggerBinding>,
    pub more: bool,
}

impl SessionOutputScan {
    pub(super) fn reset_scan(&mut self) {
        self.window.reset();
        self.last_match_end.clear();
    }

    pub(super) fn apply(&mut self, step: crate::output_triggers::QueueStep) -> Option<ScriptTriggerBinding> {
        use crate::output_triggers::QueueStep;
        match step {
            QueueStep::Input => None,
            QueueStep::InputOverflow(lines) => {
                self.echo.mark_uncertain(lines);
                self.reset_scan();
                None
            }
            QueueStep::DroppedOutput(chunk) => {
                self.reset_scan();
                let visible = self.alternate_screen.filter(&chunk);
                self.stream.push(visible.as_bytes());
                None
            }
            QueueStep::DroppedOverflow(toggle) => {
                self.reset_scan();
                self.stream = Default::default();
                self.alternate_screen.reset_pending_escape();
                if let Some(enter) = toggle {
                    self.alternate_screen.set_in_alternate_screen(enter);
                }
                None
            }
            QueueStep::Output(chunk) => self.scan_output(&chunk),
        }
    }

    pub(super) fn scan_output(&mut self, chunk: &str) -> Option<ScriptTriggerBinding> {
        let visible = self.alternate_screen.filter(chunk);
        if self.alternate_screen.in_alternate_screen() {
            return None;
        }
        let clean = self.stream.push(visible.as_bytes()).replace("\r\n", "\n");
        let kept: String = clean
            .split_inclusive('\n')
            .filter(|_| !self.echo.consume_output_line())
            .collect();
        if kept.is_empty() || self.triggers.is_empty() {
            return None;
        }
        let window = self.window.append(&kept);
        if self.run_active {
            return None;
        }
        for trigger in &self.triggers {
            let Some(regex) = trigger.regex.as_ref() else { continue };
            let Some((_, end)) = regex.find(&window.text, Some(window.min_end_offset)).ok().flatten() else {
                continue;
            };
            let match_end = window.base_offset + end;
            if self
                .last_match_end
                .get(&trigger.binding.id)
                .is_some_and(|previous| match_end <= *previous)
            {
                continue;
            }
            self.last_match_end.insert(trigger.binding.id.clone(), match_end);
            return Some(trigger.binding.clone());
        }
        None
    }
}


impl Default for ScriptTriggerEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptTriggerEngine {
    pub fn new() -> Self {
        Self {
            triggers: Mutex::new(Vec::new()),
            last_fired: Mutex::new(HashMap::new()),
            line_buffers: Mutex::new(HashMap::new()),
            connect_pending: Mutex::new(HashMap::new()),
            output_scans: Mutex::new(HashMap::new()),
        }
    }

    pub fn register(&self, binding: ScriptTriggerBinding) -> Result<(), TransportError> {
        let regex = match &binding.kind {
            ScriptTriggerKind::OnOutput { pattern } => Some(
                js_pattern::JsPattern::trigger(pattern)
                    .map_err(|e| TransportError::Protocol(format!("invalid trigger regex: {e}")))?,
            ),
            ScriptTriggerKind::OnConnect => None,
        };
        let mut guard = self.triggers.lock();
        guard.retain(|t| t.binding.id != binding.id);
        guard.push(CompiledTrigger { binding, regex });
        Ok(())
    }

    pub fn unregister(&self, trigger_id: &str) -> bool {
        let mut guard = self.triggers.lock();
        let before = guard.len();
        guard.retain(|t| t.binding.id != trigger_id);
        guard.len() != before
    }

    pub fn list(&self) -> Vec<ScriptTriggerBinding> {
        self.triggers
            .lock()
            .iter()
            .map(|t| t.binding.clone())
            .collect()
    }

    pub fn clear_session(&self, session_id: &str) {
        self.line_buffers.lock().remove(session_id);
        self.output_scans.lock().remove(session_id);
        self.last_fired
            .lock()
            .retain(|(sid, _), _| sid != session_id);
    }

    /// Queue local keyboard input for the output scanner, in arrival order. Returns true when a
    /// flush must be scheduled (`scheduleFlush` in `useOutputTriggers.ts`).
    pub fn note_local_input(&self, session_id: &str, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return false;
        }
        let text = String::from_utf8_lossy(bytes);
        let mut scans = self.output_scans.lock();
        let Some(scan) = scans.get_mut(session_id) else { return false };
        if scan.triggers.is_empty() {
            return false;
        }
        scan.queue.enqueue_input(&text);
        !std::mem::replace(&mut scan.scheduled, true)
    }

    /// Replace the `onOutput` triggers scanned for `session_id`. Invalid patterns are skipped,
    /// as in `useOutputTriggers.ts`, and scanning restarts from an empty window.
    pub fn bind_output_triggers(&self, session_id: &str, bindings: Vec<ScriptTriggerBinding>) {
        let triggers = bindings
            .into_iter()
            .filter_map(|binding| {
                let ScriptTriggerKind::OnOutput { pattern } = &binding.kind else {
                    return None;
                };
                let regex = js_pattern::JsPattern::trigger(pattern).ok()?;
                Some(CompiledTrigger {
                    regex: Some(regex),
                    binding,
                })
            })
            .collect();
        let mut scans = self.output_scans.lock();
        let scan = scans.entry(session_id.to_string()).or_default();
        scan.triggers = triggers;
        scan.reset_scan();
        scan.alternate_screen.reset();
        scan.echo = Default::default();
        scan.queue = Default::default();
    }

    /// While a script runs on the session, output is still scanned into the window but no
    /// trigger fires (`isSessionScriptRunActive` in `useOutputTriggers.ts`).
    pub fn set_session_run_active(&self, session_id: &str, active: bool) {
        self.output_scans
            .lock()
            .entry(session_id.to_string())
            .or_default()
            .run_active = active;
    }

    /// Queue PTY output for the deferred scanner. Returns true when a flush must be scheduled.
    /// Output for a session without `onOutput` triggers is not queued (`appendOutput`).
    pub fn enqueue_output(&self, session_id: &str, raw_bytes: &[u8]) -> bool {
        if raw_bytes.is_empty() {
            return false;
        }
        let raw_text = String::from_utf8_lossy(raw_bytes);
        let mut scans = self.output_scans.lock();
        let Some(scan) = scans.get_mut(session_id) else { return false };
        if scan.triggers.is_empty() {
            return false;
        }
        scan.queue.enqueue_output(&raw_text);
        !std::mem::replace(&mut scan.scheduled, true)
    }

    /// Drain queued input and output for `session_id` within one flush budget. Stops at the first
    /// trigger that fires and leaves the remaining work queued for the next flush.
    pub fn flush_output(&self, session_id: &str) -> OutputTriggerFlush {
        let mut scans = self.output_scans.lock();
        let Some(scan) = scans.get_mut(session_id) else {
            return OutputTriggerFlush::default();
        };
        let mut queue = std::mem::take(&mut scan.queue);
        let mut fired = None;
        let more = queue.flush(Instant::now(), &mut |step| {
            fired = scan.apply(step);
            fired.is_none()
        });
        scan.queue = queue;
        scan.scheduled = more;
        OutputTriggerFlush { binding: fired, more }
    }


    pub fn queue_connect_scripts(&self, session_id: &str, script_ids: Vec<String>) {
        self.connect_pending.lock().insert(session_id.to_string(), script_ids);
    }

    pub fn pop_connect_script(&self, session_id: &str) -> Option<String> {
        let mut pending = self.connect_pending.lock();
        let queue = pending.get_mut(session_id)?;
        if queue.is_empty() {
            pending.remove(session_id);
            return None;
        }
        Some(queue.remove(0))
    }

    pub(super) fn consume_echo_line(&self, session_id: &str) -> bool {
        self.output_scans
            .lock()
            .get_mut(session_id)
            .is_some_and(|scan| scan.echo.consume_output_line())
    }

    /// Fire all enabled `OnConnect` triggers matching `host_id`.
    pub fn fire_on_connect(
        &self,
        session_id: &str,
        host_id: Option<&str>,
        host: &ScriptHostMetadata,
        transport: &Arc<dyn TerminalTransport>,
        output_buffer: &Arc<ScriptOutputBuffer>,
        runner: &ScriptRunner,
    ) -> Vec<ScriptRunHandle> {
        let matching: Vec<ScriptTriggerBinding> = self
            .triggers
            .lock()
            .iter()
            .filter(|t| {
                t.binding.enabled
                    && matches!(t.binding.kind, ScriptTriggerKind::OnConnect)
                    && host_matches(t.binding.host_id.as_deref(), host_id)
            })
            .map(|t| t.binding.clone())
            .collect();

        let mut handles = Vec::new();
        for binding in matching {
            let req = ScriptRunRequest {
                script_id: binding.script_id,
                script_label: binding.script_label,
                language: binding.language,
                source: binding.source,
                session_id: session_id.to_string(),
                host: host.clone(),
            };
            if let Ok(h) = runner.start(req, Arc::clone(transport), Arc::clone(output_buffer)) {
                handles.push(h);
            }
        }
        handles
    }

    /// Feed raw terminal output bytes, strip ANSI, inspect complete + trailing lines against
    /// `OnOutput` triggers (honoring per-trigger `cooldown_ms`), and spawn matching scripts.
    pub fn on_output_bytes(
        &self,
        session_id: &str,
        host_id: Option<&str>,
        raw_bytes: &[u8],
        host: &ScriptHostMetadata,
        transport: &Arc<dyn TerminalTransport>,
        output_buffer: &Arc<ScriptOutputBuffer>,
        runner: &ScriptRunner,
    ) -> Vec<ScriptRunHandle> {
        if raw_bytes.is_empty() {
            return Vec::new();
        }
        let clean = strip_ansi_codes(&String::from_utf8_lossy(raw_bytes));
        if clean.is_empty() {
            return Vec::new();
        }

        // Accumulate partial lines so patterns split across TCP packets still match
        let lines_to_check: Vec<String> = {
            let mut buffers = self.line_buffers.lock();
            let entry = buffers.entry(session_id.to_string()).or_default();
            entry.push_str(&clean);
            if entry.len() > 8192 {
                let mut drop_at = entry.len() - 4096;
                while drop_at < entry.len() && !entry.is_char_boundary(drop_at) {
                    drop_at += 1;
                }
                entry.drain(..drop_at);
            }
            let mut lines = Vec::new();
            while let Some(pos) = entry.find('\n') {
                let line = entry[..pos].to_string();
                entry.drain(..=pos);
                lines.push(line);
            }
            if !entry.is_empty() {
                lines.push(entry.clone());
            }
            lines
                .into_iter()
                .filter(|_| !self.consume_echo_line(session_id))
                .collect()
        };

        let now = Instant::now();
        let to_fire: Vec<ScriptTriggerBinding> = {
            let triggers = self.triggers.lock();
            let mut last_fired = self.last_fired.lock();
            let mut fired = Vec::new();
            for t in triggers.iter() {
                if !t.binding.enabled || !host_matches(t.binding.host_id.as_deref(), host_id) {
                    continue;
                }
                let Some(ref re) = t.regex else { continue };
                let matched = lines_to_check.iter().any(|l| re.find(l, None).ok().flatten().is_some());
                if !matched {
                    continue;
                }
                let key = (session_id.to_string(), t.binding.id.clone());
                if let Some(prev) = last_fired.get(&key) {
                    if now.duration_since(*prev) < Duration::from_millis(t.binding.cooldown_ms) {
                        continue;
                    }
                }
                last_fired.insert(key, now);
                fired.push(t.binding.clone());
            }
            fired
        };

        let mut handles = Vec::new();
        for binding in to_fire {
            let req = ScriptRunRequest {
                script_id: binding.script_id,
                script_label: binding.script_label,
                language: binding.language,
                source: binding.source,
                session_id: session_id.to_string(),
                host: host.clone(),
            };
            if let Ok(h) = runner.start(req, Arc::clone(transport), Arc::clone(output_buffer)) {
                handles.push(h);
            }
        }
        handles
    }
}

pub(super) fn host_matches(filter: Option<&str>, actual: Option<&str>) -> bool {
    match filter {
        None | Some("") => true,
        Some(req) => actual == Some(req),
    }
}

// ===========================================================================
// 4. Real Script Recorder (Captures Live Terminal Input + Prompt Waits -> JavaScript)
// ===========================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RecordedStep {
    SendLine {
        value: String,
        #[serde(default)]
        sensitive: bool,
    },
    WaitForText {
        value: String,
        timeout_ms: u64,
    },
    WaitForPrompt {
        timeout_ms: u64,
    },
    Sleep {
        ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingAppendResult {
    Ok,
    Error(String),
    LimitReached {
        error: String,
        steps: Vec<RecordedStep>,
        code: String,
    },
}

/// Records live user commands & prompt arrivals from a terminal session and generates
/// directly runnable JavaScript automation scripts.
pub struct ScriptRecorder {
    pub(super) generation: u64,
    pub(super) active: bool,
    pub(super) session_id: Option<String>,
    pub(super) started_at: Option<TimestampMs>,
    pub(super) last_timestamp_ms: Option<TimestampMs>,
    pub(super) total_bytes: usize,
    pub(super) input_line_buf: String,
    pub(super) private_pending: bool,
    pub(super) steps: Vec<RecordedStep>,
}

impl Default for ScriptRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptRecorder {
    pub fn new() -> Self {
        Self {
            generation: 0,
            active: false,
            session_id: None,
            started_at: None,
            last_timestamp_ms: None,
            total_bytes: 0,
            input_line_buf: String::new(),
            private_pending: false,
            steps: Vec::new(),
        }
    }

    pub fn start(&mut self, session_id: impl Into<String>) {
        let now = Utc::now().timestamp_millis();
        self.generation = self.generation.wrapping_add(1);
        self.active = true;
        self.session_id = Some(session_id.into());
        self.started_at = Some(now);
        self.last_timestamp_ms = Some(now);
        self.total_bytes = 0;
        self.input_line_buf.clear();
        self.private_pending = false;
        self.steps.clear();
    }

    pub fn stop(&mut self) -> Vec<RecordedStep> {
        // Stopping does not submit an unfinished shell command.
        self.input_line_buf.clear();
        self.private_pending = false;
        self.active = false;
        self.steps.clone()
    }

    pub fn is_recording(&self) -> bool {
        self.active
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn steps(&self) -> &[RecordedStep] {
        &self.steps
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Official `handleRecordingAppendStep` semantics (`scriptBridge.cjs:785-833`):
    /// inserts `{ Sleep }` when gap > 1000ms before `SendLine`, enforces BOTH
    /// `MAX_RECORDED_STEPS` (10,000) and `MAX_RECORDED_BYTES` (2 MiB), and stops
    /// recording returning retained steps & generated JS code without keeping an
    /// over-budget step.
    pub fn append_step_at(&mut self, step: RecordedStep, now_ms: TimestampMs) -> RecordingAppendResult {
        if !self.active {
            return RecordingAppendResult::Error("Recording not started".into());
        }
        let mut additions = Vec::with_capacity(2);
        if matches!(step, RecordedStep::SendLine { .. }) {
            if let Some(last) = self.last_timestamp_ms {
                let gap = now_ms.saturating_sub(last);
                if gap > 1000 {
                    additions.push(RecordedStep::Sleep { ms: gap as u64 });
                }
            }
        }
        additions.push(step);

        let mut addition_bytes = 0usize;
        for addition in &additions {
            match serde_json::to_vec(addition) {
                Ok(encoded) => addition_bytes += encoded.len(),
                Err(_) => return RecordingAppendResult::Error("Invalid recording step".into()),
            }
        }

        let next_steps = self.steps.len() + additions.len();
        let next_bytes = self.total_bytes + addition_bytes;
        let exceeds = next_steps > MAX_RECORDED_STEPS || next_bytes > MAX_RECORDED_BYTES;
        if !exceeds {
            self.steps.extend(additions);
            self.total_bytes = next_bytes;
            self.last_timestamp_ms = Some(now_ms);
        }

        if exceeds
            || self.steps.len() >= MAX_RECORDED_STEPS
            || self.total_bytes >= MAX_RECORDED_BYTES
        {
            self.active = false;
            let retained = self.steps.clone();
            let code = if retained.is_empty() {
                String::new()
            } else {
                steps_to_code(&retained, ScriptLanguage::JavaScript)
            };
            return RecordingAppendResult::LimitReached {
                error: SCRIPT_RECORDING_LIMIT_ERROR.to_string(),
                steps: retained,
                code,
            };
        }
        RecordingAppendResult::Ok
    }

    pub fn current_recording(&self, id: &str) -> Option<u64> {
        (self.active && self.session_id() == Some(id)).then_some(self.generation)
    }

    pub fn input_written(&mut self, generation: u64, bytes: &[u8], sensitive: bool) {
        if self.active && self.generation == generation {
            self.record_input(&String::from_utf8_lossy(bytes), sensitive);
        }
    }

    pub fn input_for_session(&mut self, id: &str, bytes: &[u8], sensitive: bool) {
        if let Some(generation) = self.current_recording(id) {
            self.input_written(generation, bytes, sensitive);
        }
    }

    /// Record raw user keystrokes sent to the terminal (`\r` / `\n` commits a `SendLine` step).
    pub fn record_input(&mut self, input: &str, sensitive: bool) {
        if !self.active || self.steps.len() >= MAX_RECORDED_STEPS {
            return;
        }
        let input = if let Some(paste) = input.strip_prefix("\x1b[200~") {
            if let Some(payload) = paste.strip_suffix("\x1b[201~\r") {
                self.private_pending |= sensitive;
                if self.private_pending { self.input_line_buf.clear(); } else { self.input_line_buf.push_str(payload); }
                self.flush_pending_input();
                return;
            }
            paste.strip_suffix("\x1b[201~").unwrap_or(paste)
        } else if input.starts_with('\x1b') {
            // Cursor keys, history navigation and shell editing escape sequences are not text.
            return;
        } else { input };
        for ch in input.chars() {
            if sensitive {
                self.input_line_buf.clear();
                self.private_pending = true;
            }
            match ch {
                '\r' | '\n' => {
                    self.flush_pending_input();
                }
                '\u{0015}' => { self.input_line_buf.clear(); }
                '\u{0008}' | '\u{007f}' => {
                    self.input_line_buf.pop();
                }
                c if !self.private_pending && !c.is_control() => {
                    self.input_line_buf.push(c);
                }
                _ => {}
            }
        }
    }

    pub(super) fn flush_pending_input(&mut self) {
        self.flush_pending_input_at(chrono::Utc::now().timestamp_millis());
    }

    /// Flush buffered user keystrokes through `append_step_at` so pauses `> 1000ms`
    /// emit `RecordedStep::Sleep` before `SendLine` (`sidepanel-324`).
    pub(super) fn flush_pending_input_at(&mut self, now_ms: TimestampMs) {
        let sensitive = std::mem::take(&mut self.private_pending);
        let cmd = std::mem::take(&mut self.input_line_buf);
        if (!sensitive && cmd.trim().is_empty()) || self.steps.len() >= MAX_RECORDED_STEPS {
            return;
        }
        let send = RecordedStep::SendLine {
            value: cmd,
            sensitive,
        };
        if !matches!(self.append_step_at(send, now_ms), RecordingAppendResult::Ok) {
            return;
        }
        let _ = self.append_step_at(
            RecordedStep::WaitForPrompt {
                // Electron recordings explicitly wait 30s, unlike hand-written scripts.
                timeout_ms: 30_000,
            },
            now_ms,
        );
    }

    pub(super) fn push_step_bounded(&mut self, step: RecordedStep) -> bool {
        if !self.active || self.steps.len() >= MAX_RECORDED_STEPS {
            return false;
        }
        let Ok(encoded) = serde_json::to_vec(&step) else {
            return false;
        };
        let next_bytes = self.total_bytes.saturating_add(encoded.len());
        if next_bytes > MAX_RECORDED_BYTES {
            self.active = false;
            return false;
        }
        self.total_bytes = next_bytes;
        self.steps.push(step);
        true
    }

    pub fn push_step(&mut self, step: RecordedStep) {
        let _ = self.push_step_bounded(step);
    }

    /// Emit a clean, directly runnable JavaScript automation script from recorded steps.
    pub fn generate_code(&self, language: ScriptLanguage) -> String {
        steps_to_code(&self.steps, language)
    }
}

/// Convert recorded steps into runnable JavaScript source code.
pub fn steps_to_code(steps: &[RecordedStep], language: ScriptLanguage) -> String {
    match language {
        ScriptLanguage::JavaScript => {
            let mut lines = vec![
                "// Auto-generated by Netcatty Script Recorder".to_string(),
                "async function main() {".to_string(),
            ];
            for (index, step) in steps.iter().enumerate() {
                match step {
                    RecordedStep::SendLine { value, sensitive } => {
                        let escaped = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
                        if *sensitive {
                            lines.push(format!(r#"  const sensitiveValue{index} = await nct.dialog.prompt("Enter sensitive value", "", {{ sensitive: true }});"#));
                            lines.push(format!("  await nct.screen.sendLine(sensitiveValue{index}, {{ sensitive: true }});"));
                        } else {
                            lines.push(format!("  await nct.screen.sendLine({escaped});"));
                        }
                    }
                    RecordedStep::WaitForText { value, timeout_ms } => {
                        let escaped = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
                        lines.push(format!("  await nct.screen.waitForText({escaped}, {timeout_ms});"));
                    }
                    RecordedStep::WaitForPrompt { timeout_ms } => {
                        lines.push(format!("  await nct.screen.waitForPrompt({timeout_ms});"));
                    }
                    RecordedStep::Sleep { ms } => {
                        lines.push(format!("  await nct.session.sleep({ms});"));
                    }
                }
            }
            lines.push("}".to_string());
            lines.push("".to_string());
            lines.push("await main();".to_string());
            lines.join("\n")
        }
    }
}
