//! The installed macOS app lock remains authoritative, including after switching versions.
use super::*;
use serde_json::{json, Value};
fn bad() -> DomainError {
    DomainError::Storage("The original Netcatty app lock cannot be read.".into())
}
fn read(path: &Path) -> Result<Value, DomainError> {
    match fs::read(path) {
        Ok(bytes) if bytes.len() < 8192 => {
            let data: Value = serde_json::from_slice(&bytes).map_err(|_| bad())?;
            data["enabled"].as_bool().ok_or_else(bad)?;
            Ok(data)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({"enabled":false})),
        _ => Err(bad()),
    }
}
pub(super) fn load(path: &Path, env: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    let raw = read(path)?;
    let enabled = raw["enabled"] == true;
    if !enabled && env.settings.app_lock_enabled && env.app_lock_verifier.is_some() {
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
        .filter(|v| matches!(v, 0 | 1 | 5 | 15 | 30 | 60))
        .unwrap_or(15);
    env.settings
        .extras
        .insert("appLockTimeoutMinutes".into(), minutes.into());
    Ok(())
}
pub(super) fn save(path: &Path, env: &SettingsDiskEnvelope) -> Result<(), DomainError> {
    let mut raw = read(path)?;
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
    if raw["enabled"] == enabled
        && raw["passwordVerifier"] == verifier
        && (!enabled || raw["timeoutMinutes"] == minutes)
    {
        return Ok(());
    }
    if raw["passwordVerifier"] != verifier {
        raw["systemUnlockEnabled"] = false.into();
        raw["systemUnlockAutoPromptEnabled"] = false.into();
    }
    raw["enabled"] = enabled.into();
    raw["timeoutMinutes"] = minutes.into();
    raw["passwordVerifier"] = verifier;
    write_atomic(path, &serde_json::to_vec(&raw).map_err(|_| bad())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_lock_is_not_replaced_by_other_settings() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("app-lock-settings.json");
        let raw = include_bytes!("../electron/lock_fixture.json");
        fs::write(&path, raw).unwrap();
        let mut env = SettingsDiskEnvelope::default();
        load(&path, &mut env).unwrap();
        assert!(env.settings.app_lock_enabled);
        assert_eq!(env.settings.extras["appLockTimeoutMinutes"], 5);
        save(&path, &env).unwrap();
        assert_eq!(fs::read(&path).unwrap(), raw);
        fs::write(&path, br#"{"enabled":true}"#).unwrap();
        assert!(load(&path, &mut env).is_err());
    }
}
