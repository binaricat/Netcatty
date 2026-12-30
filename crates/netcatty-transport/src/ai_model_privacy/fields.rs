use super::*;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenAiChatAssistantFields {
    pub reasoning_content: Option<String>,
}

pub const PRIVACY_ERROR: &str =
    "AI privacy protection is unavailable. No unprotected request was sent.";
pub const BINARY_ERROR: &str =
    "AI privacy protection cannot inspect this attachment. Use a text attachment instead.";
pub const SIGNED_REASONING_ERROR: &str = "AI privacy protection cannot safely rewrite signed reasoning from an earlier conversation. Start a new chat.";
pub const TOKEN_PREFIX: &str = "[NC_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrivacyOperation {
    Redact,
    Restore,
    RestoreStrict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyStatus {
    pub ok: bool,
    pub enabled: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrivacyTransformResult {
    pub ok: bool,
    pub value: Option<Value>,
    pub error: Option<String>,
}

#[async_trait]
pub trait ModelPrivacyBridge: Send + Sync {
    async fn status(&self) -> Result<PrivacyStatus, String>;
    async fn transform(
        &self,
        chat_session_id: &str,
        operation: PrivacyOperation,
        value: Value,
    ) -> Result<PrivacyTransformResult, String>;
}

/// Native in-process reversible privacy bridge that maintains per-chat token
/// maps (`[NC_SECRET_1]`, `[NC_IP_1]`, etc.), enforces policy pinning, and
/// rejects unknown tokens on `RestoreStrict`.
pub struct InMemoryModelPrivacyBridge {
    pub(super) enabled: Mutex<bool>,
    pub(super) pinned_enabled: Mutex<HashMap<String, bool>>,
    pub(super) retired: Mutex<std::collections::HashSet<String>>,
    pub(super) forward_maps: Mutex<HashMap<String, HashMap<String, String>>>,
    pub(super) reverse_maps: Mutex<HashMap<String, HashMap<String, String>>>,
    pub(super) counters: Mutex<HashMap<String, usize>>,
    pub(super) patterns: Mutex<Vec<Regex>>,
}

impl InMemoryModelPrivacyBridge {
    pub fn new(enabled: bool, patterns: Vec<Regex>) -> Self {
        Self {
            enabled: Mutex::new(enabled),
            pinned_enabled: Mutex::new(HashMap::new()),
            retired: Mutex::new(std::collections::HashSet::new()),
            forward_maps: Mutex::new(HashMap::new()),
            reverse_maps: Mutex::new(HashMap::new()),
            counters: Mutex::new(HashMap::new()),
            patterns: Mutex::new(patterns),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        *self.enabled.lock() = enabled;
    }

    pub fn retire_session(&self, chat_session_id: &str) {
        self.retired.lock().insert(chat_session_id.to_string());
        self.pinned_enabled.lock().remove(chat_session_id);
        self.forward_maps.lock().remove(chat_session_id);
        self.reverse_maps.lock().remove(chat_session_id);
        self.counters.lock().remove(chat_session_id);
    }

    pub(super) fn redact_string(&self, chat_session_id: &str, input: &str) -> String {
        let patterns = self.patterns.lock().clone();
        let mut forward = self.forward_maps.lock();
        let mut reverse = self.reverse_maps.lock();
        let mut counters = self.counters.lock();
        let fwd = forward.entry(chat_session_id.to_string()).or_default();
        let rev = reverse.entry(chat_session_id.to_string()).or_default();
        let counter = counters.entry(chat_session_id.to_string()).or_insert(0);

        let mut current = input.to_string();
        for pat in &patterns {
            let mut next = String::with_capacity(current.len());
            let mut last = 0usize;
            for m in pat.find_iter(&current) {
                next.push_str(&current[last..m.start()]);
                let matched = m.as_str();
                let token = if let Some(existing) = fwd.get(matched) {
                    existing.clone()
                } else {
                    *counter += 1;
                    let tok = format!("[NC_REDACTED_{}]", *counter);
                    fwd.insert(matched.to_string(), tok.clone());
                    rev.insert(tok.clone(), matched.to_string());
                    tok
                };
                next.push_str(&token);
                last = m.end();
            }
            next.push_str(&current[last..]);
            current = next;
        }
        // Also replace any already-discovered secrets appearing verbatim
        if !fwd.is_empty() {
            let mut pairs: Vec<(String, String)> =
                fwd.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
            for (secret, tok) in pairs {
                if !secret.is_empty() && current.contains(&secret) {
                    current = current.replace(&secret, &tok);
                }
            }
        }
        current
    }

    pub(super) fn redact_value(&self, chat_session_id: &str, val: Value) -> Value {
        match val {
            Value::String(s) => Value::String(self.redact_string(chat_session_id, &s)),
            Value::Array(arr) => Value::Array(
                arr.into_iter()
                    .map(|v| self.redact_value(chat_session_id, v))
                    .collect(),
            ),
            Value::Object(map) => {
                let mut out = Map::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k, self.redact_value(chat_session_id, v));
                }
                Value::Object(out)
            }
            other => other,
        }
    }

    pub(super) fn restore_string(
        &self,
        chat_session_id: &str,
        input: &str,
        strict: bool,
    ) -> Result<String, String> {
        let rev_map = self.reverse_maps.lock();
        let rev = rev_map.get(chat_session_id);
        let mut out = String::with_capacity(input.len());
        let mut cursor = 0usize;
        while let Some(rel) = input[cursor..].find(TOKEN_PREFIX) {
            let start = cursor + rel;
            out.push_str(&input[cursor..start]);
            if let Some(end_rel) = input[start..].find(']') {
                let token = &input[start..start + end_rel + 1];
                if let Some(original) = rev.and_then(|m| m.get(token)) {
                    out.push_str(original);
                } else if strict {
                    return Err(format!("Unknown privacy token {token}"));
                } else {
                    out.push_str(token);
                }
                cursor = start + end_rel + 1;
            } else {
                out.push_str(&input[start..]);
                cursor = input.len();
                break;
            }
        }
        out.push_str(&input[cursor..]);
        Ok(out)
    }

    pub(super) fn restore_value(
        &self,
        chat_session_id: &str,
        val: Value,
        strict: bool,
    ) -> Result<Value, String> {
        match val {
            Value::String(s) => Ok(Value::String(self.restore_string(
                chat_session_id,
                &s,
                strict,
            )?)),
            Value::Array(arr) => {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    out.push(self.restore_value(chat_session_id, item, strict)?);
                }
                Ok(Value::Array(out))
            }
            Value::Object(map) => {
                let mut out = Map::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k, self.restore_value(chat_session_id, v, strict)?);
                }
                Ok(Value::Object(out))
            }
            other => Ok(other),
        }
    }
}

