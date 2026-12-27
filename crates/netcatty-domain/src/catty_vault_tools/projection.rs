//! Keep the agent's mutation replies and read-only views on the same allowlist.
use super::*;
const GROUP_FIELDS: &[&str] = &[
    "path",
    "order",
    "username",
    "authMethod",
    "identityId",
    "port",
    "protocol",
    "deviceType",
    "agentForwarding",
    "proxyProfileId",
    "directProxy",
    "hostChain",
    "startupCommandRunMode",
    "loginScriptId",
    "legacyAlgorithms",
    "skipEcdsaHostKey",
    "algorithms",
    "charset",
    "moshEnabled",
    "moshServerPath",
    "etEnabled",
    "etPort",
    "telnetEnabled",
    "telnetPort",
    "telnetIdentityId",
    "telnetUsername",
    "theme",
    "themeOverride",
    "fontFamily",
    "fontFamilyOverride",
    "fontSize",
    "fontSizeOverride",
    "fontWeight",
    "fontWeightOverride",
    "backspaceBehavior",
];
fn pick(value: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|&key| Some((key.to_string(), value.get(key)?.clone())))
            .collect(),
    )
}
pub fn sanitize(value: &mut Value) {
    match value {
        Value::Array(rows) => rows.iter_mut().for_each(sanitize),
        Value::Object(obj) => {
            obj.retain(|key, _| {
                let normalized = key.replace(['_', '-'], "").to_ascii_lowercase();
                !normalized.contains("password")
                    && !normalized.contains("passphrase")
                    && !normalized.contains("privatekey")
                    && !matches!(
                        normalized.as_str(),
                        "totp"
                            | "secret"
                            | "token"
                            | "apikey"
                            | "accesstoken"
                            | "refreshtoken"
                            | "credential"
                    )
                    || key == "savePassword"
            });
            if obj
                .get("name")
                .or_else(|| obj.get("key"))
                .and_then(Value::as_str)
                .is_some_and(|n| {
                    let n = n.to_ascii_uppercase();
                    [
                        "PASSWORD",
                        "PASSPHRASE",
                        "PRIVATE_KEY",
                        "SECRET",
                        "TOKEN",
                        "API_KEY",
                    ]
                    .iter()
                    .any(|word| n.contains(word))
                })
            {
                obj.remove("value");
            }
            obj.values_mut().for_each(sanitize);
        }
        _ => {}
    }
}

pub fn group_summary(config: &GroupConfig) -> Value {
    let raw = serde_json::to_value(config).unwrap_or(Value::Null);
    let mut defaults = pick(&raw, GROUP_FIELDS);
    if let Some(proxy) = raw.get("proxyConfig").filter(|v| !v.is_null()) {
        defaults["proxyConfig"] = pick(proxy, &["type", "host", "port", "identityId", "username"]);
    }
    sanitize(&mut defaults);
    defaults
}

use crate::host_tree::{DeviceClass, LINUX_DISTRO_OPTIONS, classify_distro_id, normalize_distro_id};
fn os(host: &Host) -> &str {
    if host
        .protocol
        .as_ref()
        .is_some_and(|p| p.as_str() == "local")
    {
        return &host.os;
    }
    let selected = host
        .os_override
        .as_deref()
        .filter(|s| {
            matches!(
                *s,
                "auto" | "windows" | "macos" | "linux" | "freebsd" | "unknown"
            )
        })
        .unwrap_or_else(|| {
            if matches!(host.os.as_str(), "macos" | "windows") {
                &host.os
            } else {
                "auto"
            }
        });
    if selected != "auto" {
        return selected;
    }
    if host.device_type.as_deref() == Some("network")
        || classify_distro_id(host.distro.as_deref()) == DeviceClass::NetworkDevice
    {
        return "unknown";
    }
    let distro = normalize_distro_id(host.distro.as_deref());
    match distro {
        "windows" | "macos" | "freebsd" => distro,
        d if LINUX_DISTRO_OPTIONS.contains(&d) => "linux",
        _ => "unknown",
    }
}
pub fn host_metadata(mut effective: Host) -> Value {
    let os = os(&effective).to_owned();
    effective.password = None;
    effective.telnet_password = None;
    effective.totp = None;
    effective.extras.clear();
    if let Some(proxy) = &mut effective.proxy_config {
        proxy.password = None;
    }
    let mut row = serde_json::to_value(&effective).unwrap_or_else(|_| Value::Object(serde_json::Map::new()));
    sanitize(&mut row);
    row["os"] = Value::String(os);
    row
}
