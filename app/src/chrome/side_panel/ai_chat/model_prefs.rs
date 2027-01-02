use super::*;
use serde::Serialize;
use serde_json::Value;

use netcatty_domain::models::settings::AiSettings;

const BINDINGS: [(&str, &str); 2] = [
    ("agentProviderMap", "netcatty_ai_agent_provider_map_v1"),
    ("agentModelMap", "netcatty_ai_agent_model_map_v1"),
];

fn binding(settings: &SettingsRuntime, (name, legacy): (&str, &str)) -> Value {
    settings
        .settings()
        .ai
        .extras
        .get(name)
        .cloned()
        .or_else(|| settings.local_ui(legacy))
        .unwrap_or_default()
}

pub(crate) fn effective_catty<'a>(
    settings: &SettingsRuntime,
    providers: &'a [ConfiguredProvider],
) -> (Option<&'a ConfiguredProvider>, String) {
    let ai = &settings.settings().ai;
    let bound = binding(settings, BINDINGS[0]);
    let by_id = |id: &str| providers.iter().find(|p| p.id == id);
    if settings.local_ui::<bool>("cattyReselect") == Some(true) {
        return (None, String::new());
    }
    if let Some(id) = bound.get("catty") {
        let Some(p) = id.as_str().and_then(by_id).filter(|p| p.enabled) else {
            return (None, String::new());
        };
        let selected = binding(settings, BINDINGS[1]);
        let model = selected["catty"]
            .as_str()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or(p.default_model.trim());
        return (Some(p), model.into());
    }
    let p = ai.active_provider_id.as_deref().and_then(by_id);
    let model = p
        .map(|p| p.default_model.trim())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| ai.active_model_id.as_deref().unwrap_or_default().trim());
    (p, model.into())
}

const KEY: &str = "netcatty_ai_composer_model_prefs_v1";
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_id: Option<String>,
    model_id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    custom: bool,
}
#[derive(Debug, Clone, Default, Serialize)]
pub(super) struct Prefs {
    pinned: Vec<Entry>,
    recent: Vec<Entry>,
}
fn entries(value: &Value, limit: usize) -> Vec<Entry> {
    let mut seen = std::collections::HashSet::new();
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let model = v["modelId"].as_str()?.trim();
            if model.is_empty() {
                return None;
            }
            let provider = v["providerId"]
                .as_str()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
            let key = (provider.clone(), model.to_owned());
            seen.insert(key).then(|| Entry {
                provider_id: provider,
                model_id: model.into(),
                custom: v["custom"] == true,
            })
        })
        .take(limit)
        .collect()
}
impl Prefs {
    fn parse(value: &Value) -> Self {
        Self {
            pinned: entries(&value["pinned"], 8),
            recent: entries(&value["recent"], 6),
        }
    }
    pub(super) fn read(settings: &SettingsRuntime, scope: &str) -> Self {
        Self::parse(&settings.local_ui::<Value>(KEY).unwrap_or_default()[scope])
    }
    pub(super) fn custom_ids(&self) -> impl Iterator<Item=&str> {
        self.pinned.iter().chain(&self.recent).filter(|row|row.custom && row.provider_id.is_none()).map(|row|row.model_id.as_str())
    }

    pub(super) fn ids(&self, provider: &str, pin: bool) -> Vec<String> {
        let rows = if pin { &self.pinned } else { &self.recent };
        rows.iter()
            .filter(|e| {
                provider.is_empty() || e.provider_id.as_deref().is_none_or(|p| p == provider)
            })
            .map(|e| e.model_id.clone())
            .collect()
    }
    pub(super) fn edit(
        &mut self,
        settings: Option<&mut SettingsRuntime>,
        scope: &str,
        provider: &str,
        model: &str,
        pin: bool,
        new_custom: bool,
        selection: &str,
        window_size: Option<u64>,
    ) -> Result<(), netcatty_domain::DomainError> {
        let provider = (!provider.is_empty()).then(|| provider.to_owned());
        let update = |prefs: &mut Prefs| {
            let same = |e: &Entry| e.provider_id == provider && e.model_id == model;
            let custom = new_custom
                || prefs
                    .pinned
                    .iter()
                    .chain(&prefs.recent)
                    .any(|e| e.custom && same(e));
            let target = Entry {
                provider_id: provider.clone(),
                model_id: model.to_owned(),
                custom,
            };
            let list = if pin {
                &mut prefs.pinned
            } else {
                &mut prefs.recent
            };
            let was = list.iter().any(&same);
            list.retain(|e| !same(e));
            if !pin || !was {
                list.insert(0, target);
            }
            list.truncate(if pin { 8 } else { 6 });
        };
        if let Some(settings) = settings {
            let all = settings.update_local_ui_and_settings::<Value>(KEY, |all, envelope| {
                let ai = &mut envelope.settings.ai;
                // The local UI alias addresses the same desktop key. Removing it
                // would delete the entire map after the settings write.
                let bind = |ai: &mut AiSettings, (name, legacy): (&str, &str), id: &str| {
                    let map = ai.extras.entry(name.into()).or_insert_with(|| {
                        envelope.local_ui.get(legacy).cloned().unwrap_or_default()
                    });
                    if !map.is_object() {
                        *map = serde_json::json!({});
                    }
                    map[scope] = Value::String(id.into());
                };
                if !pin {
                    if let Some(provider) = provider.as_deref() {
                        bind(ai, BINDINGS[0], provider);
                        if let Some(size) = window_size {
                            if let Some(p) = ai.providers.iter_mut().find(|p| p["id"] == provider) {
                                if !p["modelContextWindows"].is_object() {
                                    p["modelContextWindows"] = serde_json::json!({});
                                }
                                p["modelContextWindows"][model] = serde_json::json!(size);
                            }
                        }
                    }
                    bind(ai, BINDINGS[1], selection);
                    if scope == "catty" && provider.as_deref().is_some_and(|id|
                        ai.providers.iter().any(|p| p["id"] == id && p["enabled"] == true)) {
                        envelope.local_ui.remove("cattyReselect");
                    }
                }

                if !all.is_object() {
                    *all = serde_json::json!({});
                }
                let mut prefs = Self::parse(&all[scope]);
                update(&mut prefs);
                all[scope] = serde_json::json!(prefs);
            })?;
            *self = Self::parse(&all[scope]);
        } else {
            update(self);
        }
        Ok(())
    }
}

pub(super) fn stored_model(settings: &SettingsRuntime, scope: &str) -> String { binding(settings,BINDINGS[1])[scope].as_str().unwrap_or_default().into() }

pub(super) fn save_external_model(dir:&std::path::Path,scope:&str,model:&str)->Result<(),netcatty_domain::DomainError>{
    let mut settings=SettingsRuntime::open_in_dir(dir.to_path_buf())?;
    let previous=binding(&settings,BINDINGS[1]);
    settings.update_settings(|s| {
        let map=s.ai.extras.entry(BINDINGS[1].0.into()).or_insert(previous);
        if !map.is_object(){*map=serde_json::json!({});}
        map[scope]=Value::String(model.into());
    })?;
    Ok(())
}