#[async_trait]
impl ModelPrivacyBridge for InMemoryModelPrivacyBridge {
    async fn status(&self) -> Result<PrivacyStatus, String> {
        Ok(PrivacyStatus {
            ok: true,
            enabled: *self.enabled.lock(),
            error: None,
        })
    }

    async fn transform(
        &self,
        chat_session_id: &str,
        operation: PrivacyOperation,
        value: Value,
    ) -> Result<PrivacyTransformResult, String> {
        if self.retired.lock().contains(chat_session_id) {
            return Ok(PrivacyTransformResult {
                ok: false,
                value: None,
                error: Some("session retired".into()),
            });
        }
        let current_enabled = *self.enabled.lock();
        match operation {
            PrivacyOperation::Redact => {
                let mut pinned = self.pinned_enabled.lock();
                if let Some(&was) = pinned.get(chat_session_id) {
                    if was != current_enabled {
                        return Ok(PrivacyTransformResult {
                            ok: false,
                            value: None,
                            error: Some("policy changed mid-session".into()),
                        });
                    }
                } else {
                    pinned.insert(chat_session_id.to_string(), current_enabled);
                }
                drop(pinned);
                let out = if current_enabled {
                    self.redact_value(chat_session_id, value)
                } else {
                    value
                };
                Ok(PrivacyTransformResult {
                    ok: true,
                    value: Some(out),
                    error: None,
                })
            }
            PrivacyOperation::Restore | PrivacyOperation::RestoreStrict => {
                let pinned = self.pinned_enabled.lock();
                let Some(&was) = pinned.get(chat_session_id) else {
                    return Ok(PrivacyTransformResult {
                        ok: false,
                        value: None,
                        error: Some("session not pinned".into()),
                    });
                };
                if was != current_enabled {
                    return Ok(PrivacyTransformResult {
                        ok: false,
                        value: None,
                        error: Some("policy changed mid-session".into()),
                    });
                }
                drop(pinned);
                if !current_enabled {
                    return Ok(PrivacyTransformResult {
                        ok: true,
                        value: Some(value),
                        error: None,
                    });
                }
                let strict = operation == PrivacyOperation::RestoreStrict;
                match self.restore_value(chat_session_id, value, strict) {
                    Ok(v) => Ok(PrivacyTransformResult {
                        ok: true,
                        value: Some(v),
                        error: None,
                    }),
                    Err(e) => Ok(PrivacyTransformResult {
                        ok: false,
                        value: None,
                        error: Some(e),
                    }),
                }
            }
        }
    }
}

