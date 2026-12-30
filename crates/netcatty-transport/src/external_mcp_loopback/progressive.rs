//! Progressive MCP toolset registry (1:1 port of `electron/mcp/progressiveMcpTools.cjs`)
//! backed by `ai_catalog/globalAgentToolSpecs.json` and `ai_catalog/cattyToolSpecs.json`.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde_json::{json, Value};

pub const LOADER_TOOL_NAME: &str = "load_netcatty_tools";

pub const CORE_MCP_TOOL_NAMES: &[&str] = &[
    "get_environment",
    "session_close",
    "terminal_execute",
    "terminal_start",
    "terminal_poll",
    "terminal_stop",
    "sftp_list",
    "sftp_read_file",
    "sftp_write_file",
    "sftp_download",
    "sftp_upload",
    "vault_hosts_list",
    "host_open",
    "terminal_read_context",
];

pub const TOOLSET_NAMES: &[&str] = &[
    "terminal_bulk",
    "sessions",
    "attachments",
    "remote_desktop",
    "sftp_advanced",
    "vault_hosts",
    "vault_notes",
    "snippets",
    "scripts",
    "portforward",
];

pub fn toolset_members(toolset: &str) -> Option<&'static [&'static str]> {
    match toolset {
        "terminal_bulk" => Some(&[
            "terminal_execute_bulk",
            "terminal_start_bulk",
            "terminal_poll_bulk",
            "terminal_stop_bulk",
        ]),
        "sessions" => Some(&["session_reconnect", "session_recover"]),
        "attachments" => Some(&["list_attachments", "read_attachment"]),
        "remote_desktop" => Some(&["remote_desktop_read_screen"]),
        "sftp_advanced" => Some(&[
            "sftp_stat",
            "sftp_home",
            "sftp_mkdir",
            "sftp_delete",
            "sftp_rename",
            "sftp_chmod",
        ]),
        "vault_hosts" => Some(&[
            "host_get",
            "vault_hosts_create",
            "vault_hosts_update",
            "vault_hosts_delete",
            "vault_hosts_import",
            "host_notes_get",
            "host_notes_set",
            "vault_identities_list",
            "vault_proxy_profiles_list",
            "vault_groups_list",
            "vault_groups_create",
            "vault_groups_update",
            "vault_groups_delete",
        ]),
        "vault_notes" => Some(&[
            "vault_notes_list",
            "vault_notes_get",
            "vault_notes_create",
            "vault_notes_update",
            "vault_notes_delete",
            "vault_notes_import",
        ]),
        "snippets" => Some(&[
            "snippets_list",
            "snippets_get",
            "snippets_run",
            "snippets_create",
            "snippets_update",
            "snippets_delete",
        ]),
        "scripts" => Some(&[
            "scripts_list",
            "scripts_get",
            "scripts_create",
            "scripts_update",
            "scripts_delete",
            "scripts_run",
            "scripts_reference",
            "scripts_runs_list",
            "scripts_run_stop",
            "scripts_run_pause",
            "scripts_run_resume",
            "scripts_targets_set",
            "host_connect_scripts_list",
            "host_connect_scripts_set",
        ]),
        "portforward" => Some(&[
            "portforward_rules_list",
            "portforward_tunnels_list",
            "portforward_rules_create",
            "portforward_rules_update",
            "portforward_rules_duplicate",
            "portforward_rules_delete",
            "portforward_start",
            "portforward_stop",
        ]),
        _ => None,
    }
}

pub fn initial_loaded_tools() -> HashSet<String> {
    CORE_MCP_TOOL_NAMES.iter().map(|s| (*s).to_string()).collect()
}

