use super::*;

pub(super) const DEFAULT_MAX_BUFFER_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_RECORDED_STEPS: usize = 10_000;
pub const MAX_RECORDED_BYTES: usize = 2 * 1024 * 1024;
pub const SCRIPT_RECORDING_LIMIT_ERROR: &str =
    "Recording stopped because it reached the safety limit";
pub const STOP_REASON: &str = "Stopped by user";
pub(super) const MAX_LOG_LINES: usize = 1_000;
pub(super) const DEFAULT_WAIT_TIMEOUT_MS: u64 = 30_000;
pub(super) const DEFAULT_PROMPT_TIMEOUT_MS: u64 = 60_000;
pub(super) const DEFAULT_DIALOG_TIMEOUT_MS: u64 = 120_000;

/// Official default shell prompt suffixes (`electron/scripts/shellPromptPatterns.cjs`).
pub const DEFAULT_SHELL_PROMPT_SUFFIXES: &[&str] = &["# ", "$ ", "~# ", "~$ ", "% "];

// ===========================================================================
// ANSI Stripping & Live Output Ring Buffer
// ===========================================================================

/// Strip ANSI CSI, OSC, and 2-byte ESC escape sequences from raw terminal output.
pub fn strip_ansi_codes(input: &str) -> String {
    super::stream::TerminalStream::default().push(input.as_bytes()).replace("\r\n", "\n")
}

/// Checks whether the trailing text looks like an interactive shell prompt.
pub fn looks_like_shell_prompt(clean_text: &str) -> bool {
    prompt_index(clean_text).is_some()
}

pub(super) fn prompt_index(clean_text: &str) -> Option<usize> {
    let tail = clean_text.rsplit('\n').find(|line| !line.trim().is_empty())?;
    if let Some(index) = DEFAULT_SHELL_PROMPT_SUFFIXES.iter().position(|suffix| tail.ends_with(suffix)) {
        return Some(index);
    }
    static SHELL_END: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?:~[#$]\s*|[@][^\n]{0,120}[:][^\n]{0,120}[#$%]\s*)$").unwrap()
    });
    SHELL_END.is_match(tail).then_some(DEFAULT_SHELL_PROMPT_SUFFIXES.len())
}

// A PowerShell prompt occupies the entire unfinished line. Never match an
// arbitrary '>', a nested prompt, or a completed line of command output.
pub(super) fn local_prompt_index(text: &str, local: bool) -> Option<usize> {
    if !cfg!(windows) || !local {
        return None;
    }
    let line = text.rsplit('\n').next()?;
    let path = line.strip_prefix("PS ")?.strip_suffix("> ")?;
    let [drive, b':', b'\\', ..] = path.as_bytes() else { return None };
    (drive.is_ascii_alphabetic()
        && !path.contains(['<', '>', '|', '"', '?', '*', '/'])
        && !path[3..].contains(':')
        && !path.chars().any(char::is_control))
        .then_some(DEFAULT_SHELL_PROMPT_SUFFIXES.len() + 1)
}

pub(super) struct OutputBufferInner {
    stream: super::stream::TerminalStream,
    pub(super) text: String,
    pub(super) read_cursor: usize,
    pub(super) prompt_floor: usize,
    pub(super) max_bytes: usize,
    pub(super) closed: bool,
    pub(super) listeners: Vec<std::sync::Weak<ScriptOutputBuffer>>,
    pub(super) preserved: Option<(usize, usize, usize)>,
}

/// Thread-safe, ANSI-stripped incremental terminal output buffer supporting async `waitFor`.
pub struct ScriptOutputBuffer {
    pub(super) origin: Option<Arc<ScriptOutputBuffer>>,
    pub(super) connection_attempt: uuid::Uuid,
    pub(super) inner: Mutex<OutputBufferInner>,
    pub(super) notify: Notify,
}

impl Default for ScriptOutputBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_BUFFER_BYTES)
    }
}

impl ScriptOutputBuffer {
    pub fn connection_attempt(&self) -> uuid::Uuid { self.connection_attempt }

    pub fn new(max_bytes: usize) -> Self {
        Self {
            origin: None,
            connection_attempt: uuid::Uuid::new_v4(),
            inner: Mutex::new(OutputBufferInner {
                stream: Default::default(),
                text: String::new(),
                read_cursor: 0,
                prompt_floor: 0,
                max_bytes: max_bytes.max(4096),
                closed: false,
                listeners: Vec::new(),
                preserved: None,
            }),
            notify: Notify::new(),
        }
    }

