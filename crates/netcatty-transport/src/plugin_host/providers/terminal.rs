//! 9 browser-allowed Terminal Providers matching Electron `terminalProviderService.cjs`:
//! - `terminal.completion` (`provideCompletions`)
//! - `terminal.decoration` (`provideDecorations`)
//! - `terminal.link` (`provideLinks`)
//! - `terminal.hover` (`provideHovers`)
//! - `terminal.matcher` (`provideMatches`)
//! - `terminal.semantic` (`provideSemantics`)
//! - `terminal.prompt` (`provideAnnotations`)
//! - `terminal.background` (`provideBackgrounds`)
//! - `terminal.theme` (`provideTheme`)
//!
//! Explicitly keeps `terminal.interceptor.input` and `terminal.interceptor.output`
//! rejected as `TransportError::Unsupported` for ordinary browser plugins.

#[cfg(test)]
mod validation;

#[cfg(test)]
pub use validation::{
    assert_bounded_json, normalize_deadline_ms,
    normalize_terminal_session_event, normalize_terminal_session_snapshot,
    validate_provider_ok_result, validate_provider_payload,
};

use std::collections::HashMap;
#[cfg(test)]
use std::collections::{HashSet};
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
use async_trait::async_trait;
#[cfg(test)]
use parking_lot::Mutex;
#[cfg(test)]
use serde_json::{json, Value};
#[cfg(test)]
use tokio_util::sync::CancellationToken;

use super::HostProvider;
use crate::plugin_host::package::invalid;
use crate::types::TransportError;

#[cfg(test)]
pub const MAX_PROVIDER_JSON_BYTES: usize = 128 * 1024;
pub const MAX_TERMINAL_PROVIDERS_PER_REQUEST: usize = 32;
#[cfg(test)]
pub const DEFAULT_PROVIDER_DEADLINE_MS: u64 = 1_500;
#[cfg(test)]
pub const MAX_PROVIDER_DEADLINE_MS: u64 = 300_000;
const MAX_PREFERRED_PROVIDER_IDS: usize = 256;

#[cfg(test)]
pub const TERMINAL_PROVIDER_KINDS: [&str; 9] = [
    "terminal.completion",
    "terminal.decoration",
    "terminal.link",
    "terminal.hover",
    "terminal.matcher",
    "terminal.semantic",
    "terminal.prompt",
    "terminal.background",
    "terminal.theme",
];

#[cfg(test)]
pub const TERMINAL_THEME_COLOR_KEYS: [&str; 20] = [
    "background",
    "foreground",
    "cursor",
    "selection",
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "brightBlack",
    "brightRed",
    "brightGreen",
    "brightYellow",
    "brightBlue",
    "brightMagenta",
    "brightCyan",
    "brightWhite",
];

pub fn is_interceptor_kind(kind: &str) -> bool {
    matches!(
        kind,
        "terminal.interceptor.input" | "terminal.interceptor.output"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerminalProviderKind {
    Completion,
    Decoration,
    Link,
    Hover,
    Matcher,
    Semantic,
    Prompt,
    Background,
    Theme,
}

impl TerminalProviderKind {
    pub fn from_browser_kind(kind: &str) -> Option<Self> {
        match kind {
            "terminal.completion" => Some(Self::Completion),
            "terminal.decoration" => Some(Self::Decoration),
            "terminal.link" => Some(Self::Link),
            "terminal.hover" => Some(Self::Hover),
            "terminal.matcher" => Some(Self::Matcher),
            "terminal.semantic" => Some(Self::Semantic),
            "terminal.prompt" => Some(Self::Prompt),
            "terminal.background" => Some(Self::Background),
            "terminal.theme" => Some(Self::Theme),
            _ => None,
        }
    }

    pub fn parse(kind: &str) -> Result<Self, TransportError> {
        if is_interceptor_kind(kind) {
            return Err(TransportError::Unsupported(
                "Raw terminal interceptor providers are unsupported for browser plugins".into(),
            ));
        }
        Self::from_browser_kind(kind).ok_or_else(|| invalid("Terminal Provider kind is invalid"))
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completion => "terminal.completion",
            Self::Decoration => "terminal.decoration",
            Self::Link => "terminal.link",
            Self::Hover => "terminal.hover",
            Self::Matcher => "terminal.matcher",
            Self::Semantic => "terminal.semantic",
            Self::Prompt => "terminal.prompt",
            Self::Background => "terminal.background",
            Self::Theme => "terminal.theme",
        }
    }

    #[cfg(test)]
    pub const fn operation(self) -> &'static str {
        match self {
            Self::Completion => "provideCompletions",
            Self::Decoration => "provideDecorations",
            Self::Link => "provideLinks",
            Self::Hover => "provideHovers",
            Self::Matcher => "provideMatches",
            Self::Semantic => "provideSemantics",
            Self::Prompt => "provideAnnotations",
            Self::Background => "provideBackgrounds",
            Self::Theme => "provideTheme",
        }
    }

    pub const fn required_permissions(self) -> &'static [&'static str] {
        match self {
            Self::Completion => &["provider.terminal", "terminal.complete"],
            Self::Decoration
            | Self::Link
            | Self::Hover
            | Self::Matcher
            | Self::Prompt => &["provider.terminal", "terminal.output", "terminal.decorate"],
            Self::Semantic => &["provider.terminal", "terminal.input", "terminal.decorate"],
            Self::Background | Self::Theme => &["provider.terminal", "terminal.decorate"],
        }
    }
}

