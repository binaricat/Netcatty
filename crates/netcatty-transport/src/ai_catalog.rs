//! Official AI capability tool catalog (`cattyToolSpecs.json`, `globalAgentToolSpecs.json`,
//! `toolNameIndex.json`) and catalog-to-`AiToolDefinition` projection (`06c-077`, `06c-078`,
//! `06c-079`, `06c-080`).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::types::AiToolSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Sidebar,
    Global,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityToolPolicy {
    #[serde(default)]
    pub write: bool,
    #[serde(default)]
    pub sensitive_read: bool,
    #[serde(default)]
    pub long_running: bool,
    #[serde(default)]
    pub requires_chat_session: bool,
    #[serde(default)]
    pub bypasses_observer_block: bool,
    #[serde(default)]
    pub bypasses_approval: bool,
    #[serde(default)]
    pub bypasses_chat_cancel: bool,
    #[serde(default)]
    pub requires_fresh_approval: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogToolSpec {
    pub capability_id: String,
    pub tool_name: String,
    #[serde(default)]
    pub rpc_method: Option<String>,
    #[serde(default)]
    pub local_execution: bool,
    pub description: String,
    #[serde(default)]
    pub input_shape: Map<String, Value>,
    #[serde(default)]
    pub policy: CapabilityToolPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolNameIndex {
    pub global_by_capability_id: HashMap<String, String>,
    pub sidebar_by_rpc_method: HashMap<String, String>,
    pub sidebar_tool_name_to_capability: HashMap<String, String>,
    pub sidebar_rpc_method_to_capability: HashMap<String, String>,
    #[serde(default)]
    pub fresh_approval_only_capabilities: Vec<String>,
    #[serde(default)]
    pub grantable_capability_ids: Vec<String>,
}

static SIDEBAR_SPECS: LazyLock<Vec<CatalogToolSpec>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("ai_catalog/cattyToolSpecs.json"))
        .expect("cattyToolSpecs.json must be valid JSON")
});

static GLOBAL_SPECS: LazyLock<Vec<CatalogToolSpec>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("ai_catalog/globalAgentToolSpecs.json"))
        .expect("globalAgentToolSpecs.json must be valid JSON")
});

static TOOL_NAME_INDEX: LazyLock<ToolNameIndex> = LazyLock::new(|| {
    serde_json::from_str(include_str!("ai_catalog/toolNameIndex.json"))
        .expect("toolNameIndex.json must be valid JSON")
});

static SIDEBAR_BY_NAME: LazyLock<HashMap<&'static str, &'static CatalogToolSpec>> =
    LazyLock::new(|| {
        SIDEBAR_SPECS
            .iter()
            .map(|spec| (spec.tool_name.as_str(), spec))
            .collect()
    });

pub fn sidebar_tool_specs() -> &'static [CatalogToolSpec] {
    SIDEBAR_SPECS.as_slice()
}

pub fn global_agent_tool_specs() -> &'static [CatalogToolSpec] {
    GLOBAL_SPECS.as_slice()
}

pub fn tool_name_index() -> &'static ToolNameIndex {
    &TOOL_NAME_INDEX
}

pub fn specs_for_agent_kind(kind: AgentKind) -> &'static [CatalogToolSpec] {
    match kind {
        AgentKind::Sidebar => sidebar_tool_specs(),
        AgentKind::Global => global_agent_tool_specs(),
    }
}

pub fn sidebar_spec_by_tool_name(tool_name: &str) -> Option<&'static CatalogToolSpec> {
    SIDEBAR_BY_NAME.get(tool_name).copied()
}

/// Convert a single official `inputShape` field descriptor into JSON Schema.
fn input_field_to_json_schema(field: &Value) -> Value {
    let Some(obj) = field.as_object() else {
        return json!({ "type": "string" });
    };
    let mut schema = Map::new();
    match obj.get("type").and_then(Value::as_str).unwrap_or("string") {
        "string" => {
            schema.insert("type".into(), json!("string"));
        }
        "number" => {
            schema.insert("type".into(), json!("number"));
        }
        "integer" => {
            schema.insert("type".into(), json!("integer"));
        }
        "boolean" => {
            schema.insert("type".into(), json!("boolean"));
        }
        "enum" => {
            schema.insert("type".into(), json!("string"));
            if let Some(vals) = obj.get("values").and_then(Value::as_array) {
                schema.insert("enum".into(), Value::Array(vals.clone()));
            }
        }
        "array" => {
            schema.insert("type".into(), json!("array"));
            if let Some(items) = obj.get("items") {
                schema.insert("items".into(), input_field_to_json_schema(items));
            }
        }
        "record" | "object" => {
            schema.insert("type".into(), json!("object"));
            if let Some(props) = obj.get("properties").and_then(Value::as_object) {
                let mut out_props = Map::new();
                for (k, v) in props {
                    out_props.insert(k.clone(), input_field_to_json_schema(v));
                }
                schema.insert("properties".into(), Value::Object(out_props));
            }
        }
        "any" | "unknown" => {}
        other => {
            schema.insert("type".into(), json!(other));
        }
    }
    if let Some(desc) = obj.get("description").and_then(Value::as_str) {
        schema.insert("description".into(), json!(desc));
    }
    Value::Object(schema)
}

