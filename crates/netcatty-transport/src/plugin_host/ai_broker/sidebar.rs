//! Contextual AI sidebar tool & context registry for `ai.sidebar-tools`.
//! Mirrors Electron `electron/plugins/pluginAiSidebarService.cjs`.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest;
use serde_json::{Value as Json, json};

const MAX_TOOLS_PER_PLUGIN: usize = 16;
const MAX_SCHEMA_JSON_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone)]
pub struct PluginAiToolSpec {
    /// A handler replacement invalidates even an identical public declaration.
    /// Host-only, never persisted or exposed to plugin or model.
    pub registration: uuid::Uuid,
    pub plugin_id: String,
    pub plugin_name: String,
    pub name: String,
    pub qualified_name: String,
    pub description: String,
    pub input_schema: Json,
    pub risk: String,
    pub view_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PluginAiSuggestedPrompt {
    pub label: String,
    pub prompt: String,
}

#[derive(Debug, Clone)]
pub struct PluginAiViewContext {
    pub plugin_id: String,
    pub plugin_name: String,
    pub view_id: String,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub summary: Option<String>,
    pub suggested_prompts: Vec<PluginAiSuggestedPrompt>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Default)]
pub struct PluginAiSidebarSnapshot {
    pub contexts: Vec<PluginAiViewContext>,
    pub tools: Vec<PluginAiToolSpec>,
}

struct ToolBucket {
    plugin_id: String,
    runtime_id: u64,
    tools: Vec<PluginAiToolSpec>,
}

struct ContextEntry {
    plugin_id: String,
    runtime_id: u64,
    context: PluginAiViewContext,
}

#[derive(Default)]
pub struct AiSidebarRegistry {
    tool_buckets: HashMap<(String, String), ToolBucket>,
    contexts: HashMap<(String, String), ContextEntry>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn build_qualified_tool_name(plugin_id: &str, tool_name: &str) -> String {
    let hash = digest::digest(&digest::SHA256, plugin_id.as_bytes());
    let hex: String = hash
        .as_ref()
        .iter()
        .take(3)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("plugin_{hex}_{tool_name}")
}

fn normalize_input_schema(schema: &Json) -> Result<Json, &'static str> {
    let Some(map) = schema.as_object() else {
        return Err("Plugin AI tool inputSchema must be a JSON Schema object");
    };
    if let Some(ty) = map.get("type").and_then(Json::as_str) {
        if ty != "object" {
            return Err("Plugin AI tool inputSchema root type must be object");
        }
    }
    let mut normalized = map.clone();
    normalized
        .entry("type".to_owned())
        .or_insert_with(|| json!("object"));
    normalized
        .entry("properties".to_owned())
        .or_insert_with(|| json!({}));
    let out = Json::Object(normalized);
    if out.to_string().len() > MAX_SCHEMA_JSON_BYTES {
        return Err("Plugin AI tool inputSchema exceeds 16 KiB limit");
    }
    Ok(out)
}

fn validate_owned_view(plugin_id: &str, view_id: &str) -> Result<String, &'static str> {
    let prefix = format!("{plugin_id}.");
    if !view_id.starts_with(&prefix) || view_id.len() > 256 {
        return Err("Plugin view ID is invalid or belongs to another plugin");
    }
    Ok(view_id.to_owned())
}

