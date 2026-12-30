//! Vault mutations for the remaining Catty catalog tools.

use serde_json::{json, Value};

use crate::host_connect_scripts::{self, resolve_connect_scripts_for_host};
use crate::models::{
    GroupConfig, Host, Note, PortForwardRule, PortForwardStatus, PortForwardType, ScriptTrigger,
    Snippet, SnippetKind, SyncPayload,
};

mod forwarding;
mod groups;
pub mod hosts;
mod projection;
pub use projection::{group_summary, host_metadata, sanitize};
mod notes;
mod snippets;
pub use snippets::snippet_summary;
pub use forwarding::forward_connection_changed;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_f64() => n.as_f64().unwrap().to_string(),
        Value::Object(_) => "[object Object]".to_owned(),
        Value::Array(a) => a
            .iter()
            .map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    text(item)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        _ => v.to_string(),
    }
}

fn str_field<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// The read-only reference never enters the vault mutation pipeline.
pub fn script_reference() -> Value {
    json!({"ok":true, "reference":include_str!("catty_vault_tools/script_reference.md").trim_end()})
}

pub fn apply_catalog_tool(payload: &mut SyncPayload, name: &str, args: &Value) -> Option<Value> {
    let result = match name {
        "vault_notes_create" => notes::create(payload, args),
        "vault_notes_update" => notes::update(payload, args),
        "vault_notes_delete" => notes::delete(payload, args),
        "vault_groups_create" | "vault_groups_update" | "vault_groups_delete" => groups::apply(payload, name, args),
        "snippets_create" | "scripts_create" | "snippets_update" | "scripts_update"
        | "snippets_delete" | "scripts_delete" | "scripts_targets_set" => snippets::mutate(payload, name, args),
        "host_connect_scripts_list" | "host_connect_scripts_set" => snippets::queue(payload, name, args),
        "portforward_rules_list" => Ok(forwarding::list(payload)),
        "portforward_rules_create" => forwarding::create(payload, args),
        "portforward_rules_update" => forwarding::update(payload, args),
        "portforward_rules_duplicate" => forwarding::duplicate(payload, args),
        "portforward_rules_delete" => forwarding::delete(payload, args),
        "scripts_reference" => Ok(script_reference()),
        _ => return None,
    };
    Some(match result {
        Ok(value) => value,
        Err(error) => json!({"ok": false, "error": error}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_creates_host_note_script_forward_and_connect_queue_without_secrets() {
        let mut payload = SyncPayload::default();
        let created = hosts::apply(&mut payload, "vault_hosts_create",
            &json!({"hosts":[{"label":"web","hostname":"10.0.0.8","password":"secret"}]}),
        ).unwrap().reply;
        assert!(!created.to_string().contains("secret"));
        let host_id = created["previewHosts"][0]["id"].as_str().unwrap().to_string();
        hosts::apply(&mut payload, "host_notes_set", &json!({"hostId": host_id, "notes": "rack 4"})).unwrap();
        assert_eq!(payload.hosts[0].notes.as_deref(), Some("rack 4"));
        let script = apply_catalog_tool(
            &mut payload,
            "scripts_create",
            &json!({"label":"hello","command":"nct.log('x')"}),
        )
        .unwrap();
        let script_id = script["script"]["id"].as_str().unwrap();
        payload.snippets[0].trigger = Some(ScriptTrigger::OnConnect);
        apply_catalog_tool(
            &mut payload,
            "host_connect_scripts_set",
            &json!({"hostId": host_id, "scriptIds": [script_id]}),
        )
        .unwrap();
        let listed = apply_catalog_tool(&mut payload, "host_connect_scripts_list", &json!({"hostId": host_id})).unwrap();
        assert_eq!(listed["resolvedScripts"][0]["id"], script_id);
        let rule = apply_catalog_tool(
            &mut payload,
            "portforward_rules_create",
            &json!({"type":"local","label":"db","localPort":15432,"remoteHost":"127.0.0.1","remotePort":5432,"hostId": host_id}),
        )
        .unwrap();
        let rule_id = rule["rule"]["id"].as_str().unwrap();
        apply_catalog_tool(&mut payload, "portforward_rules_duplicate", &json!({"ruleId": rule_id})).unwrap();
        assert_eq!(payload.port_forwarding_rules.len(), 2);
        apply_catalog_tool(&mut payload, "vault_notes_create", &json!({"title":"Runbook","content":"steps"})).unwrap();
        assert_eq!(payload.notes.len(), 1);
    }
}
