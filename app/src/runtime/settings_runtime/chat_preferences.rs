use super::*;
use serde_json::{json, Value};
use std::collections::HashSet;

const LEGACY: &[(&str, &str)] = &[
    ("sessionMessageCap", "netcatty_ai_session_message_cap_v1"),
    ("autoLlmTitle", "netcatty_ai_auto_llm_title_v1"),
    ("titleModel", "netcatty_ai_title_model_v1"),
    ("externalAgents", "netcatty_ai_external_agents_v1"),
    ("quickMessages", "netcatty_ai_quick_messages_v1"),
    (
        "responseIdleTimeout",
        "netcatty_ai_response_idle_timeout_v1",
    ),
    ("agentProviderMap", "netcatty_ai_agent_provider_map_v1"),
    ("agentModelMap", "netcatty_ai_agent_model_map_v1"),
    ("agentThinkingMap", "netcatty_ai_agent_thinking_map_v1"),
];

fn text(value: &Value, limit: usize) -> String {
    let Some(text) = value.as_str() else {
        return String::new();
    };
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= limit
        })
        .collect::<String>()
}

pub(crate) fn quick_message_slug(input: &str) -> String {
    input
        .trim()
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(48)
        .collect()
}

pub(crate) fn quick_messages(raw: &Value) -> Value {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for row in raw.as_array().into_iter().flatten() {
        let name = text(&row["name"], 120).trim().to_owned();
        let content = text(&row["content"], 10000).trim().to_owned();
        let slug = quick_message_slug(&text(&row["slug"], 48));
        if name.is_empty() || content.is_empty() || slug.is_empty() || !seen.insert(slug.clone()) {
            continue;
        }
        let id = row["id"]
            .as_str()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(|id| text(&json!(id), 64))
            .unwrap_or_else(|| {
                format!(
                    "qm_{}_{}",
                    Utc::now().timestamp_millis(),
                    &Uuid::new_v4().simple().to_string()[..6]
                )
            });
        let mut entry = json!({"id":id,"name":name,"slug":slug,"content":content});
        let desc = text(&row["description"], 240).trim().to_owned();
        if !desc.is_empty() {
            entry["description"] = json!(desc);
        }
        out.push(entry);
        if out.len() == 200 {
            break;
        }
    }
    Value::Array(out)
}

fn parse_legacy(field: &str, value: &Value) -> Option<Value> {
    let value = if let Some(raw) = value.as_str() {
        serde_json::from_str(raw).ok()?
    } else {
        value.clone()
    };
    if field == "sessionMessageCap" {
        value
            .as_f64()
            .filter(|n| n.is_finite())
            .map(|n| json!(n.round().clamp(50., 2000.) as u32))
    } else if field == "autoLlmTitle" {
        value.as_bool().map(Value::Bool)
    } else if field == "externalAgents" {
        value.is_array().then_some(value)
    } else if field == "responseIdleTimeout" {
        value.as_f64().map(|n| json!(n.clamp(1.0, 86400.0) as u32))
    } else if field == "quickMessages" {
        value.is_array().then(|| quick_messages(&value))
    } else {
        value.is_object().then_some(value)
    }
}
pub(super) fn adopt_legacy(env: &mut SettingsDiskEnvelope) {
    for &(field, old) in LEGACY {
        if env.settings.ai.extras.contains_key(field) {
            continue;
        }
        if let Some(value) = env
            .local_ui
            .get(old)
            .or_else(|| env.settings.ai.extras.get(old))
            .and_then(|v| parse_legacy(field, v))
        {
            env.settings.ai.extras.insert(field.into(), value);
        }
    }
}
pub(super) fn edited_alias(env: &mut SettingsDiskEnvelope, old: &str, value: &Value) {
    if let Some(&(field, _)) = LEGACY.iter().find(|(_, key)| *key == old) {
        if let Some(value) = parse_legacy(field, value) {
            env.settings.ai.extras.insert(field.into(), value);
        }
    }
}

