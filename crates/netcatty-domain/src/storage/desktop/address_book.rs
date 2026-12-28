//! Import self-contained Electron connections into a new native profile.
//! Reject an entire dependency branch when a parent cannot be represented.
//! Stripping just a proxy, jump host or login policy can change the destination.
pub(super) mod forwards;
mod routes;
mod same_profile;
#[cfg(test)]
mod tests;
use super::*;
use crate::host_tree::normalize_group_path;
use crate::models::{GroupConfig, Host};
use std::collections::HashSet;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DesktopImport {
    pub imported_hosts: usize,
    pub skipped_hosts: usize,
    pub skipped_group_configs: usize,
    pub skipped_proxies: usize,
    pub skipped_forwards: usize,
}

fn desktop_options(value: &Value, rdp: bool) -> bool {
    value.as_object().is_some_and(|fields| {
        fields.iter().all(|(name, v)| {
            if v.is_null() {
                return true;
            }
            match name.as_str() {
                "enabled" | "defaultConnect" | "port" | "username" | "useHostCredentials"
                | "tunnelViaHostSsh" | "tunnelTargetHost" | "clipboardSync" => true,
                "domain"
                | "resolutionMode"
                | "multiMonitorMode"
                | "width"
                | "height"
                | "colorDepth"
                | "audioEnabled"
                | "clipboardFilesEnabled" => rdp,
                "ignoreCertErrors" | "remoteApplicationMode" => rdp && v == false,
                "scalingMode" | "quality" | "compressionLevel" | "viewOnly" | "sharedSession"
                | "showRemoteCursor" => !rdp,
                _ => false,
            }
        })
    })
}

pub(super) fn valid_reference_path(path: &str) -> bool {
    !path.trim().is_empty() && !path.contains(['\0', '\r', '\n'])
}

// The Electron Vault local-shell factory is a different connection type from
// SSH to localhost. Same-account migration can preserve a known interactive
// shell, but must never admit arbitrary executables, executable arguments or
// startup commands through the network-host allowlist.
fn local_shell(record: &Value, current_os: &str) -> bool {
    let Some(fields) = record.as_object() else {
        return false;
    };
    if record["hostname"] != "localhost" || record["username"] != "" {
        return false;
    }
    let Some(os) = record["os"].as_str() else {
        return false;
    };
    if !matches!(os, "windows" | "linux" | "macos") {
        return false;
    }
    if !fields.iter().all(|(name, value)| {
        value.is_null()
            || match name.as_str() {
                "id" | "label" | "hostname" | "username" | "group" | "os" | "protocol"
                | "localShellName" | "localShellIcon" | "notes" => {
                    value.as_str().is_some_and(|s| !s.contains('\0'))
                }
                "tags" | "createdAt" | "pinned" | "lastConnectedAt" | "order" => true,
                "keywordHighlightEnabled" => value.is_boolean(),
                "keywordHighlightRules" => value.is_array(),
                "localShell" | "localShellArgs" | "localStartDir" => true,
                // Electron v1.2.4 applies these fixed local-host UI normalization values
                // after creation. They are not SSH credentials or routing policy.
                "authPolicyVersion" => value == 1,
                // The old getHostOsSelection returns auto for a newly created
                // Linux host, while Windows/macOS persist the matching OS.
                "osOverride" => value == os || (os == "linux" && value == "auto"),
                "distro" => value == "",
                "startupCommand" => value == "",
                _ => false,
            }
    }) {
        return false;
    }
    let shell = match fields.get("localShell") {
        None | Some(Value::Null) => "",
        Some(Value::String(s)) => s,
        _ => return false,
    };
    if !shell.is_empty() && os != current_os {
        return false;
    }
    let args = match fields.get("localShellArgs") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(args)) => args.as_slice(),
        _ => return false,
    };
    let stock_args = match (os, shell) {
        (_, "") | ("windows", "cmd") => args.is_empty(),
        ("windows", "powershell" | "pwsh") => args.is_empty() || args == [Value::from("-NoLogo")],
        ("windows", "git-bash" | "cygwin") => {
            args.is_empty() || args == [Value::from("--login"), Value::from("-i")]
        }
        ("linux" | "macos", "bash" | "zsh" | "fish" | "ksh" | "sh") => {
            args.is_empty() || args == [Value::from("-l")]
        }
        _ => false,
    };
    stock_args
        && match fields.get("localStartDir") {
            None | Some(Value::Null) => true,
            Some(Value::String(dir)) => {
                (dir.is_empty() || dir == "~" || os == current_os) && safe_local_directory(dir, os)
            }
            _ => false,
        }
}

