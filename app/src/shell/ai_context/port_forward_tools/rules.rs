//! Saved rule tools share the application tunnel service with the forwarding page.
use super::super::{ReadRequest, SFTP_TAB_ID, VAULT_TAB_ID, external_scope};
use super::NetcattyShell;
use crate::chrome::vault::port_forwarding::PortForwardAction;
use gpui_kit::{Context, Task};
use netcatty_domain::catty_vault_tools::{apply_catalog_tool, forward_connection_changed};
use netcatty_transport::types::PortForwardStatus;
use serde_json::{Value, json};

type Stop = futures::future::Shared<Task<Result<(), String>>>;

/// Re-enter after Stop to validate the current workspace, host and rule again.
/// No mutable snapshot crosses the asynchronous boundary.
pub(in crate::shell::ai_context) fn apply(
    shell: &mut NetcattyShell,
    request: &ReadRequest,
    stopped: bool,
    cx: &mut Context<NetcattyShell>,
) -> Result<Value, Stop> {
    let workspace = request.workspace.as_str();
    if shell.app_locked
        || !(matches!(workspace, VAULT_TAB_ID | SFTP_TAB_ID)
            || external_scope::live(workspace)
            || shell.tabs.iter().any(|tab| tab.id == workspace))
    {
        return Ok(json!({"ok":false,"error":"The originating chat is unavailable."}));
    }
    let Some(vault) = shell.vault_runtime.as_mut() else {
        return Ok(json!({"ok":false,"error":"Vault is unavailable."}));
    };
    let name = request.name.as_str();
    let mut payload = vault.payload().clone();
    let Some(mut reply) = apply_catalog_tool(&mut payload, name, &request.arguments) else {
        return Ok(json!({"ok":false,"error":"Unknown port forwarding tool."}));
    };
    if reply["ok"] != true {
        return Ok(reply);
    }
    let state = &mut shell.vault_subpages.port_forwarding;
    let service = shell.saved_forwards.read(cx).service.clone();
    let overlay = |row: &mut Value| {
        let Some(id) = row["id"].as_str() else { return };
        if let Some(live) = service
            .rule_state(id)
            .or_else(|| state.live.get(id).cloned())
        {
            row["status"] = json!(live.status);
            if let Some(error) = live.error {
                row["error"] = json!(error);
            } else if let Some(fields) = row.as_object_mut() {
                fields.remove("error");
            }
        }
    };
    if name == "portforward_rules_list" {
        if let Some(rows) = reply["rules"].as_array_mut() {
            rows.iter_mut().for_each(overlay);
        }
        return Ok(reply);
    }
    let deleting = name == "portforward_rules_delete";
    let id = if deleting {
        &reply["ruleId"]
    } else {
        &reply["rule"]["id"]
    };
    let id = id.as_str().unwrap_or_default().to_owned();
    let before = vault
        .payload()
        .port_forwarding_rules
        .iter()
        .find(|r| r.id == id);
    let after = payload.port_forwarding_rules.iter().find(|r| r.id == id);
    let changed = deleting
        || before
            .zip(after)
            .is_some_and(|(a, b)| forward_connection_changed(a, b));
    if changed {
        let runtime = shell.saved_forwards.read(cx);
        if runtime.is_stopping(&id)
            || state.stoppable(&id)
            || service.rule_state(&id).is_some_and(|r| {
                matches!(
                    r.status,
                    PortForwardStatus::Active
                        | PortForwardStatus::Connecting
                        | PortForwardStatus::Reconnecting
                )
            })
        {
            if stopped {
                return Ok(
                    json!({"ok":false,"error":"The tunnel restarted while the rule was being edited."}),
                );
            }
            return Err(shell
                .saved_forwards
                .update(cx, |runtime, cx| runtime.stop(&id, cx)));
        }
    } else if before.is_some() {
        overlay(&mut reply["rule"]);
    }
    let reconnect = after.map(|r| r.auto_reconnect.or(r.auto_start).unwrap_or(false));
    if let Err(error) = vault.save_agent_forwards(payload.port_forwarding_rules) {
        return Ok(json!({"ok":false,"error":error.to_string()}));
    }
    if deleting {
        state.apply(PortForwardAction::Delete(id.clone()));
    } else if changed {
        state.live.remove(&id);
    }
    if let Some(enabled) = reconnect {
        service.set_auto_reconnect(&id, enabled);
    }
    let fresh = vault.to_ui_subpages().port_forwarding;
    state.rules = fresh.rules;
    state.rule_auto_reconnect = fresh.rule_auto_reconnect;
    for rule in &mut state.rules {
        rule.active = state
            .live
            .get(&rule.id)
            .is_some_and(|r| r.status == PortForwardStatus::Active);
    }
    shell.refresh_forward_hosts();
    cx.notify();
    Ok(reply)
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn catty_forward_rules_reach_the_live_list_and_reopened_vault() {
    use crate::shell::ui_test_support::{offline_window, wait};
    use netcatty_domain::models::Host;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts.push(Host {
                id: "ssh".into(),
                label: "Demo".into(),
                hostname: "demo.invalid".into(),
                ..Default::default()
            });
            vault.replace_payload(payload).unwrap();
        })
    });
    let mut call = |name: &str, args: Value| {
        let rx = ui.read(|cx| shell.read(cx).catalog_tool_request(name, args));
        wait(&mut ui, name, |_| !rx.is_empty());
        rx.try_recv().unwrap()
    };
    let create = call(
        "portforward_rules_create",
        json!({"type":"dynamic","hostId":"ssh","localPort":1080}),
    );
    assert_eq!(create["ok"], true, "{create}");
    let id = &create["rule"]["id"];
    assert_eq!(
        call(
            "portforward_rules_update",
            json!({"ruleId":id,"localPort":65536})
        )["ok"],
        false
    );
    let edit = call(
        "portforward_rules_update",
        json!({"ruleId":id,"type":"local","remoteHost":"localhost","remotePort":80,"autoReconnect":true}),
    );
    assert_eq!(edit["rule"]["localPort"], 1080, "{edit}");
    let copy = call("portforward_rules_duplicate", json!({"ruleId":id}));
    assert_eq!(copy["rule"]["label"], "dynamic 1080 (Copy)", "{copy}");
    assert_eq!(
        call("portforward_rules_list", json!({}))["rules"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        call("portforward_rules_delete", json!({"ruleId":id}))["ok"],
        true
    );
    ui.read(|cx| {
        let s = shell.read(cx);
        let state = &s.vault_subpages.port_forwarding;
        assert_eq!(state.rules.len(), 1);
        let row = &state.rules[0];
        assert_eq!(row.id, copy["rule"]["id"]);
        assert_eq!(row.remote_target.as_deref(), Some("localhost:80"));
        assert_eq!(state.rule_auto_reconnect[&row.id], true);
        let disk = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let saved = &disk.payload().port_forwarding_rules;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, row.id);
        assert_eq!(saved[0].order, Some(2000));
    });
}
