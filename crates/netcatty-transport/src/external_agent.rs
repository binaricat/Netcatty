//! Subprocess drivers for Codex, Claude Code, Grok and ACP-backed managed agents.

mod acp;
pub(crate) mod activity;
mod claude;
mod catalog;
pub use catalog::probe_agent_models;
mod codex;
mod grok;
mod opencode;
pub use opencode::{run_opencode_turn, OpenCodeRequest};
mod process;
pub use grok::{grok_runtime, run_grok_turn, GrokRequest};
pub use acp::{CodebuddyOptions, run_configured_acp_turn, build_acp_mcp_servers, run_acp_turn, run_managed_acp_turn, AcpRequest};
pub use claude::{ClaudeOptions, run_configured_claude_turn, build_claude_mcp_config_json, run_claude_turn, run_managed_claude_turn, run_steerable_claude_turn, ClaudeRequest};
pub use codex::{
    build_codex_mcp_servers, probe_codex_app_server, probe_codex_models, run_codex_turn,
    run_managed_codex_turn, run_steerable_codex_turn, CodexRequest,
};

use crate::ai_managed_agents::ManagedAgentKey;
use crate::types::{AiMessage, AiPermissionMode};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub const OBSERVER_DENIED_CANCELLED: &str =
    "Observer mode denied a tool request. The external agent cancelled this turn.";

pub struct ExternalSteerRequest {
    pub text: String,
    pub accepted: async_channel::Sender<bool>,
}

/// Maximum user turns scanned backward when building durable bridge provenance.
pub const MAX_DURABLE_SCAN_TURNS: usize = 20;
/// Maximum recent raw messages kept verbatim at the tail of an external bridge context.
pub const MAX_RECENT_RAW_MESSAGES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExternalAgentKind {
    CodexSdk,
    CodexAppServer,
    ClaudeCode,
    Copilot,
    Agy,
    Cursor,
    OpenCode,
    Grok,
    GrokStreaming,
    CodeBuddy,
    Mimo,
    Acp,
}

impl ExternalAgentKind {
    pub fn from_managed_key(key: ManagedAgentKey) -> Self {
        match key {
            ManagedAgentKey::Codex => Self::CodexSdk,
            ManagedAgentKey::Claude => Self::ClaudeCode,
            ManagedAgentKey::Copilot => Self::Copilot,
            ManagedAgentKey::Agy => Self::Agy,
            ManagedAgentKey::Cursor => Self::Cursor,
            ManagedAgentKey::Opencode => Self::OpenCode,
            ManagedAgentKey::Grok => Self::Grok,
            ManagedAgentKey::Codebuddy => Self::CodeBuddy,
            ManagedAgentKey::Mimo => Self::Mimo,
        }
    }

    pub fn from_backend_or_id(backend: &str, id: &str) -> Self {
        fn strip_prefix(s: &str) -> &str {
            let trimmed = s.trim();
            trimmed.strip_prefix("discovered_").unwrap_or(trimmed)
        }
        if let Some(key) = ManagedAgentKey::parse(strip_prefix(backend))
            .or_else(|| ManagedAgentKey::parse(strip_prefix(id)))
        {
            return Self::from_managed_key(key);
        }
        Self::Acp
    }

