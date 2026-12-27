//! Cloud envelopes carry portable credentials. The snapshot and native settings
//! use the same device-encrypted fields as the provider editor.
use super::*;
use crate::chrome::settings::tab_ai::{
    decrypt_secret_field_with_store, encrypt_secret_field_with_store,
};
use crate::runtime::settings_runtime::SettingsRuntime;
use serde_json::Value;

fn map_secrets(
    provider: &mut Value,
    mut convert: impl FnMut(&str) -> Result<String, DomainError>,
) -> Result<(), DomainError> {
    let Some(record) = provider.as_object_mut() else {
        return Ok(());
    };
    if let Some(value) = record.get_mut("apiKey").filter(|v| !v.is_null()) {
        let raw = value
            .as_str()
            .ok_or_else(|| DomainError::Validation("Invalid AI provider key".into()))?;
        *value = Value::String(convert(raw)?);
    }
    if let Some(value) = record.get_mut("customHeaders").filter(|v| !v.is_null()) {
        let headers = value
            .as_object_mut()
            .ok_or_else(|| DomainError::Validation("Invalid AI provider headers".into()))?;
        for value in headers.values_mut() {
            let raw = value.as_str().ok_or_else(|| {
                DomainError::Validation("Invalid AI provider header value".into())
            })?;
            *value = Value::String(convert(raw)?);
        }
    }
    Ok(())
}

