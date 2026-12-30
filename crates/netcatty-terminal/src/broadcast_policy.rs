//! Broadcast security & targeting rules, live sensitive-input registry,
//! keystroke broadcast gating, and compose/snippet payload framing.
//!
//! 1:1 Rust port of:
//! - `domain/terminalBroadcast.ts` (`04d4-018`–`04d4-021`)
//! - `components/terminal/runtime/terminalSensitiveInputRegistry.ts` (`04d3-071`)
//! - `components/terminal/runtime/terminalKeystrokeBroadcastGate.test.ts` (`04d3-041`)
//! - `components/terminal/runtime/terminalComposeSend.test.ts` (`04d3-004`)

use crate::engine::MultiLineRunMode;
use crate::prompt_security::SensitiveLatchSource;
use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

pub const AUTO_RUN_SNIPPET_LINE_DELAY_MS: u64 = 250;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BroadcastSensitivePromptInput {
    pub sensitive_prompt_active: bool,
    pub broadcast_password_bypass: bool,
    pub sensitive_prompt_source: Option<SensitiveLatchSource>,
    pub alternate_screen: bool,
}

/// Fail-closed password-prompt broadcast guard (`#4107`).
///
/// Pauses broadcasting while an untrusted or explicit sensitive prompt is active
/// on any screen unless the opt-in `broadcast_password_bypass` is enabled.
pub fn should_broadcast_during_sensitive_prompt(input: BroadcastSensitivePromptInput) -> bool {
    !input.sensitive_prompt_active || input.broadcast_password_bypass
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeSendTarget {
    All,
    Active,
}

pub fn compose_send_target_after_toolbar_toggle(toolbar_enabled: bool) -> ComposeSendTarget {
    if toolbar_enabled {
        ComposeSendTarget::All
    } else {
        ComposeSendTarget::Active
    }
}

pub fn flip_compose_send_target(target: ComposeSendTarget) -> ComposeSendTarget {
    match target {
        ComposeSendTarget::All => ComposeSendTarget::Active,
        ComposeSendTarget::Active => ComposeSendTarget::All,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastSessionMeta {
    pub id: String,
    pub workspace_id: Option<String>,
    pub hidden_from_tabs: bool,
    pub external_mcp_owned: bool,
}

impl BroadcastSessionMeta {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            workspace_id: None,
            hidden_from_tabs: false,
            external_mcp_owned: false,
        }
    }
}

/// Resolve exact peer target session IDs for terminal broadcast fan-out.
///
/// - Direct target IDs bypass workspace and global mode selection, but never ownership.
/// - Workspace sessions fan out ONLY to other sessions in the same workspace.
/// - Hidden orphan sessions never fan out.
/// - Visible orphan sessions fan out ONLY to other visible orphan sessions when
///   `global_broadcast_enabled` or `include_global_peers_without_toolbar` is true.
pub fn resolve_terminal_broadcast_target_ids(
    sessions: &[BroadcastSessionMeta],
    source_session_id: &str,
    global_broadcast_enabled: bool,
    direct_target_session_ids: Option<&[String]>,
    include_global_peers_without_toolbar: bool,
) -> Vec<String> {
    let Some(source) = sessions.iter().find(|s| s.id == source_session_id) else {
        return Vec::new();
    };
    let peers = sessions.iter().filter(|s| s.external_mcp_owned == source.external_mcp_owned);
    if let Some(direct) = direct_target_session_ids {
        let direct_set: HashSet<&str> = direct.iter().map(String::as_str).collect();
        return peers
            .filter(|s| direct_set.contains(s.id.as_str()))
            .map(|s| s.id.clone())
            .collect();
    }

    if let Some(workspace_id) = source.workspace_id.as_deref() {
        return peers
            .filter(|s| {
                s.workspace_id.as_deref() == Some(workspace_id) && s.id != source_session_id
            })
            .map(|s| s.id.clone())
            .collect();
    }

    if source.hidden_from_tabs {
        return Vec::new();
    }
    if !global_broadcast_enabled && !include_global_peers_without_toolbar {
        return Vec::new();
    }

    peers
        .filter(|s| s.workspace_id.is_none() && !s.hidden_from_tabs && s.id != source_session_id)
        .map(|s| s.id.clone())
        .collect()
}

/// Keystroke broadcast gate matching `terminalKeystrokeBroadcastGate.test.ts` (`04d3-041`).
///
/// Carried sensitive paste stays closed even on alternate screen or with bypass
/// disabled; raw and Kitty keystroke broadcast both consult
/// `should_broadcast_during_sensitive_prompt`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeystrokeBroadcastGateInput {
    pub is_broadcast_enabled: bool,
    pub has_broadcast_handler: bool,
    pub suppress_terminal_broadcast: bool,
    pub handling_kitty_broadcast: bool,
    pub sensitive_prompt_active: bool,
    pub sensitive_prompt_source: Option<SensitiveLatchSource>,
    pub carried_sensitive: bool,
    pub broadcast_password_bypass: bool,
    pub alternate_screen: bool,
}

