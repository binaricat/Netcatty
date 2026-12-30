use super::*;

/// Normalize AI provider base URLs cleanly so Anthropic/OpenAI-compatible custom URLs
/// never double-append `/v1/v1` (#15 #4614).
pub fn normalize_provider_base_url(provider: AiProviderKind, raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return match provider {
            AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible => {
                "https://api.openai.com/v1".into()
            }
            AiProviderKind::Anthropic => "https://api.anthropic.com/v1".into(),
            AiProviderKind::GoogleGemini => {
                "https://generativelanguage.googleapis.com/v1beta".into()
            }
        };
    }

    let bare_host = |base: &str| {
        reqwest::Url::parse(base)
            .map(|url| url.path().is_empty() || url.path() == "/")
            .unwrap_or_else(|_| !base.contains('/'))
    };
    match provider {
        AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible if bare_host(trimmed) => format!("{trimmed}/v1"),
        AiProviderKind::Anthropic => {
            let base = trimmed.strip_suffix("/messages").unwrap_or(trimmed);
            if bare_host(base) || base == "https://ark.cn-beijing.volces.com/api/plan" {
                format!("{base}/v1")
            } else {
                base.to_owned()
            }
        }
        AiProviderKind::GoogleGemini if bare_host(trimmed) => format!("{trimmed}/v1beta"),
        _ => trimmed.to_owned(),
    }
}

/// Stateful incremental UTF-8 decoder that buffers trailing incomplete multi-byte UTF-8
/// codepoints across arbitrary TCP/SSE chunk boundaries (#15 #3643).
#[derive(Debug, Default)]
pub struct IncrementalUtf8Decoder {
    pub(super) pending: Vec<u8>,
}

impl IncrementalUtf8Decoder {
    pub fn push(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    out.push_str(valid);
                    self.pending.clear();
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        out.push_str(std::str::from_utf8(&self.pending[..valid_up_to]).unwrap());
                    }
                    match err.error_len() {
                        Some(invalid_len) => {
                            out.push('\u{FFFD}');
                            self.pending.drain(..valid_up_to + invalid_len);
                        }
                        None => {
                            // Incomplete trailing multi-byte sequence: keep for next chunk
                            if valid_up_to > 0 {
                                self.pending.drain(..valid_up_to);
                            }
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let s = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        s
    }
}

// ---------------------------------------------------------------------------
// Multi-Line Shell Prompt Readiness Detector (#15 #4703, #4637)
// ---------------------------------------------------------------------------

/// Strip ANSI CSI/OSC sequences and check whether the last 2-3 non-empty lines look
/// like an interactive shell prompt (bash, zsh, macOS default zsh, Starship 2-line,
/// Kali 2-line, Powerlevel10k right-clock, Fish).
pub fn is_shell_prompt_ready(screen_tail: &str) -> bool {
    let stripped = strip_ansi_sequences(screen_tail);
    let non_empty: Vec<&str> = stripped
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let Some(&last) = non_empty.last() else {
        return false;
    };
    let trimmed = last.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Strip trailing Powerlevel10k / right-side clock tokens if separated by >= 3 spaces
    let left_segment = trimmed.split("   ").next().unwrap_or(trimmed).trim_end();

    let ends_with_zsh_percent = left_segment == "%"
        || (left_segment.ends_with('%')
            && !left_segment
                .chars()
                .rev()
                .nth(1)
                .is_some_and(|c| c.is_ascii_digit()));

    left_segment.ends_with('$')
        || left_segment.ends_with('#')
        || ends_with_zsh_percent
        || left_segment.ends_with('>')
        || left_segment.ends_with('❯')
        || left_segment.ends_with('➜')
        || left_segment.ends_with('λ')
        || left_segment.ends_with("└─$")
        || left_segment.ends_with("└─#")
}

/// Remove ANSI CSI (`\x1b[...m`) and OSC (`\x1b]...\x07` / `\x1b\\`) escape codes.
pub fn strip_ansi_sequences(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'[' => {
                    i += 2;
                    while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                    continue;
                }
                b']' => {
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                _ => {
                    i += 2;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// External MCP Output IP / Secret Redaction (#15 #4668)
// ---------------------------------------------------------------------------

pub(crate) static MCP_IPV4: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
    Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}(?:[:.]\d{1,5})?\b").unwrap()
});
pub(crate) static MCP_IPV6: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
    Regex::new(r"\b(?:[0-9a-fA-F]{1,4}:){2,7}[0-9a-fA-F]{1,4}\b").unwrap()
});
pub(crate) static MCP_SECRET: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
    Regex::new(r"(?i)(bearer\s+|sk-[a-z0-9_-]{8,}|ghp_[a-z0-9]{12,})[^\s\x22']*").unwrap()
});

/// Redact IPv4 addresses, `ip.port` / `ip:port`, IPv6 addresses, and bearer/API tokens
/// from external MCP tool responses (#15 #4668).
pub fn redact_sensitive_mcp_output(text: &str) -> String {
    let step1 = MCP_IPV4.replace_all(text, "[REDACTED_IP]");
    let step2 = MCP_IPV6.replace_all(&step1, "[REDACTED_IP]");
    MCP_SECRET
        .replace_all(&step2, "[REDACTED_SECRET]")
        .into_owned()
}

/// Evaluate tool execution safety policy (`Observer`/`Confirm`/`Auto`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolPolicyDecision {
    Allow,
    RequireApproval,
    Deny(&'static str),
}