pub(super) struct PolicyBridgeState {
    pub(super) policy: Option<(
        netcatty_domain::ai_privacy::AiPrivacyConfig,
        netcatty_domain::ai_privacy::AiPrivacyRules,
    )>,
    pub(super) invalid_policy: bool,
    pub(super) pinned_enabled: HashMap<String, bool>,
    pub(super) retired: std::collections::HashSet<String>,
    pub(super) forward_maps: HashMap<String, HashMap<String, String>>,
    pub(super) reverse_maps: HashMap<String, HashMap<String, String>>,
    pub(super) counters: HashMap<String, usize>,
}

impl Default for PolicyBridgeState {
    fn default() -> Self {
        Self {
            policy: None,
            invalid_policy: false,
            pinned_enabled: HashMap::new(),
            retired: std::collections::HashSet::new(),
            forward_maps: HashMap::new(),
            reverse_maps: HashMap::new(),
            counters: HashMap::new(),
        }
    }
}

/// Production reversible model-privacy bridge driven by [`netcatty_domain::ai_privacy::AiPrivacyConfig`].
///
/// Maintains per-chat `[NC_IP_n]` / `[NC_TERM_n]` alias maps, fails closed on
/// invalid policies or mid-turn policy changes, and enforces `RestoreStrict` on
/// tool call arguments (`AI-01`).
pub struct PolicyModelPrivacyBridge {
    pub(super) state: Mutex<PolicyBridgeState>,
}

// The matcher is immutable. Only the per-session alias maps are policy state.
static IPV4_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
    Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").expect("valid ipv4 regex")
});