    pub fn runtime_id(self) -> &'static str {
        match self {
            Self::CodexSdk => "codex-sdk",
            Self::CodexAppServer => "codex-app-server",
            Self::ClaudeCode => "claude-code",
            Self::Copilot => "copilot",
            Self::Agy => "agy",
            Self::Cursor => "cursor",
            Self::OpenCode => "opencode",
            Self::Grok => "grok",
            Self::GrokStreaming => "grok-streaming-json",
            Self::CodeBuddy => "codebuddy",
            Self::Mimo => "mimo",
            Self::Acp => "acp",
        }
    }

    pub fn default_acp_args(self) -> Vec<String> {
        match self {
            Self::Copilot => vec!["--acp".into(), "--stdio".into()],
            Self::Agy => vec!["acp".into(), "--stdio".into()],
            Self::Cursor => vec!["acp".into()],
            Self::OpenCode => vec!["acp".into()],
            Self::Grok => vec!["--no-auto-update".into(), "agent".into(), "stdio".into()],
            Self::CodeBuddy => vec!["--acp".into()],
            Self::Mimo => vec!["acp".into()],
            Self::GrokStreaming | Self::CodexSdk | Self::CodexAppServer | Self::ClaudeCode | Self::Acp => Vec::new(),
        }
    }

    pub fn argv(self, command: &str) -> (String, Vec<String>) {
        match self {
            Self::CodexSdk => (command.to_string(), vec!["exec".into(), "--experimental-json".into()]),
            Self::CodexAppServer => (
                command.to_string(),
                vec!["app-server".into(), "--stdio".into()],
            ),
            Self::ClaudeCode => (command.to_string(), claude::argv()),
            other => (command.to_string(), other.default_acp_args()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalAgentTurn {
    pub text: String,
    pub raw: Vec<Value>,
}

/// Port of Electron `externalBridgeContext.ts:415-455`: bounds external agent
/// conversation replay to the last `MAX_DURABLE_SCAN_TURNS` (20) user turns,
/// summarizes older turns + tool-call provenance, and preserves at most
/// `MAX_RECENT_RAW_MESSAGES` (6) raw messages verbatim.
pub fn build_external_bridge_context(messages: &[AiMessage]) -> Vec<AiMessage> {
    if messages.len() <= MAX_RECENT_RAW_MESSAGES {
        return messages.to_vec();
    }

    // 1. Scan backward from tail for up to MAX_DURABLE_SCAN_TURNS user turns.
    let mut user_turns_seen = 0usize;
    let mut durable_scan_start = 0usize;
    for (idx, msg) in messages.iter().enumerate().rev() {
        if msg.role == "user" {
            user_turns_seen += 1;
            durable_scan_start = idx;
            if user_turns_seen >= MAX_DURABLE_SCAN_TURNS {
                break;
            }
        }
    }

    let recent_start = messages.len().saturating_sub(MAX_RECENT_RAW_MESSAGES);
    let summary_start = durable_scan_start.min(recent_start);
    let older = &messages[summary_start..recent_start];
    let recent = &messages[recent_start..];

    let mut out = Vec::with_capacity(1 + recent.len());
    if !older.is_empty() {
        let mut lines = Vec::new();
        let mut tool_provenance = Vec::new();
        for msg in older {
            let trimmed = msg.content.trim();
            if !trimmed.is_empty() {
                let snippet: String = trimmed.chars().take(160).collect();
                lines.push(format!("- {}: {}", msg.role, snippet.replace('\n', " ")));
            }
            for ex in &msg.exchanges {
                let status = if ex.is_error { "error" } else { "ok" };
                tool_provenance.push(format!("{}({})", ex.name, status));
            }
        }
        let mut summary = String::from("[Earlier conversation summary]\n");
        for line in lines {
            summary.push_str(&line);
            summary.push('\n');
        }
        if !tool_provenance.is_empty() {
            summary.push_str("Tool calls: ");
            summary.push_str(&tool_provenance.join(", "));
            summary.push('\n');
        }
        out.push(AiMessage {
            exchanges: Vec::new(),
            provider_continuation: None,
            files: Vec::new(),
            role: "system".to_owned(),
            content: summary.trim_end().to_owned(),
            tool_call_id: None,
            name: None,
        });
    }
    out.extend(recent.iter().cloned());
    out
}

pub async fn run_external_agent_turn(
    kind: ExternalAgentKind,
    command: &str,
    prompt: &str,
    cancel: &CancellationToken,
) -> Result<ExternalAgentTurn, String> {
    let cwd = std::env::current_dir().map_err(|err| err.to_string())?;
    match kind {
        ExternalAgentKind::CodexAppServer | ExternalAgentKind::CodexSdk => {
            run_managed_codex_turn(
                kind,
                CodexRequest {
                    command,
                    cwd: &cwd,
                    prompt,
                    allow_native_questions: false,
                    permission_mode: AiPermissionMode::Confirm,
                    model: None,
                    thread_id: None,
                    system_context: None,
                    mcp_servers: None,
                },
                cancel,
                None,
                None,
            )
            .await
        }
        ExternalAgentKind::GrokStreaming => {
            run_grok_turn(
                GrokRequest {
                    command,
                    cwd: &cwd,
                    prompt,
                    model: None,
                    session_id: None,
                    permission_mode: AiPermissionMode::Confirm,
                    tool_mode: "disabled",
                    mcp: None,
                },
                cancel,
                None,
                None,
            ).await
        }
        ExternalAgentKind::ClaudeCode => {
            run_claude_turn(
                ClaudeRequest {
                    command,
                    cwd: &cwd,
                    prompt,
                    permission_mode: AiPermissionMode::Confirm,
                    model: None,
                    resume_session_id: None,
                    mcp_config_json: None,
                    system_context: None,
                    tool_integration_mode: None,
                },
                cancel,
                None,
            )
            .await
        }
        other => {
            let owned_args = other.default_acp_args();
            let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
            run_acp_turn(
                AcpRequest {
                    cursor_api_key: None,
                    allow_native_questions: false,
                    command,
                    args: &arg_refs,
                    cwd: &cwd,
                    prompt,
                    permission_mode: AiPermissionMode::Confirm,
                    mcp_servers: Vec::new(),
                    session_id: None,
                },
                cancel,
                None,
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, content: &str) -> AiMessage {
        AiMessage {
            exchanges: Vec::new(),
            provider_continuation: None,
            files: Vec::new(),
            role: role.to_owned(),
            content: content.to_owned(),
            tool_call_id: None,
            name: None,
        }
    }

    #[test]
    fn external_bridge_context_bounds_to_20_user_turns_and_6_raw_messages() {
        let mut history = Vec::new();
        for turn in 1..=25 {
            history.push(msg("user", &format!("user-turn-{turn}")));
            history.push(msg("assistant", &format!("assistant-turn-{turn}")));
        }
        let bridged = build_external_bridge_context(&history);
        // 1 summary message + 6 raw messages
        assert_eq!(bridged.len(), 1 + MAX_RECENT_RAW_MESSAGES);
        assert_eq!(bridged[0].role, "system");
        // Turns 1..=5 are older than the 20-turn durable scan window and must be excluded.
        assert!(!bridged[0].content.contains("user-turn-1\n"));
        assert!(!bridged[0].content.contains("user-turn-5"));
        // Turn 6 is the start of the 20-turn durable scan window (turns 6..=25).
        assert!(bridged[0].content.contains("user-turn-6"));
        // Tail preserves last 6 raw messages verbatim (turns 23, 24, 25).
        assert_eq!(bridged[1].content, "user-turn-23");
        assert_eq!(bridged[6].content, "assistant-turn-25");
    }

    #[tokio::test]
    async fn acp_stdio_child_echoes_a_turn_and_official_argv_stays_stable() {
        assert_eq!(ExternalAgentKind::CodexAppServer.argv("codex").1, vec!["app-server".to_string(), "--stdio".to_string()]);
        assert!(ExternalAgentKind::ClaudeCode.argv("claude").1.iter().any(|arg| arg == "stream-json"));
        let script = r#"
import json,sys
for line in sys.stdin:
    msg=json.loads(line)
    if msg.get("method")=="initialize":
        sys.stdout.write(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":1}})+"\n")
        sys.stdout.flush()
    elif msg.get("method")=="session/new":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"sessionId":"echo"}}),flush=True)
    elif msg.get("method")=="session/prompt":
        text=msg["params"]["prompt"][0]["text"]
        print(json.dumps({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"echo","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"echo:"+text}}}}))
        sys.stdout.write(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"end_turn"}})+"\n")
        sys.stdout.flush()
        break
"#;
        let dir = tempfile::tempdir().unwrap();
        let wrapper = dir.path().join("echo-agent");
        std::fs::write(&wrapper, format!("#!/usr/bin/env python3\n{script}")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&wrapper).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&wrapper, perms).unwrap();
        }
        let turn = run_external_agent_turn(
            ExternalAgentKind::Acp,
            wrapper.to_str().unwrap(),
            "hello agent",
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(turn.text, "echo:hello agent");
    }

    #[test]
    fn all_nine_managed_agents_route_to_distinct_kinds_and_argvs() {
        for key in ManagedAgentKey::ALL {
            let kind = ExternalAgentKind::from_managed_key(*key);
            assert_ne!(kind, ExternalAgentKind::Acp, "{key:?} must not fall back to generic Acp");
            assert_eq!(
                ExternalAgentKind::from_backend_or_id(key.as_str(), ""),
                kind
            );
            assert_eq!(
                ExternalAgentKind::from_backend_or_id("", &format!("discovered_{}", key.as_str())),
                kind
            );
            assert!(!kind.runtime_id().is_empty());
            let (_cmd, args) = kind.argv(key.as_str());
            assert!(!args.is_empty(), "{key:?} must define default argv");
        }
        assert_eq!(
            ExternalAgentKind::from_backend_or_id("custom-agent", "custom-1"),
            ExternalAgentKind::Acp
        );
    }
}