pub fn can_broadcast_terminal_keystroke(input: KeystrokeBroadcastGateInput) -> bool {
    if !input.is_broadcast_enabled
        || !input.has_broadcast_handler
        || input.suppress_terminal_broadcast
        || input.handling_kitty_broadcast
    {
        return false;
    }
    if input.carried_sensitive && !input.broadcast_password_bypass {
        return false;
    }
    should_broadcast_during_sensitive_prompt(BroadcastSensitivePromptInput {
        sensitive_prompt_active: input.sensitive_prompt_active,
        broadcast_password_bypass: input.broadcast_password_bypass,
        sensitive_prompt_source: input.sensitive_prompt_source,
        alternate_screen: input.alternate_screen,
    })
}

pub fn is_kitty_broadcast_sensitive_suppressed(
    sensitive_prompt_active: bool,
    sensitive_prompt_source: Option<SensitiveLatchSource>,
    broadcast_password_bypass: bool,
    alternate_screen: bool,
) -> bool {
    !should_broadcast_during_sensitive_prompt(BroadcastSensitivePromptInput {
        sensitive_prompt_active,
        broadcast_password_bypass,
        sensitive_prompt_source,
        alternate_screen,
    })
}

/// Options for building a compose-bar or snippet terminal command payload (`04d3-004`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommandPayloadOptions {
    pub no_auto_run: bool,
    pub multi_line_run_mode: MultiLineRunMode,
    pub prefer_bracketed_paste: bool,
    pub term_bracketed_paste_mode: bool,
    pub disable_bracketed_paste: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCommandPayload {
    pub data: String,
    pub line_delay_ms: Option<u64>,
}

pub fn should_delay_auto_run_snippet_input(
    data: &str,
    no_auto_run: bool,
    multi_line_run_mode: MultiLineRunMode,
) -> bool {
    if no_auto_run {
        return false;
    }
    if multi_line_run_mode == MultiLineRunMode::Paste {
        return false;
    }
    let normalized = data.replace("\r\n", "\n").replace('\r', "\n");
    let without_submit_enter = normalized.strip_suffix('\n').unwrap_or(&normalized);
    without_submit_enter.contains('\n')
}

/// Build the exact wire payload for compose-bar submission or snippet execution.
///
/// Matches `Terminal.tsx:3773-3793` (`terminalComposeSend.test.ts:47-75`):
/// - Normalizes `\r\n` and `\r` to `\n`.
/// - Wraps multiline commands in `\x1b[200~...\x1b[201~` BEFORE appending `\r`
///   whenever `term_bracketed_paste_mode` is active and either
///   `prefer_bracketed_paste` is true (compose bar, even if clipboard
///   bracketing is disabled) OR `!disable_bracketed_paste`, unless
///   `line_delay_ms` is active.
/// - Single-line commands are sent verbatim + `\r` (unless `no_auto_run`).
pub fn build_terminal_command_payload(
    command: &str,
    options: CommandPayloadOptions,
) -> PreparedCommandPayload {
    let mut data = command.replace("\r\n", "\n").replace('\r', "\n");
    let line_delay_ms = should_delay_auto_run_snippet_input(
        &data,
        options.no_auto_run,
        options.multi_line_run_mode,
    )
    .then_some(AUTO_RUN_SNIPPET_LINE_DELAY_MS);
    let is_multi_line = data.contains('\n');
    if line_delay_ms.is_none()
        && is_multi_line
        && options.term_bracketed_paste_mode
        && (options.prefer_bracketed_paste || !options.disable_bracketed_paste)
    {
        let safe = data.replace("\x1b[201~", "");
        data = format!("\x1b[200~{safe}\x1b[201~");
    }
    if !options.no_auto_run {
        data.push('\r');
    }
    PreparedCommandPayload {
        data,
        line_delay_ms,
    }
}