/// Sort providers by `preferred_provider_ids` rank first, then `(plugin_id, provider_id)`.
pub fn sort_providers_by_priority(
    providers: &mut [HostProvider],
    preferred_provider_ids: &[String],
) -> Result<(), TransportError> {
    if preferred_provider_ids.len() > MAX_PREFERRED_PROVIDER_IDS {
        return Err(invalid("Preferred Terminal Provider IDs are invalid"));
    }
    let mut rank: HashMap<&str, usize> = HashMap::with_capacity(preferred_provider_ids.len());
    for (idx, id) in preferred_provider_ids.iter().enumerate() {
        if id.is_empty() || id.len() > 256 || rank.insert(id.as_str(), idx).is_some() {
            return Err(invalid("Preferred Terminal Provider IDs are invalid"));
        }
    }
    providers.sort_by(|left, right| {
        let lr = rank
            .get(left.provider_id.as_str())
            .copied()
            .unwrap_or(usize::MAX);
        let rr = rank
            .get(right.provider_id.as_str())
            .copied()
            .unwrap_or(usize::MAX);
        lr.cmp(&rr)
            .then_with(|| left.plugin_id.cmp(&right.plugin_id))
            .then_with(|| left.provider_id.cmp(&right.provider_id))
    });
    Ok(())
}

#[cfg(test)]
/// Runtime activation identity pinned across snapshot notification and `provider.invoke`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeIdentity {
    pub plugin_id: String,
    pub plugin_version: String,
    pub runtime_id: String,
    pub runtime_kind: String,
    pub security_principal: String,
}