// Reconcile only when an incoming AI setting changed. A local provider can be
// created after its model binding while the settings editor is still open.
pub(super) fn normalize_incoming(settings: &mut AppSettings, local_restore: bool) {
    let ai = &mut settings.ai;
    if let Some(quick) = ai.extras.get_mut("quickMessages") {
        *quick = quick_messages(quick);
    }
    // A backup replaces the provider list, but its agent bindings were discarded.
    // The remaining bindings belong to this device, even when currently unavailable.
    if local_restore {
        return;
    }
    let valid: HashSet<&str> = ai
        .providers
        .iter()
        .filter_map(|p| p["id"].as_str())
        .filter(|id| !id.is_empty())
        .collect();
    let mut dropped = Vec::new();
    if let Some(bindings) = ai
        .extras
        .get_mut("agentProviderMap")
        .and_then(Value::as_object_mut)
    {
        bindings.retain(|agent, provider| {
            let keep = provider.as_str().is_some_and(|id| valid.contains(id));
            if !keep {
                dropped.push(agent.clone());
            }
            keep
        });
    }
    if let Some(models) = ai
        .extras
        .get_mut("agentModelMap")
        .and_then(Value::as_object_mut)
    {
        for id in dropped {
            models.remove(&id);
        }
    }
}

impl SettingsRuntime {
    /// Electron mirrors its scope pointers in IndexedDB, but reads that copy
    /// only if the localStorage value is absent. Never restore a cleared map.
    pub(crate) fn adopt_history_selections(
        &mut self,
        snapshot: &netcatty_domain::models::VaultSnapshot,
    ) -> Result<(), DomainError> {
        const MAP: &str = "netcatty_ai_active_session_map_v1";
        let Some(report) = &snapshot.desktop_history_import else { return Ok(()); };
        if report.selections.is_empty() || self.envelope.local_ui.contains_key(MAP) {
            return Ok(());
        }
        let live: HashSet<_> = snapshot.payload.ai_sessions.iter().flatten()
            .filter_map(|row| row["id"].as_str()).collect();
        let mut pointers = report.selections.clone();
        pointers.retain(|_, id| id.as_deref().is_none_or(|id| live.contains(id)));
        self.try_update_envelope(|latest| {
            // Another window may have saved its own selection while booting.
            latest.local_ui.entry(MAP.to_owned()).or_insert_with(|| json!(pointers));
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn reload_provider_list(&mut self) -> Result<(), DomainError> {
        let ai = Self::open_in_dir(self.root_dir.clone())?.envelope.settings.ai;
        let dest = &mut self.envelope.settings.ai;
        dest.providers = ai.providers;
        dest.active_provider_id = ai.active_provider_id;
        dest.active_model_id = ai.active_model_id;
        for name in ["titleModel", "agentProviderMap", "agentModelMap"] {
            if let Some(value) = ai.extras.get(name) {
                dest.extras.insert(name.into(), value.clone());
            } else {
                dest.extras.remove(name);
            }
        }
        Ok(())
    }

    pub(crate) fn save_title_model(&mut self, selection: Value) -> Result<u64, DomainError> {
        let old = self.settings().ai.extras.get("titleModel").cloned().unwrap_or_default();
        self.try_update_envelope(|env| {
            let ai = &mut env.settings.ai;
            let available = selection.is_null() || (
                selection["modelId"].as_str().is_some_and(|model| !model.trim().is_empty())
                && ai.providers.iter().any(|p| p["enabled"] == true &&
                    p["id"].is_string() && p["id"] == selection["providerId"])
            );
            if !available || ai.extras.get("titleModel").unwrap_or(&Value::Null) != &old {
                return Err(DomainError::Validation("Title model or provider changed".into()));
            }
            if let Some(alias) = env.local_ui.get_mut("netcatty_ai_title_model_v1") {
                *alias = if alias.is_string() {
                    Value::String(selection.to_string())
                } else {
                    selection.clone()
                };
            }
            ai.extras.insert("titleModel".into(), selection);
            env.local_ui.remove("cattyTitleReselect");
            Ok(())
        })
    }

    pub(crate) fn edit_ai_providers(
        &mut self,
        apply: impl FnOnce(&mut netcatty_domain::models::settings::AiSettings) -> bool,
    ) -> Result<u64, DomainError> {
        self.try_update_envelope(|env| {
            apply(&mut env.settings.ai)
                .then_some(())
                .ok_or_else(|| DomainError::Validation("provider changed".into()))
        })
    }

    /// Remove by stable ID from the latest disk snapshot. Another window may
    /// have edited unrelated providers while confirmation was open.
    pub(crate) fn remove_ai_provider(&mut self, id: &str) -> Result<u64, DomainError> {
        self.update_envelope(|env| {
            let ai = &mut env.settings.ai;
            ai.providers
                .retain(|record| record["id"].as_str() != Some(id));
            if ai.active_provider_id.as_deref() == Some(id) {
                ai.active_provider_id = None;
            }
            if ai
                .extras
                .get("titleModel")
                .is_some_and(|t| t["providerId"] == id)
            {
                ai.extras.insert("titleModel".into(), Value::Null);
            }
            // Mirror canonical bindings into existing aliases. Writing a stale local
            // alias back through update_local_ui would replace newer bindings.
            let mut removed = Vec::new();
            if let Some(map) = ai
                .extras
                .get_mut("agentProviderMap")
                .and_then(Value::as_object_mut)
            {
                map.retain(|agent, provider| {
                    if provider.as_str() != Some(id) {
                        return true;
                    }
                    removed.push(agent.clone());
                    false
                });
            }
            if let Some(map) = ai
                .extras
                .get_mut("agentModelMap")
                .and_then(Value::as_object_mut)
            {
                for agent in removed {
                    map.remove(&agent);
                }
            }
            for (name, key) in LEGACY {
                if !matches!(*name, "agentProviderMap" | "agentModelMap" | "titleModel") {
                    continue;
                }
                if let (Some(old), Some(current)) =
                    (env.local_ui.get_mut(*key), ai.extras.get(*name))
                {
                    *old = if old.is_string() {
                        Value::String(current.to_string())
                    } else {
                        current.clone()
                    };
                }
            }
        })
    }
}

impl SettingsRuntime {
    pub(crate) fn replace_ai_rules(
        &mut self,
        expected: Option<&[String]>,
        next: &[String],
    ) -> Result<(), DomainError> {
        self.try_update_envelope(|env| {
            if env.settings.ai.command_blocklist.as_deref() != expected {
                return Err(DomainError::Storage("Command rules changed. Reopen settings before editing.".into()));
            }
            env.settings.ai.command_blocklist = Some(next.to_vec());
            Ok(())
        })?;
        self.view_baseline.ai.command_blocklist = Some(next.to_vec());
        Ok(())
    }
}

impl SettingsRuntime {
    pub(crate) fn update_cursor_agent(
        &mut self,
        previous: Option<&Value>,
        next: &Value,
    ) -> Result<Value, DomainError> {
        let mut updated = next.clone();
        self.try_update_envelope(|env| {
            let conflict = || DomainError::Storage("Cursor configuration changed. Reopen settings.".into());
            let agents = env.settings.ai.extras.entry("externalAgents".to_string())
                .or_insert_with(||json!([])).as_array_mut().ok_or_else(conflict)?;
            if let Some(current)=agents.iter_mut().find(|r|r["id"]=="discovered_cursor") {
                let old = previous.ok_or_else(conflict)?;
                for field in ["command", "cursorAuthMode", "apiKey"] {
                    if current[field] != old[field] {return Err(conflict());}
                }
                for field in ["command","cursorAuthMode","available","cliVersion","commandSource"] {
                    current[field] = next[field].clone();
                }
                updated = current.clone();
            } else if previous.is_none() {
                agents.push(next.clone());
            } else {return Err(conflict());}
            Ok(())
        })?;
        Ok(updated)
    }
}