fn safe_local_directory(dir: &str, os: &str) -> bool {
    if dir.is_empty() || dir == "~" {
        return true;
    }
    if dir.trim() != dir
        || dir.chars().any(char::is_control)
        || dir.split(['/', '\\']).any(|part| part == "..")
    {
        return false;
    }
    if os == "windows"
        && dir
            .split(['/', '\\'])
            .any(|part| part.ends_with(['.', ' ']) || part.contains(['"', '<', '>', '|', '?', '*']))
    {
        return false;
    }
    if let Some(rest) = dir.strip_prefix("~/").or_else(|| dir.strip_prefix("~\\")) {
        return !rest.starts_with(['/', '\\']) && !rest.contains(':');
    }
    if os == "windows" {
        let bytes = dir.as_bytes();
        // Local drive-absolute only: no device namespace, UNC, drive-relative
        // paths, or alternate data streams.
        bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\')
            && !dir[2..].contains(':')
    } else {
        dir.starts_with('/') && !dir.starts_with("//")
    }
}

// External backups can come from another device. Restrict them independently
// of the wire-compatible same-account reader.
fn portable(record: &Value, group: bool, proxies: &HashSet<&str>) -> bool {
    record.as_object().is_some_and(|fields| {
        fields.iter().all(|(name, v)| {
            if v.is_null() {
                return true;
            }
            match name.as_str() {
                "path" => group,
                "totp" => !group
                    && (v["uri"] == ""
                        || v["uri"].as_str().is_some_and(|s| s.starts_with("enc:v1:"))),
                "proxyConfig" => routes::proxy(v),
                "proxyProfileId" => v.as_str().is_some_and(|id| proxies.contains(id)),
                "hostChain" => v
                    .as_object()
                    .is_some_and(|map| map.len() == 1 && v["hostIds"].is_array()),
                "username" | "port" | "deviceType" | "order" | "notes" | "savePassword"
                | "directProxy" | "charset" | "telnetEnabled" | "telnetPort" | "telnetUsername"
                | "theme" | "themeOverride" | "fontFamily" | "fontFamilyOverride" | "fontSize"
                | "fontSizeOverride" | "fontWeight" | "fontWeightOverride"
                | "backspaceBehavior" | "moshEnabled" | "moshPorts" | "etEnabled" | "etPort" => {
                    true
                }
                "serialConfig" => !group && record["protocol"] == "serial",
                "protocol" if v == "serial" => !group,
                "protocol" => matches!(
                    v.as_str(),
                    Some("ssh" | "telnet" | "mosh" | "et" | "rdp" | "vnc")
                ),
                "authMethod" => matches!(v.as_str(), Some("auto" | "password" | "key" | "certificate")),
                "identityId" | "telnetIdentityId" | "identityFileId" => v.is_string(),
                "agentForwarding" | "x11Forwarding" | "legacyAlgorithms" | "skipEcdsaHostKey" => {
                    v == false
                }
                "password" | "telnetPassword" => v == "" || v.as_str().is_some_and(|s| s.starts_with("enc:v1:")),
                "startupCommand" => v == "",
                "keywordHighlightEnabled" => !group && v.is_boolean(),
                "keywordHighlightRules" => !group && v.is_array(),
                "rdpConfig" => desktop_options(v, true),
                "vncConfig" => desktop_options(v, false),
                "id"
                | "label"
                | "hostname"
                | "group"
                | "tags"
                | "os"
                | "osOverride"
                | "connectProtocolBehavior"
                | "authPolicyVersion"
                | "requiresMfa"
                | "useSshAgent"
                | "identitiesOnly"
                | "createdAt"
                | "distro"
                | "distroMode"
                | "manualDistro"
                | "iconMode"
                | "iconId"
                | "iconColorMode"
                | "iconColor"
                | "iconColorCustom"
                | "sftpFileProtocol"
                | "sftpEncoding"
                | "sftpBookmarks"
                | "sftpFollowTerminalCwd"
                | "keepaliveInterval"
                | "keepaliveCountMax"
                | "keepaliveOverride"
                | "sshTcpConnectTimeoutSeconds"
                | "sshAuthReadyTimeoutSeconds"
                | "sshInputCompatibility"
                | "showLineTimestamps"
                | "disableDynamicTabTitle"
                | "pinned"
                | "lastConnectedAt" => !group,
                // External backups may not enable host-side privilege escalation
                // or automatic shell integration.
                "sftpSudo" | "externalEditorShellIntegration" => {
                    !group && v.is_boolean() && v == false
                }
                _ => false,
            }
        })
    })
}

fn canonical(path: &str) -> bool {
    !path.is_empty() && !path.chars().any(char::is_control) && normalize_group_path(path) == path
}

fn under(path: &str, paths: &HashSet<String>) -> bool {
    !paths.is_empty()
        && (paths.contains(path)
            || path
                .match_indices('/')
                .any(|(i, _)| paths.contains(&path[..i])))
}