#[cfg(test)]
impl RuntimeIdentity {
    pub fn validate(&self) -> Result<(), TransportError> {
        if self.plugin_id.is_empty()
            || self.plugin_version.is_empty()
            || self.runtime_id.is_empty()
            || self.runtime_kind.is_empty()
            || self.security_principal.is_empty()
        {
            return Err(invalid(
                "Plugin Provider activation identity is unavailable or stale",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
/// Provider invocation response status matching Electron `ProviderResult`.
#[derive(Clone, Debug, PartialEq)]
pub enum TerminalProviderOutcome {
    Ok {
        plugin_id: String,
        provider_id: String,
        request_id: String,
        kind: TerminalProviderKind,
        result: Value,
    },
    Cancelled {
        plugin_id: String,
        provider_id: String,
        request_id: String,
        kind: TerminalProviderKind,
    },
    Failed {
        plugin_id: String,
        provider_id: String,
        request_id: String,
        kind: TerminalProviderKind,
        message: String,
    },
}

#[cfg(test)]
/// Abstract runtime bridge so `TerminalProviderDispatcher` stays testable without QJS
/// and plugs cleanly into QJS `provider.invoke` + `plugin.terminal.event`.
#[async_trait]
pub trait TerminalProviderRuntimeAdapter: Send + Sync {
    async fn current_identity(&self, plugin_id: &str) -> Option<RuntimeIdentity>;
    async fn authorize_permissions(
        &self,
        identity: &RuntimeIdentity,
        permissions: &[&'static str],
        session_id: Option<&str>,
    ) -> Result<String, TransportError>;
    async fn notify_terminal_event(
        &self,
        plugin_id: &str,
        expected_identity: &RuntimeIdentity,
        event: Value,
    ) -> Result<(), TransportError>;
    async fn invoke_provider(
        &self,
        plugin_id: &str,
        expected_identity: &RuntimeIdentity,
        request: Value,
        stop: CancellationToken,
    ) -> Result<Value, TransportError>;
}

#[cfg(test)]
/// Coordinates terminal provider dispatch, deadline enforcement, `snapshot` pre-delivery,
/// `requestId` / `RuntimeIdentity` verification, and lifecycle authorization pruning.
pub struct TerminalProviderDispatcher {
    adapter: Arc<dyn TerminalProviderRuntimeAdapter>,
    lifecycle_auths: Mutex<HashMap<(String, String), RuntimeIdentity>>,
}

#[cfg(test)]
impl TerminalProviderDispatcher {
    pub fn new(adapter: Arc<dyn TerminalProviderRuntimeAdapter>) -> Self {
        Self {
            adapter,
            lifecycle_auths: Mutex::new(HashMap::new()),
        }
    }

    /// Drop lifecycle authorizations for any plugin no longer active (on disable/unload/upgrade).
    pub fn on_plugins_changed(&self, active_plugin_ids: &HashSet<String>) {
        self.lifecycle_auths
            .lock()
            .retain(|(plugin_id, _), _| active_plugin_ids.contains(plugin_id));
    }

    pub fn has_lifecycle_authorization(&self, plugin_id: &str, session_id: &str) -> bool {
        self.lifecycle_auths
            .lock()
            .contains_key(&(plugin_id.to_owned(), session_id.to_owned()))
    }

    pub async fn invoke_one(
        &self,
        provider: &HostProvider,
        kind: TerminalProviderKind,
        operation: &str,
        payload: Value,
        deadline_ms: Option<u64>,
        stop: CancellationToken,
    ) -> TerminalProviderOutcome {
        let request_id = format!("provider-{}", uuid::Uuid::new_v4());
        let outcome = self
            .invoke_one_inner(
                provider,
                kind,
                operation,
                &request_id,
                payload,
                deadline_ms,
                stop.clone(),
            )
            .await;
        match outcome {
            Ok(result) => TerminalProviderOutcome::Ok {
                plugin_id: provider.plugin_id.clone(),
                provider_id: provider.provider_id.clone(),
                request_id,
                kind,
                result,
            },
            Err(TransportError::Cancelled) => TerminalProviderOutcome::Cancelled {
                plugin_id: provider.plugin_id.clone(),
                provider_id: provider.provider_id.clone(),
                request_id,
                kind,
            },
            Err(_) if stop.is_cancelled() => TerminalProviderOutcome::Cancelled {
                plugin_id: provider.plugin_id.clone(),
                provider_id: provider.provider_id.clone(),
                request_id,
                kind,
            },
            Err(err) => TerminalProviderOutcome::Failed {
                plugin_id: provider.plugin_id.clone(),
                provider_id: provider.provider_id.clone(),
                request_id,
                kind,
                message: err.to_string().chars().take(2_048).collect(),
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn invoke_one_inner(
        &self,
        provider: &HostProvider,
        kind: TerminalProviderKind,
        operation: &str,
        request_id: &str,
        payload: Value,
        deadline_ms: Option<u64>,
        stop: CancellationToken,
    ) -> Result<Value, TransportError> {
        if stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if provider.kind != kind.as_str() {
            return Err(invalid("Plugin Provider kind changed during activation"));
        }
        let deadline_ms = normalize_deadline_ms(deadline_ms)?;
        validate_provider_payload(kind, operation, &payload)?;

        let session_snapshot = match payload.get("session").filter(|v| !v.is_null()) {
            Some(s) => Some(normalize_terminal_session_snapshot(s)?),
            None => None,
        };
        let session_id = session_snapshot
            .as_ref()
            .and_then(|s| s.get("sessionId").and_then(Value::as_str))
            .map(ToOwned::to_owned);

        let identity = self
            .adapter
            .current_identity(&provider.plugin_id)
            .await
            .ok_or_else(|| {
                invalid("Plugin Provider activation identity is unavailable or stale")
            })?;
        identity.validate()?;
        if identity.plugin_id != provider.plugin_id {
            return Err(invalid(
                "Plugin Provider activation identity is unavailable or stale",
            ));
        }

        let grant_scope = self
            .adapter
            .authorize_permissions(
                &identity,
                kind.required_permissions(),
                session_id.as_deref(),
            )
            .await?;

        if stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }

        // Electron parity: send `plugin.terminal.event` `snapshot` before `provider.invoke`.
        if let Some(snapshot) = session_snapshot {
            self.adapter
                .notify_terminal_event(
                    &provider.plugin_id,
                    &identity,
                    json!({
                        "type": "snapshot",
                        "session": snapshot,
                    }),
                )
                .await?;
        }

        let request = json!({
            "providerId": provider.provider_id,
            "kind": kind.as_str(),
            "operation": operation,
            "requestId": request_id,
            "payload": payload,
            "deadlineMs": deadline_ms,
        });
        assert_bounded_json(&request, "Provider request")?;

        let call_cancel = stop.child_token();
        let raw_result = tokio::select! {
            biased;
            _ = stop.cancelled() => {
                call_cancel.cancel();
                return Err(TransportError::Cancelled);
            }
            timed = tokio::time::timeout(
                Duration::from_millis(deadline_ms),
                self.adapter.invoke_provider(&provider.plugin_id, &identity, request, call_cancel.clone()),
            ) => {
                match timed {
                    Ok(res) => res?,
                    Err(_) => {
                        call_cancel.cancel();
                        return Err(TransportError::Timeout("Terminal Provider timed out".into()));
                    }
                }
            }
        };

        // Re-verify runtime identity did not rotate while the call was in flight.
        if self.adapter.current_identity(&provider.plugin_id).await.as_ref() != Some(&identity) {
            return Err(invalid("Plugin Provider runtime identity became stale"));
        }

        assert_bounded_json(&raw_result, "Provider result")?;
        let reply_id = raw_result
            .get("requestId")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Plugin Provider returned a mismatched request ID"))?;
        if reply_id != request_id {
            return Err(invalid("Plugin Provider returned a mismatched request ID"));
        }
        match raw_result.get("status").and_then(Value::as_str) {
            Some("ok") => {
                let result_val = raw_result
                    .get("result")
                    .ok_or_else(|| invalid("Plugin Provider returned an invalid result"))?;
                validate_provider_ok_result(kind, result_val, &payload)?;
                if let Some(sid) = session_id {
                    if grant_scope != "once" {
                        self.lifecycle_auths
                            .lock()
                            .insert((provider.plugin_id.clone(), sid), identity);
                    }
                }
                Ok(result_val.clone())
            }
            Some("cancelled") => Err(TransportError::Cancelled),
            Some("failed") => {
                let msg = raw_result
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Plugin Provider failed");
                Err(invalid(msg))
            }
            _ => Err(invalid("Plugin Provider returned an invalid status")),
        }
    }

    /// Dispatch a terminal provider request across up to 32 prioritized providers concurrently,
    /// preserving priority order in the returned outcomes.
    #[allow(clippy::too_many_arguments)]
    pub async fn provide(
        &self,
        mut providers: Vec<HostProvider>,
        kind: TerminalProviderKind,
        operation: &str,
        session: &Value,
        payload_fields: Option<&Value>,
        preferred_provider_ids: &[String],
        deadline_ms: Option<u64>,
        stop: CancellationToken,
    ) -> Result<Vec<TerminalProviderOutcome>, TransportError> {
        let normalized_session = normalize_terminal_session_snapshot(session)?;
        let mut combined = match payload_fields {
            Some(Value::Object(map)) => map.clone(),
            Some(other) => {
                let mut m = serde_json::Map::new();
                m.insert("value".into(), other.clone());
                m
            }
            None => serde_json::Map::new(),
        };
        combined.insert("session".into(), normalized_session);
        let payload = Value::Object(combined);
        validate_provider_payload(kind, operation, &payload)?;
        let deadline_ms = normalize_deadline_ms(deadline_ms)?;
        sort_providers_by_priority(&mut providers, preferred_provider_ids)?;
        providers.truncate(MAX_TERMINAL_PROVIDERS_PER_REQUEST);

        let futures = providers.iter().map(|provider| {
            self.invoke_one(
                provider,
                kind,
                operation,
                payload.clone(),
                Some(deadline_ms),
                stop.clone(),
            )
        });
        Ok(futures::future::join_all(futures).await)
    }

    /// Deliver a bounded lifecycle event to plugins with active lifecycle authorization for that session.
    pub async fn publish_session_event(
        &self,
        event: &Value,
        active_plugin_ids: &HashSet<String>,
    ) -> Result<Vec<(String, bool)>, TransportError> {
        let normalized = normalize_terminal_session_event(event)?;
        let session_id = normalized["session"]["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let is_disposed = normalized["type"] == "disposed";
        self.on_plugins_changed(active_plugin_ids);

        let mut sorted_plugins: Vec<String> = active_plugin_ids.iter().cloned().collect();
        sorted_plugins.sort();
        let mut deliveries = Vec::with_capacity(sorted_plugins.len());
        for plugin_id in sorted_plugins {
            let key = (plugin_id.clone(), session_id.clone());
            let expected = self.lifecycle_auths.lock().get(&key).cloned();
            let Some(expected_identity) = expected else {
                deliveries.push((plugin_id, false));
                continue;
            };
            let current = self.adapter.current_identity(&plugin_id).await;
            if current.as_ref() != Some(&expected_identity) {
                self.lifecycle_auths.lock().remove(&key);
                deliveries.push((plugin_id, false));
                continue;
            }
            let delivered = self
                .adapter
                .notify_terminal_event(&plugin_id, &expected_identity, normalized.clone())
                .await
                .is_ok();
            if !delivered || is_disposed {
                self.lifecycle_auths.lock().remove(&key);
            }
            deliveries.push((plugin_id, delivered));
        }
        if is_disposed {
            self.lifecycle_auths
                .lock()
                .retain(|(_, sid), _| sid != &session_id);
        }
        Ok(deliveries)
    }
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