impl Default for PolicyModelPrivacyBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicyModelPrivacyBridge {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(PolicyBridgeState::default()),
        }
    }

    pub fn set_policy(
        &self,
        config: Option<netcatty_domain::ai_privacy::AiPrivacyConfig>,
    ) -> Result<(), String> {
        let mut st = self.state.lock();
        if !st.invalid_policy && st.policy.as_ref().map(|(c, _)| c) == config.as_ref() {
            return Ok(());
        }
        // Retire all previously pinned sessions so in-flight turns/approvals fail closed.
        let active_ids: Vec<String> = st.pinned_enabled.keys().cloned().collect();
        for id in active_ids {
            st.retired.insert(id);
        }
        st.pinned_enabled.clear();
        st.forward_maps.clear();
        st.reverse_maps.clear();
        st.counters.clear();
        match config {
            None => {
                st.policy = None;
                st.invalid_policy = false;
                Ok(())
            }
            Some(cfg) => match cfg.compile() {
                Ok(rules) => {
                    st.policy = Some((cfg, rules));
                    st.invalid_policy = false;
                    Ok(())
                }
                Err(err) => {
                    st.policy = None;
                    st.invalid_policy = true;
                    Err(err.to_string())
                }
            },
        }
    }

    pub fn mark_invalid(&self) {
        let mut st = self.state.lock();
        let active_ids: Vec<String> = st.pinned_enabled.keys().cloned().collect();
        for id in active_ids {
            st.retired.insert(id);
        }
        st.pinned_enabled.clear();
        st.forward_maps.clear();
        st.reverse_maps.clear();
        st.counters.clear();
        st.policy = None;
        st.invalid_policy = true;
    }

    pub fn retire_session(&self, chat_session_id: &str) {
        let mut st = self.state.lock();
        st.retired.insert(chat_session_id.to_string());
        st.pinned_enabled.remove(chat_session_id);
        st.forward_maps.remove(chat_session_id);
        st.reverse_maps.remove(chat_session_id);
        st.counters.remove(chat_session_id);
    }

    pub(super) fn redact_string_locked(
        st: &mut PolicyBridgeState,
        chat_session_id: &str,
        input: &str,
        extra: Option<&Regex>,
    ) -> String {
        let Some((cfg, rules)) = st.policy.as_ref() else {
            return input.to_string();
        };
        if !cfg.enabled {
            return input.to_string();
        }
        use crate::external_mcp_loopback::privacy::{ADDRESS, parse_address};
        // Match against original bytes. A later expression must never rewrite
        // the digits inside a token or expose part of an overlapping match.
        let mut spans = Vec::new();
        if input.contains(':') {
            for m in ADDRESS.find_iter(input) {
                if let Some((ip, len)) = parse_address(m.as_str(), &input[m.end()..]) {
                    if ip.is_ipv6() && rules.masks_ip(ip) {
                        spans.push((m.start(), m.start() + len, "IP"));
                    }
                }
            }
        }
        for m in IPV4_RE.find_iter(input) {
            if m.as_str().parse().is_ok_and(|ip| rules.masks_ip(ip)) {
                spans.push((m.start(), m.end(), "IP"));
            }
        }
        for pattern in rules.patterns().iter().chain(extra) {
            for m in pattern.find_iter(input).filter(|m| !m.is_empty()) {
                spans.push((m.start(), m.end(), "TERM"));
            }
        }
        if spans.is_empty() {
            return input.to_owned();
        }
        spans.sort_unstable();
        let mut spans = spans.into_iter().peekable();
        let mut out = String::with_capacity(input.len());
        let mut last = 0;
        while let Some((start, mut end, kind)) = spans.next() {
            while let Some((_, overlap, _)) = spans.next_if(|next| next.0 < end) {
                end = end.max(overlap);
            }
            out.push_str(&input[last..start]);
            out.push_str(&Self::alias_for(
                st,
                chat_session_id,
                kind,
                &input[start..end],
            ));
            last = end;
        }
        out.push_str(&input[last..]);
        out
    }

    pub(super) fn alias_for(
        st: &mut PolicyBridgeState,
        chat_session_id: &str,
        kind: &str,
        original: &str,
    ) -> String {
        if let Some(existing) = st
            .forward_maps
            .get(chat_session_id)
            .and_then(|m| m.get(original))
        {
            return existing.clone();
        }
        let counter = st.counters.entry(chat_session_id.to_string()).or_insert(0);
        *counter += 1;
        let tok = format!("[NC_{kind}_{}]", *counter);
        st.forward_maps
            .entry(chat_session_id.to_string())
            .or_default()
            .insert(original.to_string(), tok.clone());
        st.reverse_maps
            .entry(chat_session_id.to_string())
            .or_default()
            .insert(tok.clone(), original.to_string());
        tok
    }

    pub(super) fn redact_value_locked(
        st: &mut PolicyBridgeState,
        chat_session_id: &str,
        value: Value,
    ) -> Value {
        match value {
            Value::String(s) => Value::String(Self::redact_string_locked(
                st,
                chat_session_id,
                &s,
                None,
            )),
            Value::Array(arr) => Value::Array(
                arr.into_iter()
                    .map(|v| Self::redact_value_locked(st, chat_session_id, v))
                    .collect(),
            ),
            Value::Object(map) => {
                let mut out = Map::new();
                for (k, v) in map {
                    out.insert(
                        k,
                        Self::redact_value_locked(st, chat_session_id, v),
                    );
                }
                Value::Object(out)
            }
            other => other,
        }
    }

    pub(super) fn restore_string_locked(
        st: &PolicyBridgeState,
        chat_session_id: &str,
        input: &str,
        strict: bool,
    ) -> Result<String, String> {
        let mut out = input.to_string();
        if let Some(rev) = st.reverse_maps.get(chat_session_id) {
            for (tok, orig) in rev {
                if out.contains(tok.as_str()) {
                    out = out.replace(tok.as_str(), orig.as_str());
                }
            }
        }
        if strict && out.contains(TOKEN_PREFIX) {
            return Err("Unknown privacy token in strict restore".to_string());
        }
        Ok(out)
    }

    pub(super) fn restore_value_locked(
        st: &PolicyBridgeState,
        chat_session_id: &str,
        value: Value,
        strict: bool,
    ) -> Result<Value, String> {
        match value {
            Value::String(s) => {
                Self::restore_string_locked(st, chat_session_id, &s, strict).map(Value::String)
            }
            Value::Array(arr) => {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    out.push(Self::restore_value_locked(
                        st,
                        chat_session_id,
                        item,
                        strict,
                    )?);
                }
                Ok(Value::Array(out))
            }
            Value::Object(map) => {
                let mut out = Map::new();
                for (k, v) in map {
                    out.insert(
                        k,
                        Self::restore_value_locked(st, chat_session_id, v, strict)?,
                    );
                }
                Ok(Value::Object(out))
            }
            other => Ok(other),
        }
    }
}