impl AiSidebarRegistry {
    pub fn register_tools(
        &mut self,
        plugin_id: &str,
        plugin_name: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let scope_view = match params.get("viewId").and_then(Json::as_str) {
            Some(v) => validate_owned_view(plugin_id, v)?,
            None => "*".to_owned(),
        };
        let tools_arr = params["tools"]
            .as_array()
            .ok_or("Plugin AI tool registration parameters are invalid")?;
        let bucket_key = (plugin_id.to_owned(), scope_view.clone());

        if tools_arr.len() > MAX_TOOLS_PER_PLUGIN {
            return Err("A plugin may register at most 16 AI tools");
        }
        let mut seen = HashSet::new();
        let mut normalized = Vec::with_capacity(tools_arr.len());
        for item in tools_arr {
            let name = item["name"]
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 64
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                })
                .ok_or("Plugin AI tool name is invalid")?;
            if !seen.insert(name.to_owned()) {
                return Err("Duplicate plugin AI tool name");
            }
            let description = item["description"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 2048)
                .ok_or("Plugin AI tool description must not be empty")?;
            let schema = normalize_input_schema(&item["inputSchema"])?;
            let risk = if item["risk"].as_str() == Some("write") {
                "write".to_owned()
            } else {
                "read".to_owned()
            };
            let tool_view = match item.get("viewId").and_then(Json::as_str) {
                Some(v) if scope_view != "*" && v != scope_view => return Err("Mismatched tool view"),
                Some(v) => Some(validate_owned_view(plugin_id, v)?),
                None if scope_view != "*" => Some(scope_view.clone()),
                None => None,
            };
            normalized.push(PluginAiToolSpec {
                registration: uuid::Uuid::new_v4(),
                plugin_id: plugin_id.to_owned(),
                plugin_name: plugin_name.to_owned(),
                name: name.to_owned(),
                qualified_name: build_qualified_tool_name(plugin_id, name),
                description: description.to_owned(),
                input_schema: schema,
                risk,
                view_id: tool_view,
            });
        }

        let mut other_count = 0usize;
        let mut other_names = HashSet::new();
        for (key, bucket) in &self.tool_buckets {
            if *key == bucket_key || bucket.plugin_id != plugin_id {
                continue;
            }
            other_count += bucket.tools.len();
            for t in &bucket.tools {
                other_names.insert(t.name.as_str());
            }
        }
        if other_count + normalized.len() > MAX_TOOLS_PER_PLUGIN {
            return Err("A plugin may register at most 16 AI tools");
        }
        for t in &normalized {
            if other_names.contains(t.name.as_str()) {
                return Err("Plugin AI tool name already registered in another scope");
            }
        }

        let count = normalized.len();
        if count == 0 {
            if self.tool_buckets.get(&bucket_key).is_some_and(|entry| entry.runtime_id == runtime_id) {
                self.tool_buckets.remove(&bucket_key);
            }
        } else {
            self.tool_buckets.insert(
                bucket_key,
                ToolBucket {
                    plugin_id: plugin_id.to_owned(),
                    runtime_id,
                    tools: normalized,
                },
            );
        }
        Ok(json!({ "registered": count }))
    }

    pub fn set_context(
        &mut self,
        plugin_id: &str,
        plugin_name: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<(), &'static str> {
        let view_id = params["viewId"]
            .as_str()
            .ok_or("Plugin AI context requires viewId")?;
        let view_id = validate_owned_view(plugin_id, view_id)?;
        let key = (plugin_id.to_owned(), view_id.clone());

        let trim_opt = |field: &str, max: usize| {
            params
                .get(field)
                .and_then(Json::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(max).collect::<String>())
        };
        let title = trim_opt("title", 200);
        let subtitle = trim_opt("subtitle", 300);
        let summary = trim_opt("summary", 8192);
        let suggested_prompts: Vec<PluginAiSuggestedPrompt> = params
            .get("suggestedPrompts")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .take(12)
            .filter_map(|item| {
                let label = item["label"].as_str()?.trim();
                let prompt = item["prompt"].as_str()?.trim();
                (!label.is_empty() && !prompt.is_empty()).then(|| PluginAiSuggestedPrompt {
                    label: label.chars().take(120).collect(),
                    prompt: prompt.chars().take(2000).collect(),
                })
            })
            .collect();

        if title.is_none()
            && subtitle.is_none()
            && summary.is_none()
            && suggested_prompts.is_empty()
        {
            if self.contexts.get(&key).is_some_and(|entry| entry.runtime_id == runtime_id) {
                self.contexts.remove(&key);
            }
            return Ok(());
        }

        if !self.contexts.contains_key(&key)
            && self.contexts.values().filter(|entry| entry.plugin_id == plugin_id).count() >= 32 {
            return Err("Too many plugin AI contexts");
        }
        self.contexts.insert(
            key,
            ContextEntry {
                plugin_id: plugin_id.to_owned(),
                runtime_id,
                context: PluginAiViewContext {
                    plugin_id: plugin_id.to_owned(),
                    plugin_name: plugin_name.to_owned(),
                    view_id,
                    title,
                    subtitle,
                    summary,
                    suggested_prompts,
                    updated_at: now_ms(),
                },
            },
        );
        Ok(())
    }

    pub(super) fn scoped(&self, plugin: &str, runtime: u64, view: &str) -> PluginAiSidebarSnapshot {
        let contexts = self.contexts.values()
            .filter(|e| e.plugin_id == plugin && e.runtime_id == runtime && e.context.view_id == view)
            .map(|e| e.context.clone()).collect();
        let mut tools: Vec<_> = self.tool_buckets.values()
            .filter(|b| b.plugin_id == plugin && b.runtime_id == runtime)
            .flat_map(|b| &b.tools)
            .filter(|t| t.view_id.as_deref().is_none_or(|id| id == view))
            .cloned().collect();
        tools.sort_by(|a,b| a.name.cmp(&b.name));
        PluginAiSidebarSnapshot { contexts, tools }
    }

    pub fn snapshot(&self) -> PluginAiSidebarSnapshot {
        let mut contexts: Vec<_> = self
            .contexts
            .values()
            .map(|e| e.context.clone())
            .collect();
        contexts.sort_by(|a, b| a.view_id.cmp(&b.view_id));
        let mut tools: Vec<_> = self
            .tool_buckets
            .values()
            .flat_map(|b| b.tools.iter().cloned())
            .collect();
        tools.sort_by(|a, b| a.qualified_name.cmp(&b.qualified_name));
        PluginAiSidebarSnapshot { contexts, tools }
    }

    pub fn clear_plugin(&mut self, plugin_id: &str) {
        self.tool_buckets.retain(|_, b| b.plugin_id != plugin_id);
        self.contexts.retain(|_, c| c.plugin_id != plugin_id);
    }

    pub fn clear_runtime(&mut self, plugin_id: &str, runtime_id: u64) {
        self.tool_buckets
            .retain(|_, b| !(b.plugin_id == plugin_id && b.runtime_id == runtime_id));
        self.contexts
            .retain(|_, c| !(c.plugin_id == plugin_id && c.runtime_id == runtime_id));
    }

    pub fn clear_all(&mut self) {
        self.tool_buckets.clear();
        self.contexts.clear();
    }
}