pub fn evaluate_tool_policy(mode: AiPermissionMode, is_write_tool: bool) -> ToolPolicyDecision {
    if !is_write_tool {
        return ToolPolicyDecision::Allow;
    }
    match mode {
        AiPermissionMode::Observer => {
            ToolPolicyDecision::Deny("Observer mode blocks write operations.")
        }
        AiPermissionMode::Confirm => ToolPolicyDecision::RequireApproval,
        AiPermissionMode::Auto => ToolPolicyDecision::Allow,
    }
}

/// Tool-aware policy, following Electron `buildCattyToolApproval`:
/// - `Observer` allows catalog tools whose policy sets `bypasses_observer_block`
///   (`terminal_stop`, `session_close`) — `cattyToolApproval.ts:64-67`;
/// - `Confirm` does not prompt for catalog write tools whose policy sets
///   `bypasses_approval` (`terminal_stop`, `session_close`) — `cattyToolApproval.ts:26-39`.
pub fn evaluate_tool_policy_for_tool(
    mode: AiPermissionMode,
    tool_name: &str,
    is_write_tool: bool,
) -> ToolPolicyDecision {
    if let Some(spec) = crate::ai_catalog::sidebar_spec_by_tool_name(tool_name) {
        if mode == AiPermissionMode::Observer && spec.policy.bypasses_observer_block {
            return ToolPolicyDecision::Allow;
        }
        if mode == AiPermissionMode::Confirm
            && is_write_tool
            && spec.policy.write
            && spec.policy.bypasses_approval
        {
            return ToolPolicyDecision::Allow;
        }
    }
    evaluate_tool_policy(mode, is_write_tool)
}

/// High-risk remote desktop chords (`Ctrl+Alt+Delete`, `Alt+F4`, `Win+R`, …) always need a
/// fresh approval, whatever the permission mode (`cattyToolApproval.ts:69-83`).
pub fn is_high_risk_remote_desktop_call(tool_name: &str, args: &Value) -> bool {
    let is_act = tool_name == "remote_desktop_act"
        || crate::ai_catalog::sidebar_spec_by_tool_name(tool_name)
            .is_some_and(|spec| spec.capability_id == "harness.remote_desktop.act");
    is_act
        && !netcatty_domain::remote_desktop::find_high_risk_remote_desktop_actions_from_input(args)
            .is_empty()
}

pub(super) static FRESH_HIGH_RISK_APPROVALS: std::sync::LazyLock<parking_lot::Mutex<HashMap<String, u32>>> =
    std::sync::LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

/// Record that the user freshly approved one high-risk remote desktop call, so the
/// app-side executor can lift its own high-risk guard for exactly that call.
pub fn record_fresh_high_risk_approval(args: &Value) {
    let Ok(key) = serde_json::to_string(args) else {
        return;
    };
    let mut approvals = FRESH_HIGH_RISK_APPROVALS.lock();
    *approvals.entry(key).or_insert(0) += 1;
}

/// Consume one recorded fresh high-risk approval for these exact arguments.
pub fn consume_fresh_high_risk_approval(args: &Value) -> bool {
    let Ok(key) = serde_json::to_string(args) else {
        return false;
    };
    let mut approvals = FRESH_HIGH_RISK_APPROVALS.lock();
    match approvals.get_mut(&key) {
        Some(count) if *count > 0 => {
            *count -= 1;
            if *count == 0 {
                approvals.remove(&key);
            }
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// CattyAiService Implementation (SSE Streaming + MCP Stdio/HTTP)
// ---------------------------------------------------------------------------

pub type ToolExecutorFn = Arc<
    dyn Fn(String, Value) -> futures::future::BoxFuture<'static, Result<String, String>>
        + Send
        + Sync,
>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobPermission {
    Automatic,
    Rule,
    Manual,
}

#[derive(Clone, Debug)]
pub enum JobAction {
    Review,
    Start(JobPermission),
    Poll,
    Stop,
    Active,
}

pub type JobExecutorFn = Arc<
    dyn Fn(JobAction, Value) -> futures::future::BoxFuture<'static, Result<String, String>>
        + Send
        + Sync,
>;

pub(super) async fn confirm_job_target(
    jobs: &JobExecutorFn,
    args: &Value,
    tx: &async_channel::Sender<AiStreamChunk>,
) -> Result<JobPermission, String> {
    let review = jobs(JobAction::Review, args.clone()).await?;
    let target: Value = serde_json::from_str(&review).map_err(|_| "Terminal target unavailable.")?;
    if target["granted"] == true {
        return Ok(JobPermission::Rule);
    }
    let label = target["target"].as_str().ok_or("Terminal target unavailable.")?;
    let (respond, response) = async_channel::bounded(1);
    let mut arguments = args.clone();
    arguments["target"] = json!(label);
    tx.send(AiStreamChunk::ToolApprovalRequired {
        tool_call_id: uuid::Uuid::new_v4().to_string(),
        tool_name: "netcatty/jobStart".into(),
        arguments_json: arguments.to_string(),
        respond,
    }).await.map_err(|_| "Turn stopped.")?;
    if response.recv().await.unwrap_or(false) {
        Ok(JobPermission::Manual)
    } else {
        Err(json!({"ok":false,"error":"Operation denied by user."}).to_string())
    }
}

pub(super) fn poll_fingerprint(output: &str) -> Option<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let poll: Value = serde_json::from_str(output).ok()?;
    let mut hash = DefaultHasher::new();
    poll["jobId"].as_str()?.hash(&mut hash);
    poll["status"].as_str()?.hash(&mut hash);
    poll["outputBaseOffset"].as_u64()?.hash(&mut hash);
    poll["nextOffset"].as_u64()?.hash(&mut hash);
    poll["output"].as_str()?.hash(&mut hash);
    poll["error"].as_str().hash(&mut hash);
    Some(hash.finish())
}