pub fn is_write_tool(name: &str) -> bool {
    matches!(
        name,
        "terminal_execute"
            | "host_open"
            | "terminal_stop"
            | "terminal_stop_bulk"
            | "portforward_stop"
            | "terminal_start"
            | "terminal_execute_bulk"
            | "terminal_start_bulk"
            | "sftp_write_file"
            | "sftp_download"
            | "sftp_upload"
            | "sftp_mkdir"
            | "sftp_delete"
            | "sftp_rename"
            | "sftp_chmod"
            | "host_notes_set"
            | "vault_hosts_create"
            | "vault_hosts_update"
            | "vault_hosts_delete"
            | "vault_hosts_import"
            | "vault_groups_create"
            | "vault_groups_update"
            | "vault_groups_delete"
            | "vault_notes_create"
            | "vault_notes_update"
            | "vault_notes_delete"
            | "vault_notes_import"
            | "snippets_run"
            | "snippets_create"
            | "snippets_update"
            | "snippets_delete"
            | "scripts_create"
            | "scripts_update"
            | "scripts_delete"
            | "scripts_run"
            | "scripts_run_stop"
            | "scripts_run_pause"
            | "scripts_run_resume"
            | "scripts_targets_set"
            | "host_connect_scripts_set"
            | "portforward_rules_create"
            | "portforward_rules_update"
            | "portforward_rules_duplicate"
            | "portforward_rules_delete"
            | "portforward_start"
            | "session_close"
            | "session_reconnect"
            | "session_recover"
            | "remote_desktop_act"
    )
}

pub fn requires_fresh_approval(name: &str) -> bool {
    matches!(
        name,
        "terminal_execute_bulk" | "terminal_start_bulk" | "remote_desktop_act"
    )
}

fn catalog_specs() -> &'static HashMap<String, Value> {
    static CATALOG: OnceLock<HashMap<String, Value>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut map = HashMap::new();
        for raw in [
            include_str!("../ai_catalog/globalAgentToolSpecs.json"),
            include_str!("../ai_catalog/cattyToolSpecs.json"),
        ] {
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) {
                for item in items {
                    let Some(name) = item.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let description = item
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let input_schema = item
                        .get("inputSchema")
                        .or_else(|| item.get("parameters"))
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
                    map.entry(name.to_string()).or_insert_with(|| {
                        json!({
                            "name": name,
                            "description": description,
                            "inputSchema": input_schema,
                        })
                    });
                }
            }
        }
        map
    })
}

pub fn load_netcatty_tools_spec() -> Value {
    let mut allowed: Vec<&str> = TOOLSET_NAMES.to_vec();
    allowed.push("all");
    json!({
        "name": LOADER_TOOL_NAME,
        "description": "Load additional Netcatty MCP toolsets on demand for this session.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "toolset": {
                    "type": "string",
                    "enum": allowed,
                    "description": "Toolset name to load into this MCP session."
                }
            },
            "required": ["toolset"]
        }
    })
}

pub fn tools_for_session(loaded: &HashSet<String>) -> Vec<Value> {
    let catalog = catalog_specs();
    let mut out = Vec::with_capacity(loaded.len() + 1);
    out.push(load_netcatty_tools_spec());
    let mut names: Vec<&String> = loaded.iter().collect();
    names.sort();
    for name in names {
        if let Some(spec) = catalog.get(name) {
            out.push(spec.clone());
        } else {
            out.push(json!({
                "name": name,
                "description": format!("Netcatty tool {name}"),
                "inputSchema": {"type": "object", "properties": {}},
            }));
        }
    }
    out
}

pub fn apply_load_toolset(loaded: &mut HashSet<String>, toolset: &str) -> Result<Value, String> {
    let mut added = Vec::new();
    if toolset == "all" {
        for &ts in TOOLSET_NAMES {
            if let Some(members) = toolset_members(ts) {
                for &m in members {
                    if loaded.insert(m.to_string()) {
                        added.push(m);
                    }
                }
            }
        }
    } else if let Some(members) = toolset_members(toolset) {
        for &m in members {
            if loaded.insert(m.to_string()) {
                added.push(m);
            }
        }
    } else {
        return Err(format!("Unknown toolset '{toolset}'"));
    }
    Ok(json!({
        "toolset": toolset,
        "loaded": added,
        "totalLoadedTools": loaded.len(),
    }))
}