    /// Append raw terminal bytes (automatically ANSI-stripped) and wake all waiters.
    pub fn push_bytes(&self, raw: &[u8]) {
        if raw.is_empty() {
            return;
        }
        let mut guard = self.inner.lock();
        let mut clean = guard.stream.push(raw);
        if clean.is_empty() {
            return;
        }
        if clean.contains("\r\n") {
            clean = clean.replace("\r\n", "\n");
        }
        self.append_locked(&mut guard, &clean);
    }

    fn append_locked(&self, guard: &mut OutputBufferInner, clean: &str) {
        {
            guard.preserved = None;
            guard.listeners.retain(|listener| {
                if let Some(view) = listener.upgrade() {
                    view.append_locked(&mut view.inner.lock(), clean);
                    true
                } else { false }
            });
            if clean.starts_with('\n') && guard.text.ends_with('\r') {
                guard.text.pop();
                guard.read_cursor = guard.read_cursor.min(guard.text.len());
                guard.prompt_floor = guard.prompt_floor.min(guard.text.len());
            }
            guard.text.push_str(clean);
            if guard.text.len() > guard.max_bytes {
                let mut drop_at = guard.text.len() - guard.max_bytes;
                while drop_at < guard.text.len() && !guard.text.is_char_boundary(drop_at) {
                    drop_at += 1;
                }
                guard.text.drain(..drop_at);
                guard.read_cursor = guard.read_cursor.saturating_sub(drop_at);
                guard.prompt_floor = guard.prompt_floor.saturating_sub(drop_at);
            }
        }
        self.notify.notify_waiters();
    }

    /// Clear buffered text and reset incremental cursor.
    pub fn clear(&self) {
        let mut guard = self.inner.lock();
        guard.preserved = None;
        guard.text.clear();
        guard.read_cursor = 0;
        guard.prompt_floor = 0;
    }

    // Preserve earlier output for explicit text matches, but never reuse an idle prompt.
    pub(super) fn begin_line(&self) {
        let mut guard = self.inner.lock();
        guard.preserved = None;
        guard.prompt_floor = guard.text.len();
    }

    /// The floor is maintained across ring truncation, including during a split write.
    pub(super) fn consume_before_line(&self) {
        let mut guard = self.inner.lock();
        guard.read_cursor = guard.read_cursor.max(guard.prompt_floor);
    }

    /// Mark the underlying session as closed so pending waiters abort promptly.
    pub fn mark_closed(&self) {
        {
            let mut guard = self.inner.lock();
            guard.closed = true;
            for child in guard.listeners.drain(..).filter_map(|w| w.upgrade()) { child.mark_closed(); }
        }
        self.notify.notify_waiters();
    }

    pub fn is_closed(&self) -> bool {
        self.inner.lock().closed
    }

    /// Read up to `max_bytes` from the tail of the ANSI-stripped output buffer.
    pub fn read_tail(&self, max_bytes: usize) -> String {
        let guard = self.inner.lock();
        if max_bytes == 0 || guard.text.len() <= max_bytes {
            return guard.text.clone();
        }
        let mut start = guard.text.len() - max_bytes;
        while start < guard.text.len() && !guard.text.is_char_boundary(start) {
            start += 1;
        }
        guard.text[start..].to_string()
    }

    /// Find literal text or an ECMAScript regular expression in unread output.
    /// Returns the matched text (and advances cursor past the match).
    pub async fn wait_for(
        &self,
        pattern: &str,
        is_regex: bool,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<String, TransportError> {
        let compiled = if is_regex {
            Some(
                js_pattern::JsPattern::wait(pattern)
                    .map_err(|e| TransportError::Protocol(format!("invalid waitFor regex: {e}")))?,
            )
        } else {
            None
        };

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.notify.notified();
            {
                let mut guard = self.inner.lock();
                let cursor = guard.read_cursor.min(guard.text.len());
                let slice = &guard.text[cursor..];
                let hit = if let Some(re) = &compiled {
                    re.find(slice, None)?
                } else {
                    slice.find(pattern).map(|start| (start, start + pattern.len()))
                };
                if let Some((start, end)) = hit {
                    let matched = slice[start..end].to_owned();
                    guard.read_cursor = cursor + end;
                    return Ok(matched);
                }
                if guard.closed {
                    return Err(TransportError::Io(
                        "terminal session closed while waiting for output".into(),
                    ));
                }
            }

            tokio::select! {
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = tokio::time::sleep_until(deadline) => {
                    return Err(TransportError::Timeout(format!(
                        "timed out after {}ms waiting for '{pattern}'",
                        timeout.as_millis()
                    )));
                }
                _ = notified => {}
            }
        }
    }