/// Process-wide live sensitive-input reader registry matching
/// `components/terminal/runtime/terminalSensitiveInputRegistry.ts` (`04d3-071`).
type SensitiveReaderFn = Arc<dyn Fn() -> bool + Send + Sync>;

static SENSITIVE_INPUT_READERS: LazyLock<RwLock<HashMap<String, SensitiveReaderFn>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

pub struct SensitiveInputReaderGuard {
    session_id: String,
    reader: SensitiveReaderFn,
}

impl Drop for SensitiveInputReaderGuard {
    fn drop(&mut self) {
        let mut map = SENSITIVE_INPUT_READERS.write();
        if map
            .get(&self.session_id)
            .is_some_and(|existing| Arc::ptr_eq(existing, &self.reader))
        {
            map.remove(&self.session_id);
        }
    }
}

pub fn register_terminal_sensitive_input_reader(
    session_id: impl Into<String>,
    reader: impl Fn() -> bool + Send + Sync + 'static,
) -> SensitiveInputReaderGuard {
    let session_id = session_id.into();
    let reader: SensitiveReaderFn = Arc::new(reader);
    SENSITIVE_INPUT_READERS
        .write()
        .insert(session_id.clone(), Arc::clone(&reader));
    SensitiveInputReaderGuard { session_id, reader }
}