/// Convert a catalog spec's `inputShape` into a standard JSON Schema `object` descriptor.
pub fn catalog_input_shape_to_json_schema(input_shape: &Map<String, Value>) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for (name, field) in input_shape {
        let is_optional = field
            .as_object()
            .and_then(|o| o.get("optional"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !is_optional {
            required.push(Value::String(name.clone()));
        }
        properties.insert(name.clone(), input_field_to_json_schema(field));
    }
    let mut root = Map::new();
    root.insert("type".into(), json!("object"));
    root.insert("properties".into(), Value::Object(properties));
    if !required.is_empty() {
        root.insert("required".into(), Value::Array(required));
    }
    Value::Object(root)
}

#[derive(Debug, Clone, Default)]
pub struct CatalogFilterOptions {
    pub agent_kind: Option<AgentKind>,
    pub allowed_capability_ids: Option<HashSet<String>>,
    pub web_search_configured: bool,
    pub has_remote_desktop_session: bool,
}

/// Port of `createCattyToolsFromCatalog` filtering rules (`capabilityTools.ts:1465-1532`):
/// - selects sidebar (77) vs global (72) specs,
/// - filters by `allowed_capability_ids` when supplied,
/// - omits `harness.web.search` when web search is not configured,
/// - omits `harness.remote_desktop.read_screen` / `harness.remote_desktop.act` when no
///   VNC/RDP session is in scope to preserve SSH prompt-cache stability.
pub fn filter_catalog_tool_specs(options: &CatalogFilterOptions) -> Vec<&'static CatalogToolSpec> {
    let kind = options.agent_kind.unwrap_or(AgentKind::Sidebar);
    specs_for_agent_kind(kind)
        .iter()
        .filter(|spec| {
            if let Some(allowed) = &options.allowed_capability_ids {
                if !allowed.contains(&spec.capability_id) {
                    return false;
                }
            }
            if spec.capability_id == "harness.web.search" && !options.web_search_configured {
                return false;
            }
            if (spec.capability_id == "harness.remote_desktop.read_screen"
                || spec.capability_id == "harness.remote_desktop.act")
                && !options.has_remote_desktop_session
            {
                return false;
            }
            true
        })
        .collect()
}

pub fn build_catty_tool_definitions_from_catalog(
    options: &CatalogFilterOptions,
) -> Vec<AiToolSpec> {
    filter_catalog_tool_specs(options)
        .into_iter()
        .map(|spec| AiToolSpec {
            name: spec.tool_name.clone(),
            description: spec.description.clone(),
            parameters_schema: catalog_input_shape_to_json_schema(&spec.input_shape),
            is_write_tool: spec.policy.write,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_tables_match_official_counts_and_index_structure() {
        assert_eq!(sidebar_tool_specs().len(), 77);
        assert_eq!(global_agent_tool_specs().len(), 72);
        let index = tool_name_index();
        assert_eq!(index.global_by_capability_id.len(), 72);
        assert_eq!(index.sidebar_by_rpc_method.len(), 71);
        assert_eq!(index.sidebar_tool_name_to_capability.len(), 77);
        assert_eq!(index.sidebar_rpc_method_to_capability.len(), 71);
        assert_eq!(index.grantable_capability_ids.len(), 43);
        assert!(sidebar_spec_by_tool_name("terminal_stop").unwrap().policy.bypasses_observer_block);
        assert!(sidebar_spec_by_tool_name("session_close").unwrap().policy.bypasses_observer_block);
        assert!(!sidebar_spec_by_tool_name("terminal_execute").unwrap().policy.bypasses_observer_block);
    }

    #[test]
    fn catalog_filtering_omits_unconfigured_search_and_remote_desktop_without_gui_sessions() {
        let ssh_only = build_catty_tool_definitions_from_catalog(&CatalogFilterOptions {
            agent_kind: Some(AgentKind::Sidebar),
            allowed_capability_ids: None,
            web_search_configured: false,
            has_remote_desktop_session: false,
        });
        assert_eq!(ssh_only.len(), 74); // 77 - web_search - 2 remote_desktop tools
        assert!(!ssh_only.iter().any(|t| t.name == "web_search"));
        assert!(!ssh_only.iter().any(|t| t.name == "remote_desktop_read_screen"));
        assert!(!ssh_only.iter().any(|t| t.name == "remote_desktop_act"));

        let with_all = build_catty_tool_definitions_from_catalog(&CatalogFilterOptions {
            agent_kind: Some(AgentKind::Sidebar),
            allowed_capability_ids: None,
            web_search_configured: true,
            has_remote_desktop_session: true,
        });
        assert_eq!(with_all.len(), 77);
        assert!(with_all.iter().any(|t| t.name == "web_search"));
        assert!(with_all.iter().any(|t| t.name == "remote_desktop_act" && t.is_write_tool));

        let global_specs = build_catty_tool_definitions_from_catalog(&CatalogFilterOptions {
            agent_kind: Some(AgentKind::Global),
            allowed_capability_ids: None,
            web_search_configured: true,
            has_remote_desktop_session: true,
        });
        assert!(global_specs.iter().any(|t| t.name == "host_open"));
        assert!(!global_specs.iter().any(|t| t.name == "tool_output_read"));
    }
}
