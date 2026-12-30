use super::*;
use netcatty_domain::{DomainError, models::settings::AiSettings};

pub(super) enum ProviderChange<'a> {
    Add(&'a ProviderConfig, &'a ProviderConfig),
    Save(&'a ProviderConfig, &'a ProviderConfig),
    Toggle(&'a str, bool),
}

pub(super) fn apply_change(ai: &mut AiSettings, change: ProviderChange<'_>) -> bool {
    let mut providers: Vec<_> = ai
        .providers
        .iter()
        .filter_map(ProviderConfig::from_json)
        .collect();
    let mut active = ai.active_provider_id.clone().unwrap_or_default();
    let mut model = ai.active_model_id.clone().unwrap_or_default();
    match change {
        ProviderChange::Add(before, next) | ProviderChange::Save(before, next) => {
            if matches!(change, ProviderChange::Add(..)) {
                if ai.providers.iter().any(|r| r["id"] == before.id) {
                    return false;
                }
                ai.providers.push(before.to_json());
                providers.push(before.clone());
            }
            let Some(target) = providers.iter_mut().find(|p| p.id == before.id) else {
                return false;
            };
            if target != before {
                return false;
            }
            *target = next.clone();
            if active == before.id {
                model = next.default_model.clone().unwrap_or_default();
            }
            let others = providers.iter().any(|p| p.id != before.id && p.enabled);
            if should_auto_activate_opencode_go(before, others, next.api_key.is_some()) {
                toggle_provider_enabled_mutually_exclusive(
                    &mut providers,
                    &mut active,
                    &mut model,
                    &before.id,
                    true,
                );
            }
        }
        ProviderChange::Toggle(id, enabled) => {
            if !providers.iter().any(|p| p.id == id) {
                return false;
            }
            toggle_provider_enabled_mutually_exclusive(
                &mut providers,
                &mut active,
                &mut model,
                id,
                enabled,
            );
        }
    }
    // Patch only fields the editor changed. Leave unknown Electron fields,
    // unrecognized records and concurrent additions in their original order.
    for raw in &mut ai.providers {
        let Some(before) = ProviderConfig::from_json(raw) else {
            continue;
        };
        let Some(after) = providers.iter().find(|p| p.id == before.id) else {
            continue;
        };
        if *after == before {
            continue;
        }
        let old = before.to_json();
        let new = after.to_json();
        if let Some(fields) = raw.as_object_mut() {
            fields.retain(|key, _| old.get(key).is_none() || new.get(key).is_some());
            for (key, value) in new.as_object().into_iter().flatten() {
                if old.get(key) != Some(value) {
                    fields.insert(key.clone(), value.clone());
                }
            }
        }
    }
    ai.active_provider_id = (!active.is_empty()).then_some(active);
    ai.active_model_id = (!model.is_empty()).then_some(model);
    true
}

pub(super) fn persist_provider_change(
    this: &mut SettingsWindowView,
    eid: EntityId,
    change: ProviderChange<'_>,
    cx: &App,
) -> bool {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let result = if let Some(runtime) = this.settings_runtime.as_mut() {
        runtime
            .edit_ai_providers(|ai| apply_change(ai, change))
            .map(|_| runtime.settings().ai.clone())
    } else {
        let mut ai = with_ai_store(eid, |s| AiSettings {
            providers: s.providers.iter().map(ProviderConfig::to_json).collect(),
            active_provider_id: Some(s.active_provider_id.clone()),
            active_model_id: Some(s.active_model_id.clone()),
            ..Default::default()
        });
        apply_change(&mut ai, change)
            .then_some(ai)
            .ok_or_else(|| DomainError::Validation("provider changed".into()))
    };
    let ai = match result {
        Ok(ai) => ai,
        Err(err) => {
            let message = match err {
                DomainError::Validation(_) => {
                    if let Some(runtime) = this.settings_runtime.as_mut() {
                        if runtime.reload_provider_list().is_ok() {
                            invalidate_providers(eid);
                        }
                    }
                    messages.text("ai.toolSettings.conflict").to_owned()
                }
                _ => err.to_string(),
            };
            with_ai_store(eid, |s| {
                if let Some(editor) = &mut s.editor {
                    editor.save_error = Some(message.clone());
                }
            });
            crate::chrome::overlays::toast_error(message, None);
            return false;
        }
    };
    with_ai_store(eid, |s| {
        s.providers = ai
            .providers
            .iter()
            .filter_map(ProviderConfig::from_json)
            .collect();
        s.active_provider_id = ai.active_provider_id.unwrap_or_default();
        s.active_model_id = ai.active_model_id.unwrap_or_default();
        this.state.ai_providers = s
            .providers
            .iter()
            .map(ProviderConfig::to_local_summary)
            .collect();
    });
    true
}