impl VaultRuntime {
    pub(crate) fn unseal_ai_credential(&self, raw: &str) -> Result<String, DomainError> {
        decrypt_secret_field_with_store(raw, self.provider_keys.as_ref())
            .value
            .ok_or_else(|| {
                DomainError::SecretStore("Unable to decrypt an AI credential on this device".into())
            })
    }
    pub(crate) fn shares_desktop(&self) -> bool {
        self.store.shares_desktop()
    }
    pub(crate) fn seal_ai_credential(&self, raw: &str) -> Result<String, DomainError> {
        encrypt_secret_field_with_store(raw, self.provider_keys.as_ref())
            .map_err(DomainError::SecretStore)
    }
    // Pulls commit AI settings in the same batch as the shared vault. Keep them
    // out of the native snapshot so a later host edit cannot replay stale keys.
    pub(super) fn take_shared_ai(
        &self,
        payload: &mut SyncPayload,
    ) -> serde_json::Map<String, Value> {
        let mut changes = serde_json::Map::new();
        if !self.shares_desktop() {
            return changes;
        }
        if let Some(raw) = payload.raw_settings_json.as_mut() {
            if let Some(ai) = raw.get_mut("ai").and_then(Value::as_object_mut) {
                for &(_, field) in netcatty_domain::storage::electron::AI {
                    if let Some(value) = ai.remove(field) {
                        // Electron clears search on null but ignores null provider/model values.
                        if !value.is_null() || field == "webSearchConfig" {
                            changes.insert(field.into(), value);
                        }
                    }
                }
                if ai.is_empty() {
                    raw.as_object_mut().unwrap().remove("ai");
                }
                payload.settings = serde_json::from_value(raw.clone()).ok();
            }
        }
        changes
    }
    pub(super) fn protect_provider_preferences(
        &self,
        payload: &mut SyncPayload,
    ) -> Result<(), DomainError> {
        let Some(mut settings) = payload.raw_settings_json.clone().or_else(|| {
            payload
                .settings
                .as_ref()
                .and_then(|s| serde_json::to_value(s).ok())
        }) else {
            return Ok(());
        };
        let Some(ai) = settings.get_mut("ai").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        let mut quick_changed = false;
        if let Some(quick) = ai.get_mut("quickMessages").filter(|v| v.is_array()) {
            let valid = crate::runtime::settings_runtime::chat_preferences::quick_messages(quick);
            quick_changed = *quick != valid;
            *quick = valid;
        }
        let has_providers = ai
            .get("providers")
            .and_then(Value::as_array)
            .is_some_and(|list| !list.is_empty());
        if !self.shares_desktop()
            && !quick_changed
            && !has_providers
            && !ai.get("webSearchConfig").is_some_and(Value::is_object)
        {
            return Ok(());
        }
        let native = SettingsRuntime::open_in_dir(self.root_dir().into())?;
        let prior = &native.settings().ai.providers;
        if let Some(remote) = ai.get_mut("providers").and_then(Value::as_array_mut) {
            for provider in remote {
                if let Some(id) = provider["id"].as_str() {
                    if let Some(local) = prior.iter().find(|p| p["id"].as_str() == Some(id)) {
                        for field in ["apiKey", "customHeaders"] {
                            if provider[field].is_null() && !local[field].is_null() {
                                provider[field] = local[field].clone();
                            }
                        }
                    }
                }
                map_secrets(provider, |value| self.seal_ai_credential(value))?;
            }
        }
        if let Some(search) = ai.get_mut("webSearchConfig").and_then(Value::as_object_mut) {
            // A slot belongs only to the native profile; never accept a peer's reference.
            search.remove("credentialSlot");
            if search.get("apiKey").is_none_or(Value::is_null) {
                if let Some(local) = native.settings().ai.extras.get("webSearchConfig") {
                    if local.get("providerId") == search.get("providerId") {
                        for field in ["apiKey", "credentialSlot"] {
                            if let Some(value) = local.get(field) {
                                search.insert(field.into(), value.clone());
                            }
                        }
                    }
                }
            }
            if let Some(value) = search.get_mut("apiKey") {
                if let Some(raw) = value.as_str() {
                    *value = Value::String(self.seal_ai_credential(raw)?);
                }
            }
        }
        payload.settings = serde_json::from_value(settings.clone()).ok();
        payload.raw_settings_json = Some(settings);
        Ok(())
    }
    pub(super) fn unseal_provider_preferences(
        &self,
        payload: &mut SyncPayload,
    ) -> Result<(), DomainError> {
        let Some(settings) = &mut payload.raw_settings_json else {
            return Ok(());
        };
        let Some(ai) = settings.get_mut("ai").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        ai.remove("externalAgents");
        if let Some(providers) = ai.get_mut("providers").and_then(Value::as_array_mut) {
            for provider in providers {
                map_secrets(provider, |value| self.unseal_ai_credential(value))?;
            }
        }
        if let Some(search) = ai.get_mut("webSearchConfig").filter(|s| s.is_object()) {
            let parsed =
                serde_json::from_value::<netcatty_transport::web_search::Config>(search.clone());
            let obj = search.as_object_mut().expect("object");
            if obj.remove("credentialSlot").is_some() {
                let config = parsed.map_err(|e| DomainError::Validation(e.to_string()))?;
                let value = crate::runtime::web_search::key(self, &config)?.ok_or_else(|| {
                    DomainError::SecretStore("Saved search credential is unavailable".into())
                })?;
                obj.insert("apiKey".into(), Value::String(value));
            } else if let Some(value) = obj.get_mut("apiKey") {
                if let Some(raw) = value.as_str() {
                    *value = Value::String(self.unseal_ai_credential(raw)?);
                }
            }
        }
        payload.settings = serde_json::from_value(settings.clone()).ok();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::web_search;
    use netcatty_transport::web_search::Provider;
    use serde_json::json;

    #[test]
    fn local_restore_rejects_foreign_provider_key_before_publish() {
        let dir = tempfile::tempdir().unwrap();
        let peer = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let other = VaultRuntime::open_in_dir(peer.path().into(), true).unwrap();
        let foreign = other.seal_ai_credential("peer").unwrap();
        assert!(vault.unseal_ai_credential(&foreign).is_err());
        let set = |key: &str| {
            SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s| {
                s.ai.providers = vec![json!({"id":"fixture", "apiKey":key})];
            }).unwrap();
        };
        set(&foreign);
        let bad = vault.create_local_backup("manual").unwrap().unwrap();
        set(&vault.seal_ai_credential("local").unwrap());
        let good = vault.create_local_backup("manual").unwrap().unwrap();
        vault.restore_local_backup(&good).unwrap();
        let before = fs::read(vault.store.vault_file_path()).unwrap();
        let result = vault.restore_local_backup(&bad);
        assert!(fs::read(vault.store.vault_file_path()).unwrap() == before);
        assert!(matches!(result, Err(DomainError::SecretStore(_))));
    }