    /// Wait until any pattern in `patterns` (each `(pattern, is_regex)`) matches unread output.
    /// Returns the 0-based index of the first matching pattern (and advances cursor past the match).
    pub async fn wait_for_any(
        &self,
        patterns: &[(String, bool)],
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<i64, TransportError> {
        if patterns.is_empty() {
            return Err(TransportError::Protocol(
                "waitForAny requires at least one pattern".into(),
            ));
        }
        let mut compiled = Vec::with_capacity(patterns.len());
        for (pat, is_regex) in patterns {
            if *is_regex {
                let re = js_pattern::JsPattern::wait(pat).map_err(|e| {
                    TransportError::Protocol(format!("invalid waitForAny regex '{pat}': {e}"))
                })?;
                compiled.push((pat.as_str(), Some(re)));
            } else {
                compiled.push((pat.as_str(), None));
            }
        }

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.notify.notified();
            {
                let mut guard = self.inner.lock();
                let cursor = guard.read_cursor.min(guard.text.len());
                let slice = &guard.text[cursor..];
                for (idx, (pat, re_opt)) in compiled.iter().enumerate() {
                    let hit = if let Some(re) = re_opt {
                        re.find(slice, None)?
                    } else {
                        slice.find(pat).map(|s| (s, s + pat.len()))
                    };
                    if let Some((_, end)) = hit {
                        guard.read_cursor = cursor + end;
                        return Ok(idx as i64);
                    }
                }
                if guard.closed {
                    return Err(TransportError::Io(
                        "terminal session closed while waiting for output".into(),
                    ));
                }
            }

            tokio::select! {
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = tokio::time::sleep_until(deadline) => {
                    let label = patterns
                        .iter()
                        .map(|(p, _)| p.as_str())
                        .collect::<Vec<_>>()
                        .join(" | ");
                    return Err(TransportError::Timeout(format!(
                        "timed out after {}ms waiting for '{label}'",
                        timeout.as_millis()
                    )));
                }
                _ = notified => {}
            }
        }
    }

    /// Wait until an interactive shell prompt appears in unread terminal output.
    pub async fn wait_for_prompt(
        &self,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<usize, TransportError> {
        self.wait_for_session_prompt(timeout, cancel, false).await
    }

    pub(super) async fn wait_for_session_prompt(
        &self,
        timeout: Duration,
        cancel: &CancellationToken,
        local: bool,
    ) -> Result<usize, TransportError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.notify.notified();
            {
                let mut guard = self.inner.lock();
                if let Some((index, prompt_end, boundary)) = guard.preserved.take() {
                    if guard.read_cursor <= prompt_end {
                        guard.read_cursor = boundary;
                        return Ok(index);
                    }
                }
                let cursor = guard.read_cursor.max(guard.prompt_floor).min(guard.text.len());
                let slice = &guard.text[cursor..];
                if let Some(index) = prompt_index(slice).or_else(|| {
                    let complete = cursor == 0
                        || guard.text.as_bytes()[cursor - 1] == b'\n'
                        || slice.contains('\n');
                    local_prompt_index(slice, local && complete)
                }) {
                    guard.read_cursor = guard.text.len();
                    return Ok(index);
                }
                if guard.closed {
                    return Err(TransportError::Io(
                        "terminal session closed while waiting for prompt".into(),
                    ));
                }
            }

            tokio::select! {
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = tokio::time::sleep_until(deadline) => {
                    return Err(TransportError::Timeout(format!(
                        "timed out after {}ms waiting for shell prompt",
                        timeout.as_millis()
                    )));
                }
                _ = notified => {}
            }
        }
    }
}

// ===========================================================================
// 1. Real Snippet Execution (Templates, noAutoRun, Paste vs LineDelay, Multi-Host)
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SnippetMultiLineMode {
    Paste,
    LineDelay { delay_ms: u64 },
}

