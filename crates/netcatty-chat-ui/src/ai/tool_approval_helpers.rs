//! Pure execution-context & approval-invocation helpers ported 1:1 from
//! `components/ai-elements/tool-call.tsx:137-239,347-352` (`06b-044`).

use std::rc::Rc;

use gpui_kit::SharedString;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiApprovalTarget {
    pub label: SharedString,
    pub hostname: SharedString,
}

#[derive(Default)]
pub struct AiToolCallCardOptions {
    pub approval_target: Option<AiApprovalTarget>,
    pub always_allow_label: Option<SharedString>,
    pub always_allow_title: Option<SharedString>,
    pub on_review_interaction: Option<Rc<dyn Fn()>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApprovalExecutionContext {
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub shell: Option<String>,
    pub reason: Option<String>,
}

const APPROVAL_CONTEXT_ARG_KEYS: &[&str] = &[
    "command",
    "cwd",
    "working_directory",
    "workdir",
    "workingDirectory",
    "sessionId",
    "shell",
    "reason",
];

fn raw_command_string(args: &Value) -> Option<String> {
    let raw = args.get("command")?;
    if let Some(s) = raw.as_str() {
        return (!s.is_empty()).then(|| s.to_owned());
    }
    if let Some(arr) = raw.as_array() {
        if !arr.is_empty() {
            let joined = arr
                .iter()
                .map(|v| match v.as_str() {
                    Some(s) => s.to_owned(),
                    None => v.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ");
            return Some(joined);
        }
    }
    None
}

fn known_shell_basename(token: &str) -> Option<&str> {
    let base = token.rsplit('/').next().unwrap_or(token);
    matches!(base, "sh" | "bash" | "zsh" | "fish" | "ash" | "dash").then_some(base)
}

fn extract_shell_from_wrapper_str(raw: &str) -> Option<String> {
    let mut parts = raw.split_whitespace();
    let first = parts.next()?;
    let flag = parts.next()?;
    if matches!(flag, "-c" | "-lc") {
        return known_shell_basename(first).map(str::to_owned);
    }
    None
}

fn extract_cli_session_flag(cmd: &str) -> Option<String> {
    if !cmd.contains("netcatty-tool-cli") {
        return None;
    }
    let idx = cmd.find("--session")?;
    let after = &cmd[idx + "--session".len()..];
    let rest = if let Some(stripped) = after.strip_prefix('=') {
        stripped
    } else if after.chars().next().is_some_and(char::is_whitespace) {
        after.trim_start()
    } else {
        return None;
    };
    if let Some(quoted) = rest.strip_prefix('"') {
        let end = quoted.find('"')?;
        let val = quoted[..end].trim();
        return (!val.is_empty()).then(|| val.to_owned());
    }
    if let Some(quoted) = rest.strip_prefix('\'') {
        let end = quoted.find('\'')?;
        let val = quoted[..end].trim();
        return (!val.is_empty()).then(|| val.to_owned());
    }
    let token = rest.split_whitespace().next()?.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

/// True when pending args carry review-relevant fields beyond the command block /
/// execution-context strip (`tool-call.tsx:167-172`).
pub fn approval_args_have_extra_context(args: &Value) -> bool {
    args.as_object().is_some_and(|map| {
        map.keys()
            .any(|k| !APPROVAL_CONTEXT_ARG_KEYS.contains(&k.as_str()))
    })
}

/// True when the reviewable display command was unwrapped from a Skills+CLI or shell
/// wrapper (`tool-call.tsx:178-187`).
pub fn approval_command_was_unwrapped(args: &Value, display_command: &str) -> bool {
    if display_command.is_empty() {
        return false;
    }
    let Some(raw) = raw_command_string(args) else {
        return false;
    };
    if raw == display_command {
        return false;
    }
    raw.contains("netcatty-tool-cli")
        || extract_shell_from_wrapper_str(&raw).is_some()
        || args
            .get("command")
            .and_then(Value::as_array)
            .is_some_and(|arr| arr.len() >= 3)
}

/// Whether the formatted `Invocation` JSON `<pre>` block should render alongside the
/// pending raw command block (`tool-call.tsx:347-352`).
pub fn should_show_approval_invocation(
    args: Option<&Value>,
    show_approval_command: bool,
    review_command: Option<&str>,
) -> bool {
    if !show_approval_command {
        return false;
    }
    let Some(args) = args else {
        return false;
    };
    if !args.as_object().is_some_and(|o| !o.is_empty()) {
        return false;
    }
    review_command.is_some_and(|cmd| approval_command_was_unwrapped(args, cmd))
        || approval_args_have_extra_context(args)
}

/// Best-effort execution context for approval review (`sessionId` / `cwd` / `shell` / `reason`)
/// ported 1:1 from `tool-call.tsx:194-239`.
pub fn extract_approval_execution_context(args: &Value) -> Option<ApprovalExecutionContext> {
    let obj = args.as_object()?;
    let trimmed_str = |key: &str| {
        obj.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };

    let mut session_id = trimmed_str("sessionId");
    let cwd = ["cwd", "working_directory", "workdir", "workingDirectory"]
        .into_iter()
        .find_map(trimmed_str);
    let mut shell = trimmed_str("shell");
    let reason = trimmed_str("reason");

    if shell.is_none() {
        if let Some(arr) = obj.get("command").and_then(Value::as_array) {
            if arr.len() >= 2 {
                if let Some(first) = arr[0].as_str() {
                    shell = known_shell_basename(first).map(str::to_owned);
                }
            }
        } else if let Some(cmd_str) = obj.get("command").and_then(Value::as_str) {
            shell = extract_shell_from_wrapper_str(cmd_str);
        }
    }

    if session_id.is_none() {
        if let Some(cmd) = raw_command_string(args) {
            session_id = extract_cli_session_flag(&cmd);
        }
    }

    if session_id.is_none() && cwd.is_none() && shell.is_none() && reason.is_none() {
        return None;
    }
    Some(ApprovalExecutionContext {
        session_id,
        cwd,
        shell,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_execution_context_from_args_shell_wrapper_and_cli_flags() {
        let args = json!({
            "command": "/bin/zsh -lc 'netcatty-tool-cli exec --session sess-42 -- ls -la'",
            "working_directory": "/srv/app",
            "reason": "Inspect deployment directory"
        });
        let ctx = extract_approval_execution_context(&args).expect("context");
        assert_eq!(ctx.session_id.as_deref(), Some("sess-42"));
        assert_eq!(ctx.cwd.as_deref(), Some("/srv/app"));
        assert_eq!(ctx.shell.as_deref(), Some("zsh"));
        assert_eq!(ctx.reason.as_deref(), Some("Inspect deployment directory"));
        assert!(approval_command_was_unwrapped(&args, "ls -la"));
        assert!(should_show_approval_invocation(Some(&args), true, Some("ls -la")));
    }

    #[test]
    fn shows_invocation_block_when_args_have_extra_review_fields() {
        let simple = json!({"command": "whoami", "sessionId": "s1"});
        assert!(!approval_args_have_extra_context(&simple));
        assert!(!should_show_approval_invocation(Some(&simple), true, Some("whoami")));

        let extra = json!({
            "command": "rm -rf /tmp/old",
            "sessionId": "s1",
            "commandActions": ["delete"]
        });
        assert!(approval_args_have_extra_context(&extra));
        assert!(should_show_approval_invocation(
            Some(&extra),
            true,
            Some("rm -rf /tmp/old")
        ));
    }

    #[test]
    fn extracts_shell_from_argv_command_array() {
        let args = json!({
            "command": ["/usr/bin/bash", "-lc", "echo hi"]
        });
        let ctx = extract_approval_execution_context(&args).expect("context");
        assert_eq!(ctx.shell.as_deref(), Some("bash"));
        assert!(approval_command_was_unwrapped(&args, "echo hi"));
    }
}