    #[test]
    fn local_restore_checks_search_slot_before_publishing_or_revoking() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let slot = uuid::Uuid::new_v4();
        let account = format!("ai-search/{slot}");
        let sentinel = uuid::Uuid::new_v4().to_string();
        let set_host = |host: &str| {
            open().update_settings(|s| {
                s.ai.extras.insert("webSearchConfig".into(), json!({
                    "providerId":"tavily", "apiHost":host, "credentialSlot":slot
                }));
            }).unwrap();
        };
        vault.store_cloud_credentials(&account, &sentinel).unwrap();
        set_host("https://source.invalid");
        let path = vault.create_local_backup("manual").unwrap().unwrap();
        set_host("https://other.invalid");
        let proof = dir.path().join("catty-summary-generations-v1");
        fs::create_dir_all(&proof).unwrap();
        let before = fs::read(vault.store.vault_file_path()).unwrap();
        assert!(vault.restore_local_backup(&path).is_err());
        set_host("https://source.invalid");
        vault.remove_cloud_credentials(&account).unwrap();
        assert!(vault.restore_local_backup(&path).is_err());
        assert!(proof.exists() && fs::read(vault.store.vault_file_path()).unwrap() == before);
        vault.store_cloud_credentials(&account, &sentinel).unwrap();
        vault.restore_local_backup(&path).unwrap();
        assert!(!proof.exists());
        let cold = vault.reopen().unwrap();
        let config = web_search::config(open().settings());
        assert!(web_search::key(&cold, &config).unwrap().as_ref() == Some(&sentinel));
    }

    #[test]
    fn separate_devices_exchange_provider_headers_and_search_keys_without_plaintext_files() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let source = VaultRuntime::open_in_dir(first.path().into(), true).unwrap();
        let mut prefs = SettingsRuntime::open_in_dir(first.path().into()).unwrap();
        let api = "isolated-model-fixture";
        let header = "isolated-header-fixture";
        let search = "isolated-search-fixture";
        let sealed_api = source.seal_ai_credential(api).unwrap();
        let sealed_header = source.seal_ai_credential(header).unwrap();
        prefs.update_settings(|s|s.ai.providers=vec![json!({"id":"fixture","enabled":true,"apiKey":sealed_api,"customHeaders":{"X-Fixture":sealed_header}})]).unwrap();
        let cfg = web_search::config(prefs.settings());
        let cfg = web_search::update(
            &mut prefs,
            &source,
            &cfg,
            web_search::Edit::Provider(Provider::Exa),
        )
        .unwrap();
        let cfg = web_search::update(
            &mut prefs,
            &source,
            &cfg,
            web_search::Edit::Key(search.into()),
        )
        .unwrap();
        web_search::update(&mut prefs, &source, &cfg, web_search::Edit::Enabled(true)).unwrap();
        let portable = source.cloud_payload().unwrap();
        let clear = &portable.raw_settings_json.as_ref().unwrap()["ai"];
        assert_eq!(clear["providers"][0]["apiKey"], api);
        assert_eq!(clear["providers"][0]["customHeaders"]["X-Fixture"], header);
        assert_eq!(clear["webSearchConfig"]["apiKey"], search);
        assert!(clear["webSearchConfig"].get("credentialSlot").is_none());
        // Each workspace gets its own field encryption key. Exchanging local sealed bytes
        // directly would leave the second device unable to use either API.
        let mut target = VaultRuntime::open_in_dir(second.path().into(), true).unwrap();
        target.replace_payload(portable.clone()).unwrap();
        let mut recovered = SettingsRuntime::open_in_dir(second.path().into()).unwrap();
        let recovered_key = recovered.settings().ai.providers[0]["apiKey"]
            .as_str()
            .unwrap();
        assert!(recovered_key.starts_with("enc:v1:"));
        assert_ne!(recovered_key, sealed_api);
        assert_eq!(target.unseal_ai_credential(recovered_key).unwrap(), api);
        let cfg = web_search::config(recovered.settings());
        assert!(cfg.ready());
        assert_eq!(
            web_search::key(&target, &cfg).unwrap().as_deref(),
            Some(search)
        );
        recovered
            .update_settings(|s| s.terminal_font_size = 21.)
            .unwrap();
        let mut partial = portable;
        let wire = partial.raw_settings_json.as_mut().unwrap();
        wire["ai"]["providers"][0]
            .as_object_mut()
            .unwrap()
            .remove("apiKey");
        wire["ai"]["providers"][0]
            .as_object_mut()
            .unwrap()
            .remove("customHeaders");
        wire["ai"]["webSearchConfig"]
            .as_object_mut()
            .unwrap()
            .remove("apiKey");
        target.replace_payload(partial).unwrap();
        let reapplied = target
            .reopen()
            .unwrap()
            .cloud_payload()
            .unwrap()
            .raw_settings_json
            .unwrap();
        assert_eq!(
            reapplied["ai"]["providers"][0]["customHeaders"]["X-Fixture"],
            header
        );
        assert_eq!(reapplied["ai"]["providers"][0]["apiKey"], api);
        assert_eq!(reapplied["ai"]["webSearchConfig"]["apiKey"], search);
        for dir in [first.path(), second.path()] {
            for file in fs::read_dir(dir)
                .unwrap()
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|ext| ext == "json"))
            {
                let disk = fs::read_to_string(file.path()).unwrap();
                for marker in [api, header, search] {
                    assert!(!disk.contains(marker));
                }
            }
        }
        let mut prefs = SettingsRuntime::open_in_dir(second.path().into()).unwrap();
        prefs
            .update_settings(|s| {
                s.ai.providers[0]["apiKey"] = json!("enc:v1:unreadable-foreign-key")
            })
            .unwrap();
        assert!(target.cloud_payload().is_err());
    }
}