pub(super) fn transfer(
    payload: &mut SyncPayload,
    hosts: Vec<Value>,
    configs: Vec<Value>,
    groups: Vec<String>,
    profiles: Vec<Value>,
    global_proxy: Option<&str>,
) -> DesktopImport {
    transfer_checked(payload, hosts, configs, groups, profiles, global_proxy, false)
}

// First-run migration stays on the original device/account. File references
// are preserved as strings, never opened or executed during the import.
#[cfg(any(target_os = "linux", windows, test))]
pub(super) fn transfer_same_profile(
    payload: &mut SyncPayload, hosts: Vec<Value>, configs: Vec<Value>, groups: Vec<String>,
    profiles: Vec<Value>, global_proxy: Option<&str>,
) -> DesktopImport {
    transfer_checked(payload, hosts, configs, groups, profiles, global_proxy, true)
}

fn transfer_checked(
    payload: &mut SyncPayload, hosts: Vec<Value>, configs: Vec<Value>, groups: Vec<String>,
    profiles: Vec<Value>, global_proxy: Option<&str>, same_profile: bool,
) -> DesktopImport {
    let profile_count = profiles.len();
    payload.proxy_profiles = routes::profiles(profiles);
    let proxies = payload
        .proxy_profiles
        .iter()
        .map(|p| p.id.as_str())
        .collect::<HashSet<_>>();
    let accepts = |item: &Value, group: bool| {
        if same_profile {
            same_profile::valid_route(item, group, &proxies)
        } else {
            portable(item, group, &proxies)
        }
    };
    let missing_global = global_proxy.is_some_and(|id| !proxies.contains(id));
    let total = hosts.len();
    let config_count = configs.len();
    let mut blocked = HashSet::new();
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for item in configs {
        let Some(path) = item["path"].as_str() else {
            continue;
        };
        let key = normalize_group_path(path);
        if !canonical(path) || !seen.insert(key.clone()) || !accepts(&item, true) {
            blocked.insert(key);
            continue;
        }
        match serde_json::from_value::<GroupConfig>(item) {
            Ok(mut config) => {
                if same_profile && !same_profile::valid_group(&config) {
                    blocked.insert(key);
                    continue;
                }
                config.sanitize_for_vault();
                candidates.push(config);
            }
            Err(_) => {
                blocked.insert(key);
            }
        }
    }
    let mut overrides = HashSet::new();
    candidates.retain(|cfg| {
        if under(&cfg.path, &blocked) {
            return false;
        }
        if cfg.direct_proxy == Some(true)
            || cfg.proxy_config.is_some()
            || cfg.proxy_profile_id.is_some()
        {
            overrides.insert(cfg.path.clone());
        }
        true
    });
    let duplicates = routes::duplicates(&hosts);
    let mut imported = Vec::new();
    for mut item in hosts {
        if !accepts(&item, false) {
            continue;
        }
        let serial = item["protocol"] == "serial";
        crate::models::normalize_serial_port(&mut item);
        crate::models::discard_invalid_icon_values(&mut item);
        let Ok(mut host) = serde_json::from_value::<Host>(item) else {
            continue;
        };
        if same_profile && !same_profile::normalize_host(&mut host) {
            continue;
        }
        if serial {
            // Electron mirrors baud in port, including rates above u16::MAX.
            // Use the same legacy fill as the sync reader. Named pipes can contain spaces.
            host = crate::models::sanitize_host(host);
            if !host.serial_config.as_ref().is_some_and(|config| {
                config.baud_rate > 0 && config.path == host.hostname && config.extras.is_empty()
            }) {
                continue;
            }
        }
        let path = host.group.as_deref().unwrap_or_default();
        if host.id.trim().is_empty()
            || duplicates.contains(&host.id)
            || host.hostname.trim().is_empty()
            || host
                .hostname
                .chars()
                .any(|c| (!serial && c.is_whitespace()) || c.is_control())
            || (!path.is_empty() && (!canonical(path) || under(path, &blocked)))
            || (!serial
                && missing_global
                && host.direct_proxy != Some(true)
                && host.proxy_config.is_none()
                && host.proxy_profile_id.is_none()
                && !under(path, &overrides))
        {
            continue;
        }
        host.apply_local_host_defaults();
        imported.push(host);
    }
    routes::retain_complete(&mut imported, &mut candidates, &mut blocked);
    let report = DesktopImport {
        skipped_forwards: 0,
        skipped_proxies: profile_count - payload.proxy_profiles.len(),
        imported_hosts: imported.len(),
        skipped_hosts: total - imported.len(),
        skipped_group_configs: config_count - candidates.len(),
    };
    let mut unique = HashSet::new();
    payload.custom_groups = groups
        .into_iter()
        .filter(|path| canonical(path) && !under(path, &blocked) && unique.insert(path.clone()))
        .collect();
    payload.group_configs = candidates;
    payload.hosts = imported;
    report
}
