//! Host-owned terminal selection sharing & draft handle authority.
//!
//! Mirrors Electron `terminalSelectionAuthority.cjs`:
//! - Tracks the single active main-window terminal target `(window_id, session_id, generation)`.
//! - Issues HMAC-SHA256 signed opaque handles (`nonce.sig`, TTL 120s, caps 4/runtime & 64 total).
//! - Immediately invalidates handles and cancels pending dialogs on tab switch, session close,
//!   reconnect, runtime stop, plugin revoke, or app lock.

use aws_lc_rs::{hmac, rand};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

/// Electron `TerminalSelectionSharingLimits` exact parity.
pub const MAX_SELECTION_TEXT_BYTES: usize = 4096;
pub const HANDLE_TTL_MS: u64 = 120_000;
pub const HANDLES_PER_RUNTIME: usize = 4;
pub const HANDLES_TOTAL: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveTerminalTarget {
    pub window_id: u64,
    pub session_id: String,
    pub generation: u64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedTerminalTarget {
    pub window_id: u64,
    pub session_id: String,
    pub generation: u64,
    pub label: String,
    pub plugin_id: String,
    pub resource: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedSelectionHandle {
    pub handle: String,
    pub expires_at: u64,
}

struct HandleEntry {
    target: CapturedTerminalTarget,
    plugin_version: String,
    runtime_id: u64,
    expires_at: u64,
}

struct State {
    target: Option<ActiveTerminalTarget>,
    handles: HashMap<String, HandleEntry>,
    invalidation: CancellationToken,
    now_override: Option<u64>,
}

pub struct TerminalSelectionAuthority {
    key: hmac::Key,
    state: Mutex<State>,
}

impl Default for TerminalSelectionAuthority {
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

impl TerminalSelectionAuthority {
    pub fn new() -> Self {
        let mut raw = [0u8; 32];
        if rand::fill(&mut raw).is_err() {
            // Fallback entropy from stack address + timestamp if OS CSPRNG fails in exotic env.
            let seed = system_now_ms().to_le_bytes();
            for (i, byte) in raw.iter_mut().enumerate() {
                *byte = seed[i % seed.len()] ^ (i as u8).wrapping_mul(31);
            }
        }
        Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, &raw),
            state: Mutex::new(State {
                target: None,
                handles: HashMap::new(),
                invalidation: CancellationToken::new(),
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

    fn matches_current(target: &CapturedTerminalTarget, current: Option<&ActiveTerminalTarget>) -> bool {
        current.is_some_and(|active| {
            active.window_id == target.window_id
                && active.session_id == target.session_id
                && active.generation == target.generation
        })
    }

    fn prune_locked(state: &mut State) {
        let now = Self::now_ms(state);
        let active = state.target.clone();
        state
            .handles
            .retain(|_, entry| entry.expires_at > now && Self::matches_current(&entry.target, active.as_ref()));
    }

    fn bump_invalidation(state: &mut State) {
        let previous = std::mem::replace(&mut state.invalidation, CancellationToken::new());
        previous.cancel();
    }

    /// Update the active main-window terminal target. Any change immediately invalidates
    /// existing handles and cancels pending terminal selection/draft dialogs.
    pub fn set_target(&self, next: Option<ActiveTerminalTarget>) {
        let mut state = self.state.lock();
        if state.target == next {
            return;
        }
        state.target = next;
        Self::prune_locked(&mut state);
        Self::bump_invalidation(&mut state);
    }

    /// Returns a child token cancelled when the active terminal target changes, is cleared,
    /// or the authority is invalidated (e.g. app lock / tab switch / session close).
    pub fn watch_target(&self) -> CancellationToken {
        self.state.lock().invalidation.child_token()
    }

    pub fn active_target(&self) -> Option<ActiveTerminalTarget> {
        self.state.lock().target.clone()
    }

    /// Capture the current main-window terminal target for a selection share request.
    pub fn capture(&self, plugin_id: &str) -> Result<CapturedTerminalTarget, &'static str> {
        let state = self.state.lock();
        let Some(active) = state.target.as_ref() else {
            return Err("Select a live terminal in the main window first");
        };
        Ok(CapturedTerminalTarget {
            window_id: active.window_id,
            session_id: active.session_id.clone(),
            generation: active.generation,
            label: active.label.clone(),
            plugin_id: plugin_id.to_owned(),
            resource: format!(
                "terminal-session:{}:window:{}:generation:{}",
                active.session_id, active.window_id, active.generation
            ),
        })
    }

    pub fn is_current(&self, target: &CapturedTerminalTarget) -> bool {
        let state = self.state.lock();
        Self::matches_current(target, state.target.as_ref())
    }

    pub fn validate_selection_text(text: &str) -> Result<(), &'static str> {
        if text.is_empty() {
            return Err("Select terminal text before requesting a share");
        }
        if text.len() > MAX_SELECTION_TEXT_BYTES || text.contains('\0') {
            return Err("Terminal selection exceeds its byte limit");
        }
        Ok(())
    }

    pub fn validate_draft_text(text: &str) -> Result<(), &'static str> {
        if text.len() > MAX_SELECTION_TEXT_BYTES || text.contains('\0') {
            return Err("Terminal input draft exceeds its limit");
        }
        Ok(())
    }

    fn sign_payload(
        &self,
        nonce: &str,
        resource: &str,
        plugin_id: &str,
        plugin_version: &str,
        runtime_id: u64,
        expires_at: u64,
    ) -> String {
        let payload = json!([
            nonce,
            resource,
            plugin_id,
            plugin_version,
            runtime_id,
            expires_at,
        ])
        .to_string();
        let tag = hmac::sign(&self.key, payload.as_bytes());
        URL_SAFE_NO_PAD.encode(tag.as_ref())
    }

    /// Issue an HMAC-signed opaque handle bound to `(target, plugin_id, version, runtime_id)`.
    pub fn issue(
        &self,
        target: &CapturedTerminalTarget,
        plugin_version: &str,
        runtime_id: u64,
    ) -> Result<IssuedSelectionHandle, &'static str> {
        let mut state = self.state.lock();
        if !Self::matches_current(target, state.target.as_ref()) {
            return Err("Selected terminal connection or tab changed");
        }
        Self::prune_locked(&mut state);
        let runtime_count = state
            .handles
            .values()
            .filter(|entry| entry.runtime_id == runtime_id)
            .count();
        if state.handles.len() >= HANDLES_TOTAL || runtime_count >= HANDLES_PER_RUNTIME {
            return Err("Terminal selection handle limit reached");
        }
        let expires_at = Self::now_ms(&state).saturating_add(HANDLE_TTL_MS);
        let mut nonce_bytes = [0u8; 24];
        rand::fill(&mut nonce_bytes).map_err(|_| "Terminal selection handle unavailable")?;
        let nonce = URL_SAFE_NO_PAD.encode(nonce_bytes);
        let sig = self.sign_payload(
            &nonce,
            &target.resource,
            &target.plugin_id,
            plugin_version,
            runtime_id,
            expires_at,
        );
        let handle = format!("{nonce}.{sig}");
        state.handles.insert(
            handle.clone(),
            HandleEntry {
                target: target.clone(),
                plugin_version: plugin_version.to_owned(),
                runtime_id,
                expires_at,
            },
        );
        Ok(IssuedSelectionHandle { handle, expires_at })
    }

    /// Resolve and verify an opaque handle for `terminal.input.propose`.
    pub fn resolve(
        &self,
        handle: &str,
        plugin_id: &str,
        plugin_version: &str,
        runtime_id: u64,
    ) -> Result<CapturedTerminalTarget, &'static str> {
        let mut state = self.state.lock();
        Self::prune_locked(&mut state);
        let Some((nonce, sig)) = handle.split_once('.') else {
            return Err("Terminal selection handle is unavailable");
        };
        let Some(entry) = state.handles.get(handle) else {
            return Err("Terminal selection handle is unavailable");
        };
        if entry.target.plugin_id != plugin_id
            || entry.plugin_version != plugin_version
            || entry.runtime_id != runtime_id
        {
            return Err("Terminal selection handle is unavailable");
        }
        let expected_payload = json!([
            nonce,
            entry.target.resource,
            entry.target.plugin_id,
            entry.plugin_version,
            entry.runtime_id,
            entry.expires_at,
        ])
        .to_string();
        let Ok(sig_bytes) = URL_SAFE_NO_PAD.decode(sig) else {
            return Err("Terminal selection handle is unavailable");
        };
        if hmac::verify(&self.key, expected_payload.as_bytes(), &sig_bytes).is_err() {
            return Err("Terminal selection handle is unavailable");
        }
        if !Self::matches_current(&entry.target, state.target.as_ref()) {
            return Err("Selected terminal connection or tab changed");
        }
        Ok(entry.target.clone())
    }

    pub fn release_runtime(&self, runtime_id: u64) {
        let mut state = self.state.lock();
        state.handles.retain(|_, entry| entry.runtime_id != runtime_id);
    }

    pub fn release_plugin(&self, plugin_id: &str) {
        let mut state = self.state.lock();
        state
            .handles
            .retain(|_, entry| entry.target.plugin_id != plugin_id);
    }

    pub fn clear_all(&self) {
        let mut state = self.state.lock();
        state.handles.clear();
        Self::bump_invalidation(&mut state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(session: &str, gen: u64) -> ActiveTerminalTarget {
        ActiveTerminalTarget {
            window_id: 1,
            session_id: session.into(),
            generation: gen,
            label: format!("Terminal {session}"),
        }
    }

    #[test]
    fn handle_binds_to_active_target_plugin_version_runtime_and_ttl() {
        let auth = TerminalSelectionAuthority::new();
        auth.set_clock_for_test(1_000_000);
        assert!(auth.capture("org.example.a").is_err());

        auth.set_target(Some(target("sess-a", 1)));
        let watch = auth.watch_target();
        let captured = auth.capture("org.example.a").unwrap();
        let issued = auth.issue(&captured, "1.0.0", 7).unwrap();
        assert!(issued.handle.len() >= 64);
        assert_eq!(issued.expires_at, 1_000_000 + HANDLE_TTL_MS);

        // Exact match succeeds.
        let resolved = auth.resolve(&issued.handle, "org.example.a", "1.0.0", 7).unwrap();
        assert_eq!(resolved.session_id, "sess-a");

        // Wrong plugin, version, or runtime is rejected.
        assert!(auth.resolve(&issued.handle, "org.example.b", "1.0.0", 7).is_err());
        assert!(auth.resolve(&issued.handle, "org.example.a", "2.0.0", 7).is_err());
        assert!(auth.resolve(&issued.handle, "org.example.a", "1.0.0", 8).is_err());

        // Expiry invalidates handle.
        auth.set_clock_for_test(1_000_000 + HANDLE_TTL_MS);
        assert!(auth.resolve(&issued.handle, "org.example.a", "1.0.0", 7).is_err());

        // Switching tabs invalidates handle and cancels target watcher.
        auth.set_clock_for_test(1_000_000);
        let issued2 = auth.issue(&captured, "1.0.0", 7).unwrap();
        assert!(!watch.is_cancelled());
        auth.set_target(Some(target("sess-b", 1)));
        assert!(watch.is_cancelled());
        assert!(auth.resolve(&issued2.handle, "org.example.a", "1.0.0", 7).is_err());
    }

    #[test]
    fn enforces_per_runtime_cap_and_releases_on_revoke_and_lock() {
        let auth = TerminalSelectionAuthority::new();
        auth.set_clock_for_test(5_000);
        auth.set_target(Some(target("sess-a", 1)));
        let cap = auth.capture("org.example.a").unwrap();
        let mut handles = Vec::new();
        for _ in 0..HANDLES_PER_RUNTIME {
            handles.push(auth.issue(&cap, "1.0.0", 1).unwrap().handle);
        }
        assert!(auth.issue(&cap, "1.0.0", 1).is_err());
        // Different runtime still allowed.
        let h_other = auth.issue(&cap, "1.0.0", 2).unwrap().handle;
        auth.release_runtime(1);
        assert!(auth.resolve(&handles[0], "org.example.a", "1.0.0", 1).is_err());
        assert!(auth.resolve(&h_other, "org.example.a", "1.0.0", 2).is_ok());
        auth.clear_all();
        assert!(auth.resolve(&h_other, "org.example.a", "1.0.0", 2).is_err());
    }
}