pub fn is_terminal_sensitive_input_active(session_id: &str) -> bool {
    let reader = SENSITIVE_INPUT_READERS.read().get(session_id).cloned();
    reader.is_some_and(|f| f())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn meta(id: &str, workspace_id: Option<&str>, hidden_from_tabs: bool) -> BroadcastSessionMeta {
        BroadcastSessionMeta {
            id: id.into(),
            workspace_id: workspace_id.map(str::to_owned),
            hidden_from_tabs,
            external_mcp_owned: false,
        }
    }

    #[test]
    fn external_mcp_broadcast_ownership_applies_even_to_direct_targets() {
        let mut sessions = vec![
            meta("user", None, false),
            meta("peer", None, false),
            meta("agent", None, false),
            meta("other", None, false),
        ];
        sessions[2].external_mcp_owned = true;
        sessions[3].external_mcp_owned = true;
        let direct = ["peer".to_owned(), "other".to_owned()];
        for workspace in [None, Some("shared")] {
            for session in &mut sessions {
                session.workspace_id = workspace.map(str::to_owned);
            }
            for (id, peer) in [("user", "peer"), ("agent", "other")] {
                for (global, targets, compose) in [
                    (true, None, false),
                    (false, Some(direct.as_slice()), false),
                    (false, None, true),
                ] {
                    assert_eq!(
                        resolve_terminal_broadcast_target_ids(&sessions, id, global, targets, compose),
                        vec![peer]
                    );
                }
            }
        }
    }

    #[test]
    fn workspace_and_global_broadcast_target_resolution_matches_official_spec() {
        // Workspace broadcast targets only other sessions in the source workspace
        let ws_sessions = vec![
            meta("source", Some("workspace-1"), false),
            meta("peer", Some("workspace-1"), false),
            meta("other-workspace", Some("workspace-2"), false),
            meta("orphan", None, false),
        ];
        assert_eq!(
            resolve_terminal_broadcast_target_ids(&ws_sessions, "source", true, None, false),
            vec!["peer"]
        );

        // Global broadcast targets only other visible orphan sessions
        let global_sessions = vec![
            meta("source", None, false),
            meta("peer", None, false),
            meta("workspace-peer", Some("workspace-1"), false),
            meta("hidden-orphan", None, true),
        ];
        assert_eq!(
            resolve_terminal_broadcast_target_ids(&global_sessions, "source", true, None, false),
            vec!["peer"]
        );
        assert!(
            resolve_terminal_broadcast_target_ids(&global_sessions, "source", false, None, false)
                .is_empty()
        );

        // Direct target IDs bypass workspace and global mode selection
        let direct_sessions = vec![
            meta("source", Some("workspace-1"), false),
            meta("peer", Some("workspace-1"), false),
            meta("direct-target", None, false),
        ];
        let direct = vec!["direct-target".to_owned()];
        assert_eq!(
            resolve_terminal_broadcast_target_ids(
                &direct_sessions,
                "source",
                false,
                Some(&direct),
                false
            ),
            vec!["direct-target"]
        );

        // Missing or hidden global sources do not fan out
        let hidden_sessions = vec![meta("hidden-source", None, true), meta("peer", None, false)];
        assert!(
            resolve_terminal_broadcast_target_ids(&hidden_sessions, "missing", true, None, false)
                .is_empty()
        );
        assert!(resolve_terminal_broadcast_target_ids(
            &hidden_sessions,
            "hidden-source",
            true,
            None,
            false
        )
        .is_empty());

        // Compose send target state transitions
        assert_eq!(
            compose_send_target_after_toolbar_toggle(true),
            ComposeSendTarget::All
        );
        assert_eq!(
            compose_send_target_after_toolbar_toggle(false),
            ComposeSendTarget::Active
        );
        assert_eq!(
            flip_compose_send_target(ComposeSendTarget::All),
            ComposeSendTarget::Active
        );
        assert_eq!(
            flip_compose_send_target(ComposeSendTarget::Active),
            ComposeSendTarget::All
        );

        // Compose peer fan-out reaches visible orphan peers even with toolbar broadcast off
        let orphan_sessions = vec![
            meta("source", None, false),
            meta("peer", None, false),
            meta("hidden-orphan", None, true),
        ];
        assert_eq!(
            resolve_terminal_broadcast_target_ids(&orphan_sessions, "source", false, None, true),
            vec!["peer"]
        );
        assert!(resolve_terminal_broadcast_target_ids(
            &hidden_sessions,
            "hidden-source",
            false,
            None,
            true
        )
        .is_empty());
    }

    #[test]
    fn sensitive_prompt_broadcast_guard_is_fail_closed_across_all_screens_and_sources() {
        for source in [
            None,
            Some(SensitiveLatchSource::Heuristic),
            Some(SensitiveLatchSource::Explicit),
        ] {
            for alternate_screen in [false, true] {
                for sensitive_prompt_active in [false, true] {
                    for broadcast_password_bypass in [false, true] {
                        let expected = !sensitive_prompt_active || broadcast_password_bypass;
                        assert_eq!(
                            should_broadcast_during_sensitive_prompt(
                                BroadcastSensitivePromptInput {
                                    sensitive_prompt_active,
                                    broadcast_password_bypass,
                                    sensitive_prompt_source: source,
                                    alternate_screen,
                                }
                            ),
                            expected
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn keystroke_broadcast_gate_matches_official_spec() {
        for alternate_screen in [false, true] {
            for source in [
                SensitiveLatchSource::Heuristic,
                SensitiveLatchSource::Explicit,
            ] {
                let base = KeystrokeBroadcastGateInput {
                    is_broadcast_enabled: true,
                    has_broadcast_handler: true,
                    suppress_terminal_broadcast: false,
                    handling_kitty_broadcast: false,
                    sensitive_prompt_active: true,
                    sensitive_prompt_source: Some(source),
                    carried_sensitive: false,
                    broadcast_password_bypass: false,
                    alternate_screen,
                };
                assert!(!can_broadcast_terminal_keystroke(base));
                assert!(is_kitty_broadcast_sensitive_suppressed(
                    true,
                    Some(source),
                    false,
                    alternate_screen
                ));

                let bypassed = KeystrokeBroadcastGateInput {
                    broadcast_password_bypass: true,
                    ..base
                };
                assert!(can_broadcast_terminal_keystroke(bypassed));
                assert!(!is_kitty_broadcast_sensitive_suppressed(
                    true,
                    Some(source),
                    true,
                    alternate_screen
                ));

                let carried = KeystrokeBroadcastGateInput {
                    sensitive_prompt_active: false,
                    carried_sensitive: true,
                    ..base
                };
                assert!(!can_broadcast_terminal_keystroke(carried));
            }
        }
    }

    #[test]
    fn compose_and_snippet_command_payload_framing_matches_official_spec() {
        // Compose brackets multiline commands before final \r even when clipboard bracketing disabled
        let compose = build_terminal_command_payload(
            "echo one\r\necho two\necho three",
            CommandPayloadOptions {
                no_auto_run: false,
                multi_line_run_mode: MultiLineRunMode::Paste,
                prefer_bracketed_paste: true,
                term_bracketed_paste_mode: true,
                disable_bracketed_paste: true,
            },
        );
        assert_eq!(compose.data, "\x1b[200~echo one\necho two\necho three\x1b[201~\r");
        assert_eq!(compose.line_delay_ms, None);

        // Single-line compose sends verbatim + \r
        let single = build_terminal_command_payload(
            "echo one",
            CommandPayloadOptions {
                prefer_bracketed_paste: true,
                term_bracketed_paste_mode: true,
                disable_bracketed_paste: true,
                ..Default::default()
            },
        );
        assert_eq!(single.data, "echo one\r");

        // Multiline snippet with clipboard bracketing disabled and no prefer_bracketed_paste
        let unbracketed = build_terminal_command_payload(
            "echo one\necho two",
            CommandPayloadOptions {
                term_bracketed_paste_mode: true,
                disable_bracketed_paste: true,
                ..Default::default()
            },
        );
        assert_eq!(unbracketed.data, "echo one\necho two\r");

        // no_auto_run omits trailing \r
        let no_run = build_terminal_command_payload(
            "echo one\necho two",
            CommandPayloadOptions {
                no_auto_run: true,
                term_bracketed_paste_mode: true,
                disable_bracketed_paste: true,
                ..Default::default()
            },
        );
        assert_eq!(no_run.data, "echo one\necho two");

        // lineDelay mode sets 250ms delay and does NOT bracket
        let line_delay = build_terminal_command_payload(
            "echo one\necho two",
            CommandPayloadOptions {
                multi_line_run_mode: MultiLineRunMode::LineDelay,
                term_bracketed_paste_mode: true,
                disable_bracketed_paste: false,
                ..Default::default()
            },
        );
        assert_eq!(line_delay.data, "echo one\necho two\r");
        assert_eq!(line_delay.line_delay_ms, Some(250));

        // Unsupported terminal bracketed paste mode does not bracket
        let unsupported = build_terminal_command_payload(
            "echo one\necho two",
            CommandPayloadOptions {
                prefer_bracketed_paste: true,
                term_bracketed_paste_mode: false,
                disable_bracketed_paste: true,
                ..Default::default()
            },
        );
        assert!(!unsupported.data.contains("\x1b[200~"));

        // Enabled clipboard bracketing brackets multiline snippets
        let enabled = build_terminal_command_payload(
            "echo one\necho two",
            CommandPayloadOptions {
                term_bracketed_paste_mode: true,
                disable_bracketed_paste: false,
                ..Default::default()
            },
        );
        assert_eq!(enabled.data, "\x1b[200~echo one\necho two\x1b[201~\r");
    }

    #[test]
    fn sensitive_input_registry_tracks_live_readers_and_safe_drop() {
        let id = "test-sensitive-registry-session-1";
        assert!(!is_terminal_sensitive_input_active(id));

        let flag1 = Arc::new(AtomicBool::new(false));
        let flag1_ref = Arc::clone(&flag1);
        let guard1 =
            register_terminal_sensitive_input_reader(id, move || flag1_ref.load(Ordering::Acquire));
        assert!(!is_terminal_sensitive_input_active(id));

        flag1.store(true, Ordering::Release);
        assert!(is_terminal_sensitive_input_active(id));

        // Re-registering replaces the active reader; dropping the old guard must NOT erase the new one
        let flag2 = Arc::new(AtomicBool::new(true));
        let flag2_ref = Arc::clone(&flag2);
        let guard2 =
            register_terminal_sensitive_input_reader(id, move || flag2_ref.load(Ordering::Acquire));
        drop(guard1);
        assert!(is_terminal_sensitive_input_active(id));

        drop(guard2);
        assert!(!is_terminal_sensitive_input_active(id));
    }
}
