//! Both clients use the installed app lock. Ordinary settings saves never publish it.
use super::*;
use serde_json::Value;

pub(super) fn omit_from_settings(json: &mut Value) {
    if let Some(map) = json.as_object_mut() {
        map.remove("appLockVerifier");
    }
    if let Some(settings) = json["settings"].as_object_mut() {
        for key in [
            "appLockEnabled",
            "appLockTimeoutMinutes",
            "appLockTimeout",
            "systemUnlockEnabled",
            "systemUnlockAutoPromptEnabled",
        ] {
            settings.remove(key);
        }
    }
}

fn bad() -> DomainError {
    DomainError::Storage("The original Netcatty app lock cannot be read.".into())
}
fn read(path: &Path) -> Result<Value, DomainError> {
    netcatty_domain::FileVaultStore::desktop_lock_record(path.parent().ok_or_else(bad)?)
}
pub(super) fn load(path: &Path, env: &mut SettingsDiskEnvelope) -> Result<Value, DomainError> {
    let raw = read(path)?;
    let enabled = raw["enabled"].as_bool().ok_or_else(bad)?;
    if !enabled && !raw["passwordVerifier"].is_null() {
        return Err(bad());
    }
    env.settings.app_lock_enabled = enabled;
    env.app_lock_verifier = if enabled {
        let verifier: AppLockVerifier =
            serde_json::from_value(raw["passwordVerifier"].clone()).map_err(|_| bad())?;
        if !verifier.valid() {
            return Err(bad());
        }
        Some(verifier)
    } else {
        None
    };
    let minutes = raw["timeoutMinutes"]
        .as_u64()
        .or_else(|| raw["timeoutMinutes"].as_str()?.trim().parse().ok())
        .filter(|v| matches!(v, 0 | 1 | 5 | 15 | 30 | 60))
        .unwrap_or(15);
    let system = enabled && raw["systemUnlockEnabled"] == true;
    let extras = &mut env.settings.extras;
    extras.remove("appLockTimeout");
    extras.insert("appLockTimeoutMinutes".into(), minutes.into());
    extras.insert("systemUnlockEnabled".into(), system.into());
    extras.insert(
        "systemUnlockAutoPromptEnabled".into(),
        (system && raw["systemUnlockAutoPromptEnabled"] == true).into(),
    );
    Ok(raw)
}
pub(super) fn save(
    path: &Path,
    original: &Value,
    env: &SettingsDiskEnvelope,
) -> Result<(), DomainError> {
    let mut raw = original.clone();
    let enabled = env.settings.app_lock_enabled;
    if enabled != env.app_lock_verifier.is_some() {
        return Err(bad());
    }
    let minutes = env
        .settings
        .extras
        .get("appLockTimeoutMinutes")
        .and_then(Value::as_u64)
        .unwrap_or(15);
    let verifier = serde_json::to_value(&env.app_lock_verifier).map_err(|_| bad())?;
    let extras = &env.settings.extras;
    for key in ["systemUnlockEnabled", "systemUnlockAutoPromptEnabled"] {
        let value = enabled && extras.get(key).and_then(Value::as_bool) == Some(true);
        if value || raw.get(key).is_some() {
            raw[key] = value.into();
        }
    }
    raw["enabled"] = enabled.into();
    raw["timeoutMinutes"] = minutes.into();
    if let (Some(old), Some(new)) = (
        raw["passwordVerifier"].as_object_mut(),
        verifier.as_object(),
    ) {
        old.extend(new.clone());
    } else {
        raw["passwordVerifier"] = verifier;
    }
    if &raw == original {
        return Ok(());
    }
    let bytes = serde_json::to_vec(&raw).map_err(|_| bad())?;
    if bytes.len() >= 8192 {
        return Err(bad());
    }
    write_atomic_checked(path, &bytes, || {
        read(path).as_ref().is_ok_and(|v| v == original)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_lock_is_not_replaced_by_other_settings() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp
            .path()
            .canonicalize()
            .unwrap()
            .join("app-lock-settings.json");
        let raw = include_bytes!("../electron/lock_fixture.json");
        fs::write(&path, raw).unwrap();
        let mut env = SettingsDiskEnvelope::default();
        let original = load(&path, &mut env).unwrap();
        assert!(env.settings.app_lock_enabled);
        assert_eq!(env.settings.extras["appLockTimeoutMinutes"], 5);
        save(&path, &original, &env).unwrap();
        assert!(fs::read(&path).unwrap() == raw);
        env.settings
            .extras
            .insert("appLockTimeoutMinutes".into(), 0.into());
        save(&path, &original, &env).unwrap();
        let changed = read(&path).unwrap();
        assert_eq!(changed["timeoutMinutes"], 0);
        assert!(changed["passwordVerifier"] == original["passwordVerifier"]);
        env.settings.app_lock_enabled = false;
        env.app_lock_verifier = None;
        assert!(save(&path, &original, &env).is_err());
        assert!(read(&path).unwrap() == changed);
        save(&path, &changed, &env).unwrap();
        assert!(read(&path).unwrap()["passwordVerifier"].is_null());
        assert!(!load(&path, &mut env).unwrap()["enabled"].as_bool().unwrap());
        fs::write(&path, br#"{"enabled":true}"#).unwrap();
        assert!(load(&path, &mut env).is_err());
    }
}
