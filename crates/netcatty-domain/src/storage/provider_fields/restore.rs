use super::{decrypt_secret_field_with_store, SecretStore, CREDENTIAL_ENC_PREFIX};
use crate::DomainError;
use serde_json::Value;
use uuid::Uuid;

fn denied() -> DomainError {
    DomainError::SecretStore("Provider credentials are missing, unavailable or bound to another service. Reauthorize the provider before restoring.".into())
}

fn present(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.is_empty())
}

/// Check supplied records before merging missing preferences. Never fill a
/// credential from the live service on the strength of its ID or display name.
pub fn verify_local_restore(
    live: Option<&Value>,
    incoming: Option<&Value>,
    store: &dyn SecretStore,
    slot_available: impl FnOnce(Uuid) -> Result<bool, DomainError>,
) -> Result<(), DomainError> {
    let Some(ai) = incoming.and_then(|s| s.get("ai")) else {
        return Ok(());
    };
    if !ai.is_object() {
        return Err(denied());
    }
    if (ai.get("providers").is_some() || ai.get("webSearchConfig").is_some())
        && store.protection_available(true) == Some(false)
    {
        return Err(denied());
    }
    let prior = live.map(|s| &s["ai"]).unwrap_or(&Value::Null);
    let verify = |value: &Value| -> Result<(), DomainError> {
        let raw = value.as_str().ok_or_else(denied)?;
        if raw.is_empty() {
            return Ok(());
        }
        if !raw.starts_with(CREDENTIAL_ENC_PREFIX)
            || decrypt_secret_field_with_store(raw, store)
                .value
                .is_none_or(|s| s.is_empty() || s.starts_with("enc:"))
        {
            return Err(denied());
        }
        Ok(())
    };
    if let Some(list) = ai.get("providers") {
        let mut by_id = std::collections::HashMap::new();
        for row in list.as_array().ok_or_else(denied)? {
            let id = row["id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(denied)?;
            if by_id.insert(id, row).is_some() || row.get("credentialSlot").is_some() {
                return Err(denied());
            }
            if let Some(key) = row.get("apiKey") {
                verify(key)?;
            }
            if let Some(headers) = row.get("customHeaders") {
                for value in headers.as_object().ok_or_else(denied)?.values() {
                    verify(value)?;
                }
            }
        }
        for old in prior["providers"].as_array().into_iter().flatten() {
            let next = old["id"]
                .as_str()
                .and_then(|id| by_id.get(id).copied())
                .unwrap_or(&Value::Null);
            let changed = [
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
            .any(|&k| old.get(k) != next.get(k));
            let lost_or_rebound = |before: &Value, after: &Value| {
                present(before) && (!present(after) || (changed && before == after))
            };
            if lost_or_rebound(&old["apiKey"], &next["apiKey"]) {
                return Err(denied());
            }
            for (key, value) in old["customHeaders"].as_object().into_iter().flatten() {
                if lost_or_rebound(value, &next["customHeaders"][key]) {
                    return Err(denied());
                }
            }
        }
    }
    if let Some(search) = ai.get("webSearchConfig") {
        let old = &prior["webSearchConfig"];
        if !search.is_object() {
            return Err(denied());
        }
        if let Some(slot) = search.get("credentialSlot").filter(|v| !v.is_null()) {
            let id = slot
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(denied)?;
            if present(&search["apiKey"])
                || !search["providerId"].is_string()
                || ["providerId", "apiHost", "credentialSlot"]
                    .iter()
                    .any(|&k| old.get(k) != search.get(k))
                || !slot_available(id)?
            {
                return Err(denied());
            }
        } else if present(&search["apiKey"]) {
            if old["apiKey"] == search["apiKey"]
                && (old["providerId"] != search["providerId"]
                    || old["apiHost"] != search["apiHost"])
            {
                return Err(denied());
            }
            verify(&search["apiKey"])?;
        } else if present(&old["apiKey"])
            || present(&old["credentialSlot"])
            || !search["apiKey"].is_null() && search["apiKey"] != ""
        {
            return Err(denied());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{provider_fields::encrypt_secret_field_with_store, MemorySecretStore};
    use serde_json::json;

    #[test]
    fn same_name_or_id_cannot_transfer_authority() {
        let store = MemorySecretStore::default();
        let seal = || encrypt_secret_field_with_store(&Uuid::new_v4().to_string(), &store).unwrap();
        let live = json!({"ai":{"providers":[{"id":"same","name":"same","baseURL":"https://a.invalid",
            "apiKey":seal(),"customHeaders":{"X-Test":seal()}}]}});
        let check =
            |next: &Value| verify_local_restore(Some(&live), Some(next), &store, |_| panic!());
        assert!(check(&live).is_ok());
        assert!(check(&json!({"theme":"dark"})).is_ok());
        assert!(check(&json!({"ai":{"providers":[]}})).is_err());
        let mut next = live.clone();
        next["ai"]["providers"][0]["baseURL"] = "https://b.invalid".into();
        assert!(check(&next).is_err());
        next["ai"]["providers"][0]["apiKey"] = seal().into();
        assert!(check(&next).is_err());
        next["ai"]["providers"][0]["customHeaders"]["X-Test"] = seal().into();
        assert!(check(&next).is_ok());
        assert!(verify_local_restore(
            None,
            Some(&next),
            &MemorySecretStore::default(),
            |_| panic!()
        )
        .is_err());
        next["ai"]["providers"][0]
            .as_object_mut()
            .unwrap()
            .remove("apiKey");
        assert!(check(&next).is_err());
    }

    #[test]
    fn search_slot_requires_same_binding_and_fresh_access() {
        let store = MemorySecretStore::default();
        let id = Uuid::new_v4();
        let live = json!({"ai":{"webSearchConfig":{"providerId":"tavily","apiHost":"https://a.invalid","credentialSlot":id}}});
        for (field, value) in [
            ("apiHost", json!("https://b.invalid")),
            ("credentialSlot", json!(Uuid::new_v4())),
            ("providerId", json!("other")),
        ] {
            let mut next = live.clone();
            next["ai"]["webSearchConfig"][field] = value;
            assert!(verify_local_restore(Some(&live), Some(&next), &store, |_| panic!()).is_err());
        }
        assert!(verify_local_restore(Some(&live), Some(&live), &store, |_| Ok(false)).is_err());
        assert!(verify_local_restore(Some(&live), Some(&live), &store, |_| Err(denied())).is_err());
        assert!(
            verify_local_restore(Some(&live), Some(&live), &store, |slot| Ok(slot == id)).is_ok()
        );
    }
}
