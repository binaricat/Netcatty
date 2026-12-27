//! `portforward_start` / `portforward_stop` (`portforward.start`, `portforward.stop`).
//!
//! Ported from `infrastructure/ai/vaultAgentBridgeClient.ts` (`portforward.start`,
//! `portforward.stop`) and `domain/portForwardingAgentOps.ts`
//! (`validatePortForwardingHost`). Tunnel start/stop reuses the existing saved-forward
//! runtime; only the agent-facing validation and reply shape live here.

pub(super) mod rules;

use gpui_kit::Context;
use serde_json::{Value, json};

use crate::shell::port_forward::ForwardStart;

use super::super::NetcattyShell;

/// Official `validatePortForwardingHost` plus the rule lookup and host binding checks
/// (`vaultAgentBridgeClient.ts:1647-1676`, `portForwardingAgentOps.ts:35-47`).
pub(super) fn validate_start(shell: &NetcattyShell, rule_id: &str) -> Result<(), String> {
    let state = &shell.vault_subpages.port_forwarding;
    let Some(rule) = state.rules.iter().find(|rule| rule.id == rule_id) else {
        return Err(format!("Port forwarding rule \"{rule_id}\" was not found."));
    };
    let Some(host_id) = rule.host_id.as_deref() else {
        return Err("Rule has no associated host.".to_string());
    };
    let Some(host) = shell.host_by_id(host_id) else {
        return Err(format!("Host \"{host_id}\" was not found."));
    };
    if host.protocol.as_str() != "ssh" {
        return Err(format!("Host \"{host_id}\" does not support port forwarding."));
    }
    Ok(())
}

pub(super) fn start(
    shell: &mut NetcattyShell,
    rule_id: &str,
    cx: &mut Context<NetcattyShell>,
) -> Result<
    (
        tokio::sync::oneshot::Receiver<
            Result<netcatty_transport::types::PortForwardRuntimeState, netcatty_transport::types::TransportError>,
        >,
        String,
    ),
    String,
> {
    validate_start(shell, rule_id)?;
    match shell.begin_forward(rule_id, cx) {
        ForwardStart::Pending(ready) => Ok((ready, rule_id.to_owned())),
        ForwardStart::Skipped => Err(format!(
            "Port forwarding rule \"{rule_id}\" is already running or stopping."
        )),
        ForwardStart::Failed => {
            let error = shell
                .vault_subpages
                .port_forwarding
                .live
                .get(rule_id)
                .and_then(|state| state.error.clone())
                .unwrap_or_else(|| "Failed to start port forwarding tunnel.".to_string());
            Err(error)
        }
    }
}

pub(super) fn stop(
    shell: &mut NetcattyShell,
    rule_id: &str,
    cx: &mut Context<NetcattyShell>,
) -> impl std::future::Future<Output = Result<(), String>> {
    let wait = shell
        .saved_forwards
        .update(cx, |runtime, cx| runtime.stop(rule_id, cx));
    async move { wait.await }
}

pub(super) fn start_reply(rule_id: &str, result: Result<(), String>) -> Value {
    match result {
        Ok(()) => json!({"ok": true, "ruleId": rule_id}),
        Err(error) => json!({
            "ok": false,
            "error": if error.trim().is_empty() {
                "Failed to start port forwarding tunnel.".to_string()
            } else {
                error
            },
        }),
    }
}

pub(super) fn stop_reply(rule_id: &str, result: Result<(), String>) -> Value {
    match result {
        Ok(()) => json!({"ok": true, "ruleId": rule_id}),
        Err(error) => json!({
            "ok": false,
            "error": if error.trim().is_empty() {
                "Failed to stop port forwarding tunnel.".to_string()
            } else {
                error
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_follow_the_official_start_and_stop_shapes() {
        assert_eq!(
            start_reply("rule-1", Ok(())),
            json!({"ok": true, "ruleId": "rule-1"})
        );
        assert_eq!(
            stop_reply("rule-1", Ok(())),
            json!({"ok": true, "ruleId": "rule-1"})
        );
        assert_eq!(
            start_reply("rule-1", Err("boom".into()))["error"],
            json!("boom")
        );
        assert_eq!(
            start_reply("rule-1", Err(String::new()))["error"],
            json!("Failed to start port forwarding tunnel.")
        );
        assert_eq!(
            stop_reply("rule-1", Err("  ".into()))["error"],
            json!("Failed to stop port forwarding tunnel.")
        );
    }
}
