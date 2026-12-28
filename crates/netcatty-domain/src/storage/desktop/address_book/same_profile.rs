//! A local upgrade already speaks the native Host and GroupConfig schema.
//! Keep credential opening in first_run and check routing before normalization
//! can discard an unrecognized proxy, jump or connection type.
use super::{local_shell, routes, valid_reference_path, GroupConfig, HashSet, Host, Value};
use crate::models::BuiltInHostProtocol;

// Metadata can be dropped independently. Never use a failed full decode as
// permission to retry without an authentication, routing or execution field.
pub(super) fn repair_metadata(row: &mut Value, timestamp: Option<&str>) {
    let Some(fields) = row.as_object_mut() else { return };
    fields.retain(|key, value| {
        (key != "order" && Some(key.as_str()) != timestamp) || value.is_null() || value.is_i64()
    });
}

// Only lost records (e.g. a bookmark) make a host incomplete. Normalizing
// an obsolete presentation setting does not lose a connection.
pub(super) fn repair_options(row: &mut Value, group: bool) -> bool {
    use serde::Deserialize;
    repair_metadata(row, (!group).then_some("lastConnectedAt"));
    if !group {
        crate::models::discard_invalid_icon_values(row);
    }
    let Some(fields) = row.as_object_mut() else { return false };
    let mut repaired = false;
    fields.retain(|key, value| {
        let keep = match key.as_str() {
            "tags" if !group => value.as_array_mut().is_some_and(|tags| {
                let before = tags.len();
                tags.retain(Value::is_string);
                repaired |= tags.len() != before;
                true
            }),
            "sftpBookmarks" if !group && !value.is_null() => {
                value.as_array_mut().is_some_and(|rows| {
                    let before = rows.len();
                    rows.retain(|r| crate::models::SftpBookmark::deserialize(r).is_ok());
                    repaired |= rows.len() != before;
                    true
                })
            }
            "os" if !group => value.is_string(),
            _ if value.is_null() => true,
            "notes" | "theme" | "fontFamily" => value.is_string(),
            "themeOverride" | "fontFamilyOverride" | "fontSizeOverride" | "fontWeightOverride" => {
                value.is_boolean()
            }
            "fontSize" => value.as_f64().is_some_and(|v| (v as f32).is_finite()),
            "fontWeight" => value.as_u64().is_some_and(|v| u16::try_from(v).is_ok()),
            "createdAt" if !group => value.is_i64(),
            "sftpEncoding" if !group => {
                crate::models::SftpFilenameEncoding::deserialize(&*value).is_ok()
            }
            "sftpFileProtocol" if !group => {
                crate::models::SftpFileProtocol::deserialize(&*value).is_ok()
            }
            "keepaliveInterval"
            | "keepaliveCountMax"
            | "sshTcpConnectTimeoutSeconds"
            | "sshAuthReadyTimeoutSeconds"
                if !group =>
            {
                value.as_u64().is_some_and(|v| u32::try_from(v).is_ok())
            }
            "keepaliveOverride" | "sftpFollowTerminalCwd" if !group => value.is_boolean(),
            "distro" | "distroMode" | "manualDistro" | "osOverride" if !group => value.is_string(),
            "pinned"
            | "showLineTimestamps"
            | "disableDynamicTabTitle"
                if !group =>
            {
                value.is_boolean()
            }
            "keywordHighlightRules" if !group => value.is_array(),
            "keywordHighlightEnabled" if !group => metadata("", value),
            _ => true,
        };
        repaired |= !keep && matches!(key.as_str(), "sftpBookmarks" | "tags" | "notes" | "keywordHighlightRules");
        keep
    });
    repaired
}

// Unknown inert metadata can round-trip through flattened extras. Do not
// accept shadow credential slots, launch hints or alternative route specs.
pub(in crate::storage::desktop) fn metadata(key: &str, value: &Value) -> bool {
    if value.is_null() {
        return true;
    }
    if matches!(key, crate::models::sync::legacy_rows::STRING_PORT | crate::models::sync::legacy_rows::STRING_REMOTE) {
        return value.as_str().is_some_and(|s| s.parse::<u16>().is_ok());
    }
    let lower = key.to_ascii_lowercase().replace(['_', '-'], "");
    if lower.starts_with("script")
        || key.contains("Script")
        || lower.ends_with("script")
        || [
            "gpui",
            "command",
            "exec",
            "shell",
            "startup",
            "autostart",
            "plugin",
            "password",
            "secret",
            "token",
            "credential",
            "privatekey",
            "passphrase",
            "identity",
            "proxy",
            "jump",
            "chain",
            "route",
            "tunnel",
            "redirect",
            "protocol",
            "sudo",
        ]
        .iter()
        .any(|part| lower.contains(part))
    {
        return false;
    }
    match value {
        Value::Object(map) => map.iter().all(|(k, v)| metadata(k, v)),
        Value::Array(items) => items.iter().all(|v| metadata("", v)),
        _ => true,
    }
}

