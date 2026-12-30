//! Shared terminal tool execution pre-flight guards and result normalization
//! ported 1:1 from `infrastructure/ai/shared/toolExecutors.ts`.

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};

use crate::types::AiPermissionMode;

use super::safety::{check_command_safety, check_command_safety_common_only};

/// Non-terminal readiness verdict surfaced by `terminal_execute` / `terminal_start`
/// (`infrastructure/ai/aiChatStreamingSupport.ts:107`).
pub const SHELL_READINESS_UNKNOWN_CODE: &str = "SHELL_READINESS_UNKNOWN";

/// Detect tool results representing errors/denials (`{ error: "..." }` or `{ ok: false }`)
/// while explicitly NOT flagging `SHELL_READINESS_UNKNOWN` as a terminal error (`06e-023`).
pub fn is_tool_result_error_value(output: &serde_json::Value) -> bool {
    if let Some(obj) = output.as_object() {
        if obj.get("code").and_then(serde_json::Value::as_str) == Some(SHELL_READINESS_UNKNOWN_CODE)
        {
            return false;
        }
        if obj.get("error").is_some_and(serde_json::Value::is_string) {
            return true;
        }
        if obj.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
            return true;
        }
        return false;
    }
    output
        .as_str()
        .is_some_and(is_tool_result_error_str)
}

