use crate::models::{Host, HostProtocol, PluginConnectionConfig};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

mod schema;
pub use schema::{configuration_matches_schema, valid_configuration_schema};

pub fn valid_credential_id(id: &str) -> bool {
    (16..=256).contains(&id.encode_utf16().count())
        && !id.contains('\0')
}

pub fn credential_available(id: &str, value: Option<&str>) -> bool {
    valid_credential_id(id)
        && value.is_some_and(|s| !s.is_empty() && s.len() <= 64 * 1024)
        && !crate::credentials::is_encrypted_credential_placeholder(value)
}

static CONTRIBUTION_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)+\.[A-Za-z][A-Za-z0-9_-]*(?:\.[A-Za-z][A-Za-z0-9_-]*)*$"
).unwrap()
});

fn valid_id(id: &str) -> bool {
    id.len() <= 192 && CONTRIBUTION_ID.is_match(id)
}

pub fn provider_id(protocol: Option<&HostProtocol>) -> Option<&str> {
    protocol?
        .as_str()
        .strip_prefix("plugin:")
        .filter(|id| valid_id(id))
}

fn safe_value(value: &Value, depth: usize, entries: &mut usize) -> bool {
    *entries += 1;
    if depth > 32 || *entries > 4096 {
        return false;
    }
    match value {
        Value::Array(a) => a.iter().all(|v| safe_value(v, depth + 1, entries)),
        Value::Object(o) => o.iter().all(|(key, v)| {
            !key.is_empty()
                && key.encode_utf16().count() <= 256
                && !matches!(key.as_str(), "__proto__" | "prototype" | "constructor")
                && safe_value(v, depth + 1, entries)
        }),
        _ => true,
    }
}

pub fn sanitize(
    protocol: &str,
    mut config: PluginConnectionConfig,
) -> Option<PluginConnectionConfig> {
    if !valid_id(&config.provider_id)
        || protocol.strip_prefix("plugin:") != Some(config.provider_id.as_str())
        || !safe_value(&config.configuration, 0, &mut 0)
        || serde_json::to_vec(&config.configuration).ok()?.len() > 128 * 1024
    {
        return None;
    }
    config.authentication_provider_id = config.authentication_provider_id.filter(|id| valid_id(id));
    config.credential_id = config
        .credential_id
        .filter(|id| valid_credential_id(id));
    config.extras.clear();
    Some(config)
}

/// Strip hidden built-in connection settings while preserving all unrelated imported fields.
pub fn strip_builtin_fields(host: &mut Host) {
    host.port = None;
    host.identity_id = None;
    host.identity_file_id = None;
    host.identity_file_paths = None;
    host.password = None;
    host.totp = None;
    host.save_password = None;
    host.auth_method = None;
    host.auth_policy_version = None;
    host.requires_mfa = None;
    host.use_ssh_agent = None;
    host.identity_agent = None;
    host.identities_only = None;
    host.agent_forwarding = None;
    host.x11_forwarding = None;
    host.proxy_profile_id = None;
    host.proxy_config = None;
    host.host_chain = None;
    host.mosh_enabled = None;
    host.mosh_server_path = None;
    host.et_enabled = None;
    host.et_port = None;
    host.telnet_port = None;
    host.telnet_enabled = None;
    host.telnet_identity_id = None;
    host.telnet_username = None;
    host.telnet_password = None;
    host.serial_config = None;
    host.rdp_config = None;
    host.vnc_config = None;
    host.sftp_sudo = None;
    host.legacy_algorithms = None;
    host.skip_ecdsa_host_key = None;
    host.algorithms = None;
    host.keepalive_interval = None;
    host.keepalive_count_max = None;
    host.keepalive_override = None;
    host.ssh_tcp_connect_timeout_seconds = None;
    host.ssh_auth_ready_timeout_seconds = None;
    for key in [
        "addKeysToAgent",
        "useKeychain",
        "proxy",
        "protocols",
        "singleChannelSsh",
        "gpuiHostPassword",
        "gpuiTelnetPassword",
        "gpuiHostProxyPassword",
    ] {
        host.extras.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plugin_configurations_enforce_original_names_size_depth_and_credential_references() {
        let provider = "io.example.profile.ssh-v2";
        let protocol = format!("plugin:{provider}");
        let make = |configuration| PluginConnectionConfig {
            provider_id: provider.to_owned(),
            configuration,
            authentication_provider_id: Some("malformed".into()),
            credential_id: Some("short".into()),
            extras: Default::default(),
        };
        let sanitized = sanitize(
            &protocol,
            make(json!({"slot":1,"names":["Beijing","Paris"]})),
        )
        .unwrap();
        assert!(
            sanitized.credential_id.is_none() && sanitized.authentication_provider_id.is_none()
        );
        assert!(sanitize("plugin:io.example.other", make(json!(null))).is_none());
        for key in ["", "prototype", "constructor", "__proto__"] {
            assert!(sanitize(&protocol, make(json!({key: true}))).is_none());
        }
        assert!(sanitize(&protocol, make(json!("b".repeat(128 * 1024 - 2)))).is_some());
        assert!(sanitize(&protocol, make(json!("b".repeat(128 * 1024 - 1)))).is_none());
        assert!(sanitize(&protocol, make(json!(vec![false; 4095]))).is_some());
        assert!(sanitize(&protocol, make(json!(vec![false; 4096]))).is_none());
        let mut nested = json!(1);
        for _ in 0..32 {
            nested = json!([nested]);
        }
        assert!(sanitize(&protocol, make(nested.clone())).is_some());
        assert!(sanitize(&protocol, make(json!([nested]))).is_none());
    }
}