pub(super) fn valid_route(row: &Value, group: bool, proxies: &HashSet<&str>) -> bool {
    if !row.is_object() {
        return false;
    }
    if row["protocol"] == "local" {
        return !group && local_shell(row, std::env::consts::OS);
    }
    (row["proxyConfig"].is_null() || routes::proxy_for(&row["proxyConfig"], true))
        && (row["port"] != 0 || (!group && row.get("gpuiInvalidPort").is_some()))
        && (row["proxyProfileId"].is_null()
            || row["proxyProfileId"]
                .as_str()
                .is_some_and(|id| id.is_empty() || proxies.contains(id)))
        && (row["hostChain"].is_null() || row["hostChain"]["hostIds"].is_array())
        && (row["identityFilePaths"].is_null()
            || row["identityFilePaths"].as_array().is_some_and(|paths| {
                paths
                    .iter()
                    .all(|p| p.as_str().is_some_and(valid_reference_path))
            }))
        && (row["serialConfig"].is_null() || row["protocol"] == "serial")
}

pub(super) fn valid_group(group: &GroupConfig) -> bool {
    group.protocol.as_ref().is_none_or(|p| {
        !matches!(
            p.built_in(),
            None | Some(BuiltInHostProtocol::Local | BuiltInHostProtocol::Serial)
        )
    }) && group.extras.iter().all(|(k, v)| {
        v.is_null()
            || (!matches!(
                k.as_str(),
                "keywordHighlightRules" | "keywordHighlightEnabled" | "totp"
            ) && metadata(k, v))
    }) && group
        .rdp_config
        .as_ref()
        .is_none_or(|cfg| cfg.extras.is_empty())
        && group
            .vnc_config
            .as_ref()
            .is_none_or(|cfg| cfg.extras.is_empty())
        && group
            .host_chain
            .as_ref()
            .is_none_or(|chain| chain.extras.is_empty())
}

// These presentation and companion protocol settings live in Host::extras
// in the native runtime. Do not pass an opaque extension to a future runtime.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Companion {
    protocol: BuiltInHostProtocol,
    port: Option<std::num::NonZeroU16>,
    enabled: Option<bool>,
    theme: Option<String>,
    mosh_server_path: Option<String>,
    et_port: Option<std::num::NonZeroU16>,
    #[serde(flatten)]
    extras: std::collections::BTreeMap<String, Value>,
}

pub(super) fn companion(entry: &Value, same_profile: bool) -> bool {
    use serde::Deserialize;
    Companion::deserialize(entry).is_ok_and(|entry| {
        if matches!(entry.protocol, BuiltInHostProtocol::Local | BuiltInHostProtocol::Serial) {
            return false;
        }
        if same_profile {
            entry.extras.iter().all(|(k, v)| metadata(k, v))
        } else {
            // A backup cannot supply a custom executable or extension fields.
            entry.mosh_server_path.as_deref().is_none_or(str::is_empty) && entry.extras.is_empty()
        }
    })
}

pub(super) fn normalize_host(host: &mut Host) -> bool {
    // In-memory launch hints must not turn a saved host into a deep link.
    host.ephemeral = None;
    host.backed_by_saved_host = None;
    host.auto_open_sftp_panel = None;
    host.extras.remove("isEphemeral");
    host.extras.remove("singleChannelSsh");
    if host
        .protocol
        .as_ref()
        .is_some_and(|p| p.as_str() == "local")
    {
        return true; // already checked by local_shell before decoding
    }
    if let Some(protocol) = host.protocol.as_ref().filter(|p| p.built_in().is_none()) {
        let Some(config) = host.plugin_connection.as_ref() else { return false };
        if crate::plugin_connection::sanitize(protocol.as_str(), config.clone()).as_ref() != Some(config) {
            return false;
        }
        crate::plugin_connection::strip_builtin_fields(host);
    } else if host.plugin_connection.is_some() {
        return false;
    }
    host.local_shell.is_none()
        && host.local_shell_args.is_none()
        && host.local_start_dir.is_none()
        && host
            .host_chain
            .as_ref()
            .is_none_or(|chain| chain.extras.is_empty())
        && host
            .rdp_config
            .as_ref()
            .is_none_or(|cfg| cfg.extras.is_empty())
        && host
            .vnc_config
            .as_ref()
            .is_none_or(|cfg| cfg.extras.is_empty())
        && host.extras.iter().all(|(key, value)| {
            value.is_null()
                || match key.as_str() {
                    "gpuiInvalidPort" => host.port == Some(0) && metadata("", value),
                    "keywordHighlightEnabled" => metadata("", value),
                    "keywordHighlightRules" => value.is_array(),
                    "protocols" => value
                        .as_array()
                        .is_some_and(|rows| rows.iter().all(|row| companion(row, true))),
                    "hostChaining" | "proxy" => value == "",
                    _ => metadata(key, value),
                }
        })
}
