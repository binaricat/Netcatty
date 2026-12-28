//! A local upgrade already speaks the native Host and GroupConfig schema.
//! Keep credential opening in first_run and check routing before normalization
//! can discard an unrecognized proxy, jump or connection type.
use super::{GroupConfig, HashSet, Host, Value, local_shell, routes, valid_reference_path};
use crate::models::BuiltInHostProtocol;

pub(super) fn valid_route(row: &Value, group: bool, proxies: &HashSet<&str>) -> bool {
    if !row.is_object() {
        return false;
    }
    if row["protocol"] == "local" {
        return !group && local_shell(row, std::env::consts::OS);
    }
    let sealed_or_empty = |value: &Value| {
        value.is_null()
            || value == ""
            || value.as_str().is_some_and(|s| s.starts_with("enc:v1:"))
    };
    (row["proxyConfig"].is_null() || routes::proxy(&row["proxyConfig"]))
        && (row["proxyProfileId"].is_null()
            || row["proxyProfileId"]
                .as_str()
                .is_some_and(|id| proxies.contains(id)))
        && (row["hostChain"].is_null() || row["hostChain"]["hostIds"].is_array())
        && (row["identityFilePaths"].is_null()
            || row["identityFilePaths"].as_array().is_some_and(|paths| {
                paths
                    .iter()
                    .all(|p| p.as_str().is_some_and(valid_reference_path))
            }))
        && (row["serialConfig"].is_null() || row["protocol"] == "serial")
        && sealed_or_empty(&row["password"])
        && sealed_or_empty(&row["telnetPassword"])
        && (row["totp"].is_null()
            || row["totp"]["uri"] == ""
            || row["totp"]["uri"]
                .as_str()
                .is_some_and(|s| s.starts_with("enc:v1:")))
        && (row["sftpSudo"].is_null() || row["sftpSudo"].is_boolean())
        && (row["sshInputCompatibility"].is_null() || row["sshInputCompatibility"].is_boolean())
        && (row["externalEditorShellIntegration"].is_null()
            || row["externalEditorShellIntegration"].is_boolean())
}

pub(super) fn valid_group(group: &GroupConfig) -> bool {
    group.protocol.as_ref().is_none_or(|p| {
        !matches!(
            p.built_in(),
            None | Some(BuiltInHostProtocol::Local | BuiltInHostProtocol::Serial)
        )
    }) && group
        .extras
        .iter()
        .all(|(k, v)| k == "singleChannelSsh" || v.is_null())
        && group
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Companion {
    protocol: BuiltInHostProtocol,
    port: Option<std::num::NonZeroU16>,
    enabled: Option<bool>,
    theme: Option<String>,
    mosh_server_path: Option<String>,
    et_port: Option<std::num::NonZeroU16>,
}

fn companion(entry: &Value) -> bool {
    use serde::Deserialize;
    Companion::deserialize(entry).is_ok_and(|entry| {
        !matches!(
            entry.protocol,
            BuiltInHostProtocol::Local | BuiltInHostProtocol::Serial
        )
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
    host.protocol
        .as_ref()
        .is_none_or(|p| p.built_in().is_some())
        && host.plugin_connection.is_none()
        && host.local_shell.is_none()
        && host.local_shell_args.is_none()
        && host.local_shell_name.is_none()
        && host.local_shell_icon.is_none()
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
                    "keywordHighlightEnabled" => value.is_boolean(),
                    "keywordHighlightRules" => value.is_array(),
                    "protocols" => value
                        .as_array()
                        .is_some_and(|rows| rows.iter().all(companion)),
                    _ => false,
                }
        })
}
