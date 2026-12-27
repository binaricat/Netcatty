//! Read-only projections for the official saved-host and group queries.
use netcatty_domain::{
    catty_vault_tools::{group_summary, host_metadata as metadata},
    host_tree::{
        normalize_group_path, resolve_effective_host,
    },
    models::{FieldOverride, Host, SyncPayload},
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
const LIST_FIELDS: &[&str] = &[
    "id",
    "label",
    "hostname",
    "port",
    "username",
    "protocol",
    "group",
    "tags",
    "os",
    "createdAt",
    "connectScriptIds",
    "loginScriptId",
];
fn pick(value: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|&key| Some((key.to_string(), value.get(key)?.clone())))
            .collect(),
    )
}
fn normalized_group(text: &str) -> String {
    normalize_group_path(&text.replace('\\', "/"))
}
// Some connection settings contain nested credentials, including proxy and desktop
// passwords. Only the typed host fields enter this projection, and secret-bearing
// nested fields are removed before the tool result is serialized.
/// Sanitized single-host projection for agent results (`sanitizeHostForAgent`).
pub fn host_metadata(host: Host) -> Value {
    metadata(host)
}
fn group_hint(group: &str, known: BTreeSet<String>) -> String {
    if known.contains(group) {
        return format!("Group \"{group}\" exists but has no hosts.");
    }
    if let Some(matched) = known
        .iter()
        .find(|g| g.to_lowercase() == group.to_lowercase())
    {
        return format!(
            "No group \"{group}\". Did you mean \"{matched}\"? Group names are case-sensitive."
        );
    }
    if known.is_empty() {
        return format!("No group \"{group}\". The vault has no groups.");
    }
    let n = known.len();
    let names = known
        .into_iter()
        .take(20)
        .map(|g| format!("\u{22}{g}\u{22}"))
        .collect::<Vec<_>>()
        .join(", ");
    let count = if n > 20 {
        format!(" (20 of {n})")
    } else {
        String::new()
    };
    format!("No group \"{group}\". Known groups{count}: {names}.")
}
pub fn read(payload: &SyncPayload, name: &str, args: &Value) -> Value {
    let effective = |raw: &Host| {
        // The original vault query resolves saved groups/profiles only. An app-wide
        // default affects opening a connection, not this inventory description.
        let mut result = resolve_effective_host(raw, &payload.group_configs, None);
        if let Some(proxy) = result.effective_proxy {
            result
                .host
                .set_proxy_override(FieldOverride::Override(proxy));
        }
        if result.host.direct_proxy == Some(true) {
            result.host.set_proxy_override(FieldOverride::Direct);
        } else if let Some(id) = result.host.proxy_profile_id.as_ref() {
            result.host.proxy_config = raw.proxy_config.clone().or_else(|| {
                payload
                    .proxy_profiles
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| p.config.clone())
            });
        }
        result.host
    };
    match name {
        "snippets_list" | "snippets_get" | "scripts_list" | "scripts_get" => {
            super::snippets::read(&payload.snippets, name, args)
        }
        "vault_notes_list" => {
            json!({"ok":true,"notes":payload.notes.iter().map(super::notes::summary).collect::<Vec<_>>()})
        }
        "vault_notes_get" => {
            let id = args["noteId"].as_str().unwrap_or_default();
            match payload.notes.iter().find(|note| note.id == id) {
                Some(note) => super::notes::read(note, args),
                None => json!({"ok":false,"error":format!("Vault note \"{id}\" was not found.")}),
            }
        }
        "host_get" | "host_notes_get" => {
            let id = args["hostId"].as_str().unwrap_or_default();
            let Some(host) = payload.hosts.iter().find(|h| h.id == id) else {
                return json!({"ok":false,"error":format!("Host \"{id}\" was not found.")});
            };
            if name == "host_notes_get" {
                json!({"ok":true,"hostId":id,"notes":host.notes.as_deref().unwrap_or_default()})
            } else {
                json!({"ok":true,"host":metadata(effective(host))})
            }
        }
        "vault_identities_list" => {
            let identities=payload.identities.iter().map(|r|{
                let mut item=json!({"id":r.id,"label":r.label,"username":r.username,"authMethod":r.auth_method});
                if let Some(key)=r.key_id.as_ref(){item["keyId"]=json!(key)}
                item
            }).collect::<Vec<_>>();
            json!({"ok":true,"identities":identities})
        }
        "vault_proxy_profiles_list" => {
            let profiles=payload.proxy_profiles.iter().map(|p|json!({"id":p.id,"label":p.label,"type":p.config.kind,"host":p.config.host,"port":p.config.port})).collect::<Vec<_>>();
            json!({"ok":true,"proxyProfiles":profiles})
        }
        "vault_groups_list" => {
            let groups = payload
                .custom_groups
                .iter()
                .map(|path| {
                    let mut row = json!({"path":path});
                    if let Some(config) = payload.group_configs.iter().find(|g| g.path == *path) {
                        row["defaults"] = group_summary(config);
                    }
                    row
                })
                .collect::<Vec<_>>();
            json!({"ok":true,"groups":groups})
        }
        "vault_hosts_list" => {
            let group = normalized_group(args["group"].as_str().unwrap_or_default());
            let query = args["query"].as_str().unwrap_or_default().to_lowercase();
            let terms = query.split_whitespace().collect::<Vec<_>>();
            let mut found = vec![];
            let mut known = BTreeSet::new();
            let mut group_has_hosts = false;
            let add = |known: &mut BTreeSet<String>, group: &str| {
                let mut parent = String::new();
                for part in normalized_group(group).split('/').filter(|p| !p.is_empty()) {
                    if !parent.is_empty() {
                        parent.push('/')
                    }
                    parent.push_str(part);
                    known.insert(parent.clone());
                }
            };
            for saved in &payload.custom_groups {
                add(&mut known, saved)
            }
            for raw in &payload.hosts {
                let host = effective(raw);
                let current = host.group.as_deref().unwrap_or_default();
                add(&mut known, current);
                let path = normalized_group(current);
                if !group.is_empty() && path != group && !path.starts_with(&format!("{group}/")) {
                    continue;
                }
                group_has_hosts = true;
                let text = std::iter::once(&host.label)
                    .chain([&host.hostname, &host.username])
                    .chain(host.tags.iter())
                    .map(|s| s.to_lowercase())
                    .collect::<Vec<_>>()
                    .join("\n");
                if terms.iter().all(|term| text.contains(term)) {
                    found.push(pick(&metadata(host), LIST_FIELDS));
                }
            }
            let mut response = json!({"ok":true,"hosts":found});
            if !group.is_empty() && !group_has_hosts {
                response["note"] = Value::String(group_hint(&group, known));
            }
            response
        }
        _ => json!({"ok":false,"error":"Unknown vault query."}),
    }
}
