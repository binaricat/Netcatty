use super::{AppSettings, SettingsDiskEnvelope};
use serde_json::Value;

fn unchanged(before: &AppSettings, after: &AppSettings, id: &str) -> bool {
    let find = |settings: &AppSettings| settings.ai.providers.iter().position(|p| p["id"] == id);
    let (Some(i), Some(j)) = (find(before), find(after)) else {
        return false;
    };
    let a = &before.ai.providers[i];
    let b = &after.ai.providers[j];
    a["enabled"] == true
        && b["enabled"] == true
        && [
            "providerId",
            "providerType",
            "baseURL",
            "baseUrl",
            "style",
            "openaiApi",
            "skipTlsVerify",
            "skipTLSVerify",
        ]
        .iter()
        .all(|&key| a.get(key) == b.get(key))
}

// Only the picker may clear a pending decision. A second restore now sees the
// replacement endpoint on both sides, which does not imply user consent.
pub(super) fn check(before: &AppSettings, env: &mut SettingsDiskEnvelope, _dir: &std::path::Path) {
    // Shared macOS profiles read providers from the already committed desktop
    // view. Matching two reads of that view cannot establish the old address.
    #[cfg(target_os = "macos")]
    let shared = netcatty_domain::FileVaultStore::desktop_lock_path(_dir).is_some();
    #[cfg(not(target_os = "macos"))]
    let shared = false;
    let pref = |key: &str, alias: &str| {
        before
            .ai
            .extras
            .get(key)
            .or_else(|| env.local_ui.get(alias))
    };
    let bound = pref("agentProviderMap", "netcatty_ai_agent_provider_map_v1")
        .and_then(|v| v["catty"].as_str());
    let title =
        pref("titleModel", "netcatty_ai_title_model_v1").and_then(|v| v["providerId"].as_str());
    let old = bound.or(before.ai.active_provider_id.as_deref());
    let new = bound.or(env.settings.ai.active_provider_id.as_deref());
    let unconfirmed = |id: &str| shared || !unchanged(before, &env.settings, id);
    let block = old != new || old.is_some_and(unconfirmed);
    if title.is_some_and(unconfirmed) {
        env.local_ui
            .insert("cattyTitleReselect".into(), Value::Bool(true));
    }
    if block {
        env.local_ui
            .insert("cattyReselect".into(), Value::Bool(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restore_requires_consent_for_a_new_destination_even_after_repeat() {
        let mut before = AppSettings::default();
        before.ai.active_provider_id = Some("a".into());
        before.ai.providers = vec![json!({"id":"a","enabled":true,"baseUrl":"http://127.0.0.1:1"})];
        for case in ["same", "changed", "disabled", "missing", "active", "bound"] {
            let mut original = before.clone();
            if case == "bound" {
                original
                    .ai
                    .extras
                    .insert("agentProviderMap".into(), json!({"catty":"a"}));
            }
            let mut env = SettingsDiskEnvelope::default();
            env.settings = original.clone();
            let ai = &mut env.settings.ai;
            match case {
                "changed" => ai.providers[0]["baseUrl"] = json!("http://127.0.0.1:2"),
                "disabled" => ai.providers[0]["enabled"] = json!(false),
                "missing" => ai.providers.clear(),
                "active" | "bound" => ai.active_provider_id = Some("b".into()),
                _ => {}
            }
            let dir = tempfile::tempdir().unwrap();
            check(&original, &mut env, dir.path());
            check(&env.settings.clone(), &mut env, dir.path());
            assert_eq!(
                env.local_ui.contains_key("cattyReselect"),
                !matches!(case, "same" | "bound"),
                "{case}"
            );
        }
    }
}