/// Detect stringified JSON tool results representing errors/denials (`{ error }` or `{ ok: false }`)
/// while explicitly NOT flagging `SHELL_READINESS_UNKNOWN` (`06e-023`).
pub fn is_tool_result_error_str(output: &str) -> bool {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(output) else {
        return false;
    };
    let Some(obj) = parsed.as_object() else {
        return false;
    };
    if obj.get("code").and_then(serde_json::Value::as_str) == Some(SHELL_READINESS_UNKNOWN_CODE) {
        return false;
    }
    if obj.get("error").is_some_and(serde_json::Value::is_string) {
        return true;
    }
    obj.get("ok").and_then(serde_json::Value::as_bool) == Some(false)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutorSessionMeta {
    pub session_id: String,
    pub hostname: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
    #[serde(default)]
    pub connected: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ExecutorContext {
    pub workspace_id: Option<String>,
    pub workspace_name: Option<String>,
    pub sessions: Vec<ExecutorSessionMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeExecResponse {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolExecResult<T> {
    Ok {
        data: T,
    },
    Err {
        error: String,
        code: Option<String>,
        data: Option<T>,
    },
}

pub fn validate_session_scope(context: &ExecutorContext, session_id: &str) -> Option<String> {
    if context.sessions.iter().any(|s| s.session_id == session_id) {
        return None;
    }
    let available: Vec<&str> = context
        .sessions
        .iter()
        .map(|s| s.session_id.as_str())
        .collect();
    Some(format!(
        "Session \"{session_id}\" is not in the current scope. Available sessions: {}",
        available.join(", ")
    ))
}

pub fn is_network_device_session(session: Option<&ExecutorSessionMeta>) -> bool {
    let Some(s) = session else {
        return false;
    };
    let proto = s.protocol.as_deref().unwrap_or("");
    let is_ssh_or_serial = proto == "ssh" || proto == "serial";
    proto == "serial" || (s.device_type.as_deref() == Some("network") && is_ssh_or_serial)
}

/// Official `executeTerminalExecute` pre-flight validation (`toolExecutors.ts:66-100`).
/// Returns `Ok(is_network_device)` when all guards pass, or `Err(message)` when blocked.
pub fn preflight_terminal_execute(
    context: &ExecutorContext,
    command_blocklist: Option<&[String]>,
    permission_mode: AiPermissionMode,
    session_id: &str,
    command: &str,
) -> Result<bool, String> {
    if session_id.is_empty() || command.is_empty() {
        return Err("Missing sessionId or command".to_string());
    }
    if let Some(scope_err) = validate_session_scope(context, session_id) {
        return Err(scope_err);
    }
    if permission_mode == AiPermissionMode::Observer {
        return Err(
            "Observer mode: command execution is disabled. Switch to Confirm or Auto mode to execute commands."
                .to_string(),
        );
    }

    let target = context.sessions.iter().find(|s| s.session_id == session_id);
    let is_network_device = is_network_device_session(target);
    if !is_network_device {
        let safety = match target.and_then(|s| s.shell_type.as_deref()) {
            Some(shell_type) if !shell_type.is_empty() => {
                check_command_safety(command, command_blocklist, Some(shell_type))
            }
            _ => check_command_safety_common_only(command, command_blocklist),
        };
        if safety.blocked {
            return Err(format!(
                "Command blocked by safety policy. Matched pattern: {}",
                safety.matched_pattern.unwrap_or_default()
            ));
        }
    }

    Ok(is_network_device)
}

/// Full `executeTerminalExecute` matching `toolExecutors.ts:66-129`.
pub async fn execute_terminal_execute<F>(
    context: &ExecutorContext,
    command_blocklist: Option<&[String]>,
    permission_mode: AiPermissionMode,
    session_id: &str,
    command: &str,
    chat_session_id: Option<&str>,
    exec_fn: F,
) -> ToolExecResult<TerminalExecOutput>
where
    F: FnOnce(String, String, Option<String>) -> BoxFuture<'static, BridgeExecResponse>,
{
    let is_network_device = match preflight_terminal_execute(
        context,
        command_blocklist,
        permission_mode,
        session_id,
        command,
    ) {
        Ok(flag) => flag,
        Err(error) => {
            return ToolExecResult::Err {
                error,
                code: None,
                data: None,
            };
        }
    };

    let result = exec_fn(
        session_id.to_string(),
        command.to_string(),
        chat_session_id.map(str::to_owned),
    )
    .await;

    let normalized_exit_code = if is_network_device {
        result.exit_code
    } else {
        Some(result.exit_code.unwrap_or(-1))
    };

    if !result.ok {
        if let Some(error) = result.error {
            return ToolExecResult::Err {
                error,
                code: result.code,
                data: Some(TerminalExecOutput {
                    stdout: result.stdout,
                    stderr: result.stderr,
                    exit_code: normalized_exit_code,
                }),
            };
        }
    }

    ToolExecResult::Ok {
        data: TerminalExecOutput {
            stdout: result.stdout,
            stderr: result.stderr,
            exit_code: normalized_exit_code,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::safety::default_command_blocklist;

    fn sample_context() -> ExecutorContext {
        ExecutorContext {
            workspace_id: Some("ws-1".into()),
            workspace_name: Some("Prod".into()),
            sessions: vec![
                ExecutorSessionMeta {
                    session_id: "ssh-linux".into(),
                    hostname: "10.0.0.1".into(),
                    label: "web-1".into(),
                    protocol: Some("ssh".into()),
                    shell_type: Some("posix".into()),
                    device_type: None,
                    connected: true,
                    ..Default::default()
                },
                ExecutorSessionMeta {
                    session_id: "ssh-cisco".into(),
                    hostname: "10.0.0.2".into(),
                    label: "core-sw".into(),
                    protocol: Some("ssh".into()),
                    shell_type: None,
                    device_type: Some("network".into()),
                    connected: true,
                    ..Default::default()
                },
                ExecutorSessionMeta {
                    session_id: "serial-1".into(),
                    hostname: "/dev/ttyUSB0".into(),
                    label: "console".into(),
                    protocol: Some("serial".into()),
                    shell_type: None,
                    device_type: None,
                    connected: true,
                    ..Default::default()
                },
                ExecutorSessionMeta {
                    session_id: "ssh-unprobed".into(),
                    hostname: "10.0.0.3".into(),
                    label: "mystery".into(),
                    protocol: Some("ssh".into()),
                    shell_type: None,
                    device_type: None,
                    connected: true,
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn validates_empty_args_scope_and_observer_mode() {
        let ctx = sample_context();
        let bl = default_command_blocklist();
        assert_eq!(
            preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Confirm, "", "ls"),
            Err("Missing sessionId or command".into())
        );
        assert_eq!(
            preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Confirm, "ssh-linux", ""),
            Err("Missing sessionId or command".into())
        );
        let scope_err = preflight_terminal_execute(
            &ctx,
            Some(&bl),
            AiPermissionMode::Confirm,
            "unknown-id",
            "ls",
        )
        .unwrap_err();
        assert!(scope_err.contains("Session \"unknown-id\" is not in the current scope."));
        assert!(scope_err.contains("ssh-linux"));
        assert!(scope_err.contains("ssh-cisco"));

        let obs_err = preflight_terminal_execute(
            &ctx,
            Some(&bl),
            AiPermissionMode::Observer,
            "ssh-linux",
            "ls",
        )
        .unwrap_err();
        assert!(obs_err.starts_with("Observer mode: command execution is disabled."));
    }

    #[test]
    fn skips_blocklist_on_serial_and_network_devices_and_uses_common_only_when_unprobed() {
        let ctx = sample_context();
        let bl = default_command_blocklist();

        // Network SSH device and Serial bypass shell blocklist (e.g. Cisco `shutdown`)
        assert_eq!(
            preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Auto, "ssh-cisco", "shutdown"),
            Ok(true)
        );
        assert_eq!(
            preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Auto, "serial-1", "shutdown"),
            Ok(true)
        );

        // Normal POSIX SSH blocks both common (`shutdown`) and posix (`eval`)
        assert!(preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Auto, "ssh-linux", "shutdown").is_err());
        assert!(preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Auto, "ssh-linux", "eval echo hi").is_err());

        // Unprobed SSH pre-filters common-only (`shutdown` blocked, `eval` deferred to live bridge)
        assert!(preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Auto, "ssh-unprobed", "shutdown").is_err());
        assert_eq!(
            preflight_terminal_execute(&ctx, Some(&bl), AiPermissionMode::Auto, "ssh-unprobed", "eval echo hi"),
            Ok(false)
        );
    }

    #[tokio::test]
    async fn preserves_shell_readiness_unknown_and_null_exit_code_for_network_devices() {
        let ctx = sample_context();
        let bl = default_command_blocklist();
        let readiness = execute_terminal_execute(
            &ctx,
            Some(&bl),
            AiPermissionMode::Auto,
            "ssh-linux",
            "uname -a",
            Some("chat-1"),
            |_, _, _| {
                Box::pin(async {
                    BridgeExecResponse {
                        ok: false,
                        stdout: "partial".into(),
                        stderr: String::new(),
                        exit_code: None,
                        error: Some("shell prompt not ready".into()),
                        code: Some(SHELL_READINESS_UNKNOWN_CODE.into()),
                    }
                })
            },
        )
        .await;
        assert_eq!(
            readiness,
            ToolExecResult::Err {
                error: "shell prompt not ready".into(),
                code: Some(SHELL_READINESS_UNKNOWN_CODE.into()),
                data: Some(TerminalExecOutput {
                    stdout: "partial".into(),
                    stderr: String::new(),
                    exit_code: Some(-1),
                }),
            }
        );

        let cisco = execute_terminal_execute(
            &ctx,
            Some(&bl),
            AiPermissionMode::Auto,
            "ssh-cisco",
            "show version",
            None,
            |_, _, _| {
                Box::pin(async {
                    BridgeExecResponse {
                        ok: true,
                        stdout: "Cisco IOS".into(),
                        stderr: String::new(),
                        exit_code: None,
                        error: None,
                        code: None,
                    }
                })
            },
        )
        .await;
        assert_eq!(
            cisco,
            ToolExecResult::Ok {
                data: TerminalExecOutput {
                    stdout: "Cisco IOS".into(),
                    stderr: String::new(),
                    exit_code: None,
                },
            }
        );
    }

    #[test]
    fn is_tool_result_error_classifies_structured_errors_and_exempts_readiness_unknown() {
        assert_eq!(SHELL_READINESS_UNKNOWN_CODE, "SHELL_READINESS_UNKNOWN");
        assert!(!is_tool_result_error_value(&serde_json::Value::Null));
        assert!(!is_tool_result_error_value(&serde_json::json!({"ok": true})));
        assert!(is_tool_result_error_value(&serde_json::json!({"ok": false})));
        assert!(is_tool_result_error_value(&serde_json::json!({"error": "denied"})));
        assert!(!is_tool_result_error_value(&serde_json::json!({
            "ok": false,
            "code": SHELL_READINESS_UNKNOWN_CODE,
            "error": "prompt unknown"
        })));
        assert!(!is_tool_result_error_str("plain output"));
        assert!(is_tool_result_error_str(r#"{"error":"failed"}"#));
        assert!(is_tool_result_error_str(r#"{"ok":false}"#));
        assert!(!is_tool_result_error_str(
            r#"{"ok":false,"code":"SHELL_READINESS_UNKNOWN","error":"prompt unknown"}"#
        ));
    }
}
