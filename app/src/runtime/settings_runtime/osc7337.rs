use super::{DomainError, SettingsRuntime};
use serde_json::Value;

pub(crate) fn host_key(
    id: Option<&str>,
    (hostname, port, username): (&str, u16, &str),
) -> Option<String> {
    if let Some(id) = id.map(str::trim).filter(|v| !v.is_empty()) {
        return Some(format!("host:{id}"));
    }
    let hostname = hostname.trim().to_lowercase();
    if hostname.is_empty() {
        return None;
    }
    let port = if port == 0 { 22 } else { port };
    let username = username.trim();
    Some(if username.is_empty() {
        format!("{hostname}:{port}")
    } else {
        format!("{username}@{hostname}:{port}")
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Policy {
    Deny,
    Ask,
    Allow,
}

pub(crate) fn policy(cfg: &Value, key: &str) -> Policy {
    if cfg["terminalRequestsEnabled"] != true || key.is_empty() {
        return Policy::Deny;
    }
    match cfg["trustedHosts"][key]
        .as_str()
        .or_else(|| cfg["defaultTrustPolicy"].as_str())
    {
        Some("allow") => Policy::Allow,
        Some("deny") => Policy::Deny,
        _ => Policy::Ask,
    }
}

impl SettingsRuntime {
    /// The editor settings may have changed in another window since this session started.
    pub(crate) fn osc7337_config(&self) -> Result<Value, DomainError> {
        let current = Self::open_in_dir(self.root_dir.clone())?;
        Ok(crate::external_editor::normalize(
            current.settings().extras.get("externalEditor"),
        ))
    }

    pub(crate) fn trust_osc7337_host(&mut self, key: &str) -> Result<(), DomainError> {
        self.try_update_envelope(|disk| {
            let raw = disk.settings.extras.get("externalEditor");
            let cfg = crate::external_editor::normalize(raw);
            if policy(&cfg, key) == Policy::Deny {
                return Err(DomainError::Storage(
                    "Editor request is no longer authorized".into(),
                ));
            }
            let mut hosts = cfg["trustedHosts"].clone();
            hosts[key] = Value::String("allow".into());
            let mut updated = raw.filter(|v| v.is_object()).cloned().unwrap_or_default();
            updated["trustedHosts"] = hosts;
            disk.settings
                .extras
                .insert("externalEditor".into(), updated);
            Ok(())
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn osc7337_host_keys_follow_electron() {
        assert_eq!(
            host_key(Some(" id "), ("server", 22, "user")).as_deref(),
            Some("host:id")
        );
        assert_eq!(
            host_key(Some(" "), (" SERVER ", 2200, " User ")).as_deref(),
            Some("User@server:2200")
        );
        assert_eq!(
            host_key(None, (" SERVER ", 0, "")).as_deref(),
            Some("server:22")
        );
        assert!(host_key(None, (" ", 22, "user")).is_none());
    }

    #[test]
    fn osc7337_device_local_policy_and_concurrent_revocation() {
        let root = tempfile::tempdir().unwrap();
        let open = || SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
        let mut runtime = open();
        let key = "host:prod";
        assert_eq!(policy(&runtime.osc7337_config().unwrap(), key), Policy::Ask);
        let mut other = open();
        other.update_settings(|s|{
            s.extras.insert("externalEditor".into(),json!({"defaultEditor":"cursor","keep":7,"defaultTrustPolicy":"deny","trustedHosts":{"host:prod":"ask","host:other":"allow"}}));
        }).unwrap();
        let config = runtime.osc7337_config().unwrap();
        assert_eq!(policy(&config, key), Policy::Ask);
        assert_eq!(policy(&config, "host:missing"), Policy::Deny);
        runtime.trust_osc7337_host(key).unwrap();
        let saved = open();
        let raw = &saved.settings().extras["externalEditor"];
        assert_eq!(raw["keep"], 7);
        assert_eq!(raw["defaultEditor"], "cursor");
        assert_eq!(raw["trustedHosts"]["host:other"], "allow");
        assert_eq!(policy(&saved.osc7337_config().unwrap(), key), Policy::Allow);
        other
            .update_settings(|s| {
                let cfg = s.extras.get_mut("externalEditor").unwrap();
                cfg["defaultTrustPolicy"] = json!("allow");
                cfg["trustedHosts"][key] = json!("deny");
            })
            .unwrap();
        let config = runtime.osc7337_config().unwrap();
        assert_eq!(policy(&config, key), Policy::Deny);
        assert_eq!(policy(&config, "host:unknown"), Policy::Allow);
        assert!(runtime.trust_osc7337_host(key).is_err());
        other
            .update_settings(|s| {
                s.extras.get_mut("externalEditor").unwrap()["terminalRequestsEnabled"] =
                    json!(false)
            })
            .unwrap();
        assert_eq!(
            policy(&runtime.osc7337_config().unwrap(), "host:other"),
            Policy::Deny
        );
        assert!(runtime.trust_osc7337_host("host:other").is_err());
    }
}