impl Default for SnippetMultiLineMode {
    fn default() -> Self {
        Self::Paste
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnippetExecConfig {
    pub command: String,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
    #[serde(default)]
    pub no_auto_run: bool,
    #[serde(default)]
    pub multi_line_mode: SnippetMultiLineMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetVariableSpec {
    pub name: String,
    pub default_value: Option<String>,
}

/// Parse `{{var}}`, `{{var|default}}`, and `{{var:default}}` placeholders while preserving
/// Go-template tokens (`{{.Names}}`, `{{range .}}`, `{{end}}`).
pub fn extract_snippet_variables(command: &str) -> Vec<SnippetVariableSpec> {
    let re = Regex::new(r"\{\{\s*([^}|:]+?)(?:\s*[|:]\s*([^}]*))?\s*\}\}").unwrap();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cap in re.captures_iter(command) {
        let name = cap[1].trim();
        if is_go_template_token(name) || name.is_empty() {
            continue;
        }
        if seen.insert(name.to_string()) {
            let default_value = cap.get(2).map(|m| m.as_str().to_string());
            out.push(SnippetVariableSpec {
                name: name.to_string(),
                default_value,
            });
        }
    }
    out
}

/// Expand snippet template variables. Returns an error listing any missing required variables.
pub fn expand_snippet_template(
    command: &str,
    values: &BTreeMap<String, String>,
) -> Result<String, TransportError> {
    let re = Regex::new(r"\{\{\s*([^}|:]+?)(?:\s*[|:]\s*([^}]*))?\s*\}\}").unwrap();
    let mut missing = Vec::new();
    let mut out = String::with_capacity(command.len());
    let mut last = 0;

    for cap in re.captures_iter(command) {
        let m = cap.get(0).unwrap();
        let name = cap[1].trim();
        if is_go_template_token(name) || name.is_empty() {
            continue;
        }
        out.push_str(&command[last..m.start()]);
        let def = cap.get(2).map(|d| d.as_str());
        if let Some(val) = values.get(name) {
            out.push_str(val);
        } else if let Some(d) = def {
            out.push_str(d);
        } else if !missing.iter().any(|x| x == name) {
            missing.push(name.to_string());
        }
        last = m.end();
    }
    out.push_str(&command[last..]);

    if !missing.is_empty() {
        return Err(TransportError::Protocol(format!(
            "missing required snippet variables: {}",
            missing.join(", ")
        )));
    }
    Ok(out)
}

pub(super) fn is_go_template_token(name: &str) -> bool {
    let trimmed = name.trim().trim_matches('-').trim();
    if trimmed.starts_with('.') || trimmed.starts_with('$') {
        return true;
    }
    let first = trimmed.split_whitespace().next().unwrap_or("");
    matches!(first, "if" | "else" | "end" | "range" | "with" | "break" | "continue")
}

/// Execute a snippet on a single live `TerminalTransport`.
pub async fn execute_snippet(
    transport: &Arc<dyn TerminalTransport>,
    config: &SnippetExecConfig,
    cancel: &CancellationToken,
) -> Result<String, TransportError> {
    let expanded = expand_snippet_template(&config.command, &config.variables)?;
    let normalized = expanded.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    if lines.len() <= 1 || matches!(config.multi_line_mode, SnippetMultiLineMode::Paste) {
        let mut payload = normalized.replace('\n', "\r");
        if !config.no_auto_run && !payload.ends_with('\r') {
            payload.push('\r');
        }
        transport.write(Bytes::from(payload)).await?;
        return Ok(expanded);
    }

    let SnippetMultiLineMode::LineDelay { delay_ms } = config.multi_line_mode else {
        unreachable!();
    };
    for (idx, line) in lines.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let is_last = idx + 1 == lines.len();
        let mut wire = (*line).to_string();
        if !is_last || !config.no_auto_run {
            wire.push('\r');
        }
        transport.write(Bytes::from(wire)).await?;
        if !is_last && delay_ms > 0 {
            tokio::select! {
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
            }
        }
    }
    Ok(expanded)
}

#[derive(Debug, Clone)]
pub struct MultiHostSnippetResult {
    pub session_id: String,
    pub result: Result<String, String>,
}

/// Execute a snippet across multiple live terminal sessions (concurrently or sequentially).
pub async fn execute_snippet_multi_host(
    targets: Vec<(String, Arc<dyn TerminalTransport>)>,
    config: &SnippetExecConfig,
    parallel: bool,
    cancel: &CancellationToken,
) -> Vec<MultiHostSnippetResult> {
    if !parallel {
        let mut results = Vec::with_capacity(targets.len());
        for (session_id, transport) in targets {
            let res = execute_snippet(&transport, config, cancel)
                .await
                .map_err(|e| e.to_string());
            results.push(MultiHostSnippetResult {
                session_id,
                result: res,
            });
        }
        return results;
    }

    let mut handles = Vec::with_capacity(targets.len());
    for (session_id, transport) in targets {
        let cfg = config.clone();
        let tok = cancel.clone();
        handles.push(tokio::spawn(async move {
            let res = execute_snippet(&transport, &cfg, &tok)
                .await
                .map_err(|e| e.to_string());
            MultiHostSnippetResult {
                session_id,
                result: res,
            }
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        match h.await {
            Ok(item) => results.push(item),
            Err(e) => results.push(MultiHostSnippetResult {
                session_id: String::new(),
                result: Err(format!("snippet task panicked: {e}")),
            }),
        }
    }
    results
}
