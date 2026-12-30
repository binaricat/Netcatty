//! Host-owned selected context authority for `context.selected-read`.
//!
//! Mirrors Electron `selectedContextAuthority.cjs` & `aiContextService.cjs`:
//! - Issues opaque UUID handles for up to 5 distinct selected host scopes
//!   (`workspace`, `tab`, `session`, `host`, `note`).
//! - Enforces TTL (300s), caps (8/runtime, 128 total), 16 KiB text limit, and PEM private-key guard.
//! - Re-validates handle + version + liveness before and after user review.

use parking_lot::Mutex;
use serde_json::{Value as Json, json};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_SCOPES: usize = 5;
pub const HANDLES_TOTAL: usize = 128;
pub const HANDLES_PER_RUNTIME: usize = 8;
pub const CONTENT_BYTES: usize = 16_384;
pub const TTL_MS: u64 = 300_000;
pub const TITLE_MAX_CHARS: usize = 160;
pub const VERSION_MAX_CHARS: usize = 128;

const ALLOWED_SCOPES: &[&str] = &["workspace", "tab", "session", "host", "note"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedContextCandidate {
    pub key: String,
    pub scope: String,
    pub title: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedContextSummary {
    pub handle: String,
    pub scope: String,
    pub title: String,
    pub version: String,
    pub expires_at: u64,
}

impl SelectedContextSummary {
    pub fn to_json(&self) -> Json {
        json!({
            "handle": self.handle,
            "scope": self.scope,
            "title": self.title,
            "version": self.version,
            "expiresAt": self.expires_at,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedSelectedContext {
    pub key: String,
    pub summary: SelectedContextSummary,
}

struct Entry {
    handle: String,
    plugin_id: String,
    plugin_version: String,
    runtime_id: u64,
    key: String,
    scope: String,
    title: String,
    content_version: String,
    expires_at: u64,
}

impl Entry {
    fn summary(&self) -> SelectedContextSummary {
        SelectedContextSummary {
            handle: self.handle.clone(),
            scope: self.scope.clone(),
            title: self.title.clone(),
            version: self.content_version.clone(),
            expires_at: self.expires_at,
        }
    }
}

struct State {
    handles: HashMap<String, Entry>,
    runtime_keys: HashMap<u64, (String, String, Vec<(String, String)>)>,
    now_override: Option<u64>,
}

pub struct SelectedContextAuthority {
    state: Mutex<State>,
}

impl Default for SelectedContextAuthority {
    fn default() -> Self {
        Self::new()
    }
}

fn system_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn handles(method: &str) -> bool {
    matches!(
        method,
        "selectedContext.list"
            | "selectedContext.read"
            | "context.selected.list"
            | "context.selected.read"
    )
}

pub fn validate_params(method: &str, args: &mut Json) -> bool {
    let Some(values) = args.as_array_mut() else {
        return false;
    };
    values.truncate(1);
    match method {
        "selectedContext.list" | "context.selected.list" => {
            if let Some(first) = values.first() {
                if !first.is_null() && !first.as_object().is_some_and(|o| o.is_empty()) {
                    return false;
                }
            }
            values.clear();
            true
        }
        "selectedContext.read" | "context.selected.read" => {
            let Some(obj) = values.first().and_then(Json::as_object) else {
                return false;
            };
            if obj.len() != 2 {
                return false;
            }
            let Some(handle) = obj.get("handle").and_then(Json::as_str) else {
                return false;
            };
            let Some(version) = obj.get("version").and_then(Json::as_str) else {
                return false;
            };
            uuid::Uuid::parse_str(handle).is_ok()
                && !version.is_empty()
                && version.len() <= VERSION_MAX_CHARS
                && !version.contains('\0')
        }
        _ => false,
    }
}

/// Rejects NUL bytes, > 16 KiB text, and PEM private key blocks (Electron parity).
pub fn validate_content_text(text: &str) -> Result<(), &'static str> {
    if text.contains('\0') || text.len() > CONTENT_BYTES {
        return Err("Selected context exceeds its text limit");
    }
    if contains_private_key_block(text) {
        return Err("Private key material cannot be shared");
    }
    Ok(())
}

fn contains_private_key_block(text: &str) -> bool {
    let mut rest = text;
    while let Some(pos) = rest.find("-----BEGIN ") {
        let after = &rest[pos + "-----BEGIN ".len()..];
        if let Some(end) = after.find("-----") {
            let header = &after[..end];
            if header.ends_with("PRIVATE KEY")
                && header
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' ')
            {
                return true;
            }
        }
        rest = after;
    }
    false
}

impl SelectedContextAuthority {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                handles: HashMap::new(),
                runtime_keys: HashMap::new(),
                now_override: None,
            }),
        }
    }

    #[cfg(test)]
    pub fn set_clock_for_test(&self, now_ms: u64) {
        self.state.lock().now_override = Some(now_ms);
    }

    fn now_ms(state: &State) -> u64 {
        state.now_override.unwrap_or_else(system_now_ms)
    }

    fn prune_locked(state: &mut State) {
        let now = Self::now_ms(state);
        state.handles.retain(|_, entry| entry.expires_at > now);
    }

    /// List and issue (or reuse current valid) opaque handles for up to 5 distinct scopes.
    pub fn list_and_issue(
        &self,
        plugin_id: &str,
        plugin_version: &str,
        runtime_id: u64,
        candidates: Vec<SelectedContextCandidate>,
    ) -> Result<Vec<SelectedContextSummary>, &'static str> {
        if candidates.len() > MAX_SCOPES {
            return Err("Selected scope limit reached");
        }
        let mut seen_scopes = HashSet::new();
        for item in &candidates {
            if !ALLOWED_SCOPES.contains(&item.scope.as_str())
                || !seen_scopes.insert(item.scope.as_str())
            {
                return Err("Selected scope limit reached");
            }
            if item.key.is_empty()
                || item.key.len() > 256
                || item.title.chars().count() > TITLE_MAX_CHARS
                || item.title.contains('\0')
                || item.version.is_empty()
                || item.version.len() > VERSION_MAX_CHARS
                || item.version.contains('\0')
            {
                return Err("Invalid selected context");
            }
        }

        let mut state = self.state.lock();
        Self::prune_locked(&mut state);

        let key_sig: Vec<(String, String)> = candidates
            .iter()
            .map(|c| (c.key.clone(), c.version.clone()))
            .collect();
        if let Some((prev_plugin, prev_ver, prev_keys)) = state.runtime_keys.get(&runtime_id) {
            if prev_plugin == plugin_id && prev_ver == plugin_version && *prev_keys == key_sig {
                let mut existing: Vec<SelectedContextSummary> = state
                    .handles
                    .values()
                    .filter(|e| {
                        e.runtime_id == runtime_id
                            && e.plugin_id == plugin_id
                            && e.plugin_version == plugin_version
                    })
                    .map(Entry::summary)
                    .collect();
                if existing.len() == candidates.len() {
                    existing.sort_by_key(|s| {
                        candidates
                            .iter()
                            .position(|c| c.scope == s.scope && c.version == s.version)
                            .unwrap_or(usize::MAX)
                    });
                    return Ok(existing);
                }
            }
        }

        // Release old handles for this runtime and issue fresh ones.
        state.handles.retain(|_, e| e.runtime_id != runtime_id);
        if state.handles.len() + candidates.len() > HANDLES_TOTAL
            || candidates.len() > HANDLES_PER_RUNTIME
        {
            return Err("Selected context handle limit reached");
        }
        let expires_at = Self::now_ms(&state).saturating_add(TTL_MS);
        let mut out = Vec::with_capacity(candidates.len());
        for item in candidates {
            let handle = uuid::Uuid::new_v4().to_string();
            let entry = Entry {
                handle: handle.clone(),
                plugin_id: plugin_id.to_owned(),
                plugin_version: plugin_version.to_owned(),
                runtime_id,
                key: item.key,
                scope: item.scope,
                title: item.title,
                content_version: item.version,
                expires_at,
            };
            out.push(entry.summary());
            state.handles.insert(handle, entry);
        }
        state
            .runtime_keys
            .insert(runtime_id, (plugin_id.to_owned(), plugin_version.to_owned(), key_sig));
        Ok(out)
    }

    /// Resolve a handle + version for a runtime and verify `is_current(scope, key, version)`.
    pub fn resolve_current(
        &self,
        handle: &str,
        content_version: &str,
        plugin_id: &str,
        plugin_version: &str,
        runtime_id: u64,
        is_current: impl FnOnce(&str, &str, &str) -> bool,
    ) -> Result<ResolvedSelectedContext, &'static str> {
        let (key, scope, summary) = {
            let mut state = self.state.lock();
            Self::prune_locked(&mut state);
            let Some(entry) = state.handles.get(handle) else {
                return Err("Selected context is unavailable");
            };
            if entry.plugin_id != plugin_id
                || entry.plugin_version != plugin_version
                || entry.runtime_id != runtime_id
                || entry.content_version != content_version
            {
                return Err("Selected context is unavailable");
            }
            (entry.key.clone(), entry.scope.clone(), entry.summary())
        };
        if !is_current(&scope, &key, content_version) {
            self.release_handle(handle);
            return Err("Selected context changed");
        }
        // Re-check map after callback (mirrors Electron selectedContextAuthority.cjs:51).
        let state = self.state.lock();
        let still_valid = state.handles.get(handle).is_some_and(|e| {
            e.expires_at > Self::now_ms(&state)
                && e.plugin_id == plugin_id
                && e.plugin_version == plugin_version
                && e.runtime_id == runtime_id
                && e.content_version == content_version
        });
        if !still_valid {
            return Err("Selected context changed");
        }
        Ok(ResolvedSelectedContext { key, summary })
    }

    pub fn describe(&self, handle: &str, content_version: &str, plugin_id: &str, runtime_id: u64) -> Option<SelectedContextSummary> {
        let mut state = self.state.lock();
        Self::prune_locked(&mut state);
        state
            .handles
            .get(handle)
            .filter(|e| {
                e.plugin_id == plugin_id
                    && e.runtime_id == runtime_id
                    && e.content_version == content_version
            })
            .map(Entry::summary)
    }

    pub fn release_handle(&self, handle: &str) {
        self.state.lock().handles.remove(handle);
    }

    pub fn release_runtime(&self, runtime_id: u64) {
        let mut state = self.state.lock();
        state.handles.retain(|_, e| e.runtime_id != runtime_id);
        state.runtime_keys.remove(&runtime_id);
    }

    pub fn release_plugin(&self, plugin_id: &str) {
        let mut state = self.state.lock();
        state.handles.retain(|_, e| e.plugin_id != plugin_id);
        state.runtime_keys.retain(|_, (p, _, _)| p != plugin_id);
    }

    pub fn release_all(&self) {
        let mut state = self.state.lock();
        state.handles.clear();
        state.runtime_keys.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(scope: &str, key: &str, version: &str) -> SelectedContextCandidate {
        SelectedContextCandidate {
            key: key.into(),
            scope: scope.into(),
            title: format!("Title {scope}"),
            version: version.into(),
        }
    }

    #[test]
    fn enforces_max_five_distinct_scopes_version_check_and_private_key_guard() {
        let auth = SelectedContextAuthority::new();
        auth.set_clock_for_test(10_000);

        // Duplicate scopes rejected.
        assert!(auth
            .list_and_issue(
                "p",
                "1.0.0",
                1,
                vec![candidate("tab", "a", "v1"), candidate("tab", "b", "v1")]
            )
            .is_err());

        // 5 distinct scopes succeed.
        let items = auth
            .list_and_issue(
                "p",
                "1.0.0",
                1,
                vec![
                    candidate("workspace", "w1", "v1"),
                    candidate("tab", "t1", "v1"),
                    candidate("session", "s1", "v1"),
                    candidate("host", "h1", "v1"),
                    candidate("note", "n1", "v1"),
                ],
            )
            .unwrap();
        assert_eq!(items.len(), 5);

        // Re-listing unchanged keys reuses handles.
        let reused = auth
            .list_and_issue(
                "p",
                "1.0.0",
                1,
                vec![
                    candidate("workspace", "w1", "v1"),
                    candidate("tab", "t1", "v1"),
                    candidate("session", "s1", "v1"),
                    candidate("host", "h1", "v1"),
                    candidate("note", "n1", "v1"),
                ],
            )
            .unwrap();
        assert_eq!(items[0].handle, reused[0].handle);

        // Wrong version or stale is_current fails and releases handle.
        assert!(auth
            .resolve_current(&items[0].handle, "v2", "p", "1.0.0", 1, |_, _, _| true)
            .is_err());
        assert!(auth
            .resolve_current(&items[0].handle, "v1", "p", "1.0.0", 1, |_, _, _| false)
            .is_err());
        assert!(auth
            .resolve_current(&items[0].handle, "v1", "p", "1.0.0", 1, |_, _, _| true)
            .is_err());

        // PEM private key rejected.
        assert!(validate_content_text("-----BEGIN OPENSSH PRIVATE KEY-----\nabc").is_err());
        assert!(validate_content_text("-----BEGIN PRIVATE KEY-----\nabc").is_err());
        assert!(validate_content_text("safe text").is_ok());
    }
}