#[async_trait]
impl ModelPrivacyBridge for PolicyModelPrivacyBridge {
    async fn status(&self) -> Result<PrivacyStatus, String> {
        let st = self.state.lock();
        if st.invalid_policy {
            return Ok(PrivacyStatus {
                ok: false,
                enabled: false,
                error: Some(PRIVACY_ERROR.to_string()),
            });
        }
        Ok(PrivacyStatus {
            ok: true,
            enabled: st.policy.as_ref().is_some_and(|(cfg, _)| cfg.enabled),
            error: None,
        })
    }

    async fn transform(
        &self,
        chat_session_id: &str,
        operation: PrivacyOperation,
        value: Value,
    ) -> Result<PrivacyTransformResult, String> {
        let mut st = self.state.lock();
        if st.invalid_policy || st.retired.contains(chat_session_id) {
            return Ok(PrivacyTransformResult {
                ok: false,
                value: None,
                error: Some(PRIVACY_ERROR.to_string()),
            });
        }
        let current_enabled = st.policy.as_ref().is_some_and(|(cfg, _)| cfg.enabled);
        match operation {
            PrivacyOperation::Redact => {
                if let Some(&prev) = st.pinned_enabled.get(chat_session_id) {
                    if prev != current_enabled {
                        return Ok(PrivacyTransformResult {
                            ok: false,
                            value: None,
                            error: Some("Privacy policy changed for active chat".to_string()),
                        });
                    }
                } else {
                    st.pinned_enabled
                        .insert(chat_session_id.to_string(), current_enabled);
                }
                if !current_enabled {
                    return Ok(PrivacyTransformResult {
                        ok: true,
                        value: Some(value),
                        error: None,
                    });
                }
                let redacted =
                    Self::redact_value_locked(&mut st, chat_session_id, value);
                Ok(PrivacyTransformResult {
                    ok: true,
                    value: Some(redacted),
                    error: None,
                })
            }
            PrivacyOperation::Restore | PrivacyOperation::RestoreStrict => {
                let Some(&prev) = st.pinned_enabled.get(chat_session_id) else {
                    return Ok(PrivacyTransformResult {
                        ok: false,
                        value: None,
                        error: Some("Chat session not pinned".to_string()),
                    });
                };
                if prev != current_enabled {
                    return Ok(PrivacyTransformResult {
                        ok: false,
                        value: None,
                        error: Some("Privacy policy changed for active chat".to_string()),
                    });
                }
                if !current_enabled {
                    return Ok(PrivacyTransformResult {
                        ok: true,
                        value: Some(value),
                        error: None,
                    });
                }
                let strict = operation == PrivacyOperation::RestoreStrict;
                match Self::restore_value_locked(&st, chat_session_id, value, strict) {
                    Ok(v) => Ok(PrivacyTransformResult {
                        ok: true,
                        value: Some(v),
                        error: None,
                    }),
                    Err(e) => Ok(PrivacyTransformResult {
                        ok: false,
                        value: None,
                        error: Some(e),
                    }),
                }
            }
        }
    }
}
