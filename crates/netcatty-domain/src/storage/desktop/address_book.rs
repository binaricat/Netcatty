//! Import self-contained Electron connections into a new native profile.
//! Reject an entire dependency branch when a parent cannot be represented.
//! Stripping just a proxy, jump host or login policy can change the destination.
pub(super) mod forwards;
mod routes;
mod same_profile;
#[cfg(any(windows, target_os = "linux"))]
pub(super) use same_profile::metadata;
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

pub(super) fn project_unresolved(payload: &mut SyncPayload, rows: &[Value]) {
    for mut host in recovery_hosts(rows, &payload.hosts) {
        let mut fields = host.extras.remove("recoveryFields").unwrap_or_default();
        host.proxy_profile_id = fields["proxyProfileId"].as_str().map(str::to_owned);
        host.host_chain = serde_json::from_value(fields["hostChain"].clone()).ok();
        crate::models::sync::legacy_rows::port(&mut fields, "port");
        for key in ["gpuiInvalidPort", crate::models::sync::legacy_rows::STRING_PORT] {
            if let Some(value) = fields.get(key) { host.extras.insert(key.into(), value.clone()); }
        }
        host.port = fields.get("port").map(|v| v.as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(0));
        host.extras.insert("gpuiUnverifiedHost".into(), true.into());
        host.apply_local_host_defaults();
        payload.hosts.push(host);
    }
    payload.refresh_desktop_routes();
}

// The executable graph must never double as the list of visible hosts. Keep
// untrusted route text in the editor only; never copy a credential or a slot.
pub(super) fn recovery_hosts(rows: &[Value], accepted: &[Host]) -> Vec<Host> {
    let active: HashSet<_> = accepted.iter().map(|h| h.id.as_str()).collect();
    let duplicates = routes::duplicates(rows);
    let mut reserved: HashSet<_> = rows.iter().filter_map(|r| r["id"].as_str().map(str::to_owned)).collect();
    let mut drafts = Vec::new();
    for row in rows {
        let text = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
        let mut id = text("id");
        if active.contains(id.as_str()) || (text("hostname").trim().is_empty() && text("label").trim().is_empty()) { continue; }
        if id.trim().is_empty() || duplicates.contains(&id) {
            let digest = backup_codec::digest(row.to_string().as_bytes());
            let stem = Uuid::from_bytes(digest[..16].try_into().unwrap());
            let mut index = 0;
            loop {
                id = format!("recovery-{stem}-{index}");
                if reserved.insert(id.clone()) { break; }
                index += 1;
            }
        }
        let mut host = Host {
            id, label: text("label"), hostname: text("hostname"), username: text("username"),
            group: row["group"].as_str().map(str::to_owned),
            notes: row["notes"].as_str().map(str::to_owned),
            tags: row["tags"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
            ..Default::default()
        };
        host.extras.insert("recoveryFields".into(), Host::recovery_fields(row));
        drafts.push(host);
    }
    drafts
}

/// Apply only explicit corrections to the unique original, never construct a
/// connection from the lossy display projection. Callers revalidate the graph.
#[cfg(target_os = "macos")]
pub(super) fn apply_repair(row: &mut Value, draft: &Host) -> bool {
    let Some(fields) = draft.extras.get("recoveryFields") else { return false };
    let mut original = Host::recovery_fields(row);
    let address = row["hostname"].as_str().unwrap_or_default();
    if row["id"] != draft.id || draft.id.trim().is_empty()
        || (!row["protocol"].is_null() && row["protocol"] != "ssh")
        || draft.hostname.is_empty() || draft.hostname.chars().any(|c| c.is_whitespace() || c.is_control())
        || (!address.is_empty() && address != draft.hostname)
        || row["username"].as_str().unwrap_or_default() != draft.username
        || !Host::valid_recovery_edit(&original, fields)
    { return false; }
    if address.is_empty() && ["password", "identityId", "identityFileId", "identityFilePaths", "totp", "group"]
        .iter().any(|&k| !row[k].is_null() && row[k] != "") { return false; }
    let port_changed = original["port"] != fields["port"];
    if port_changed {
        if row["port"].as_u64().is_some_and(|p| (1..=65535).contains(&p))
            || !fields["port"].as_u64().is_some_and(|p| (1..=65535).contains(&p))
        { return false; }
        original["port"] = fields["port"].clone();
    }
    if original != *fields || (!port_changed && !address.is_empty()) { return false; }
    if port_changed { row["port"] = fields["port"].clone(); }
    row["hostname"] = json!(draft.hostname);
    row["label"] = json!(draft.label);
    row["tags"] = json!(draft.tags);
    row["notes"] = json!(draft.notes);
    true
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
// shell and the user's startup command. Network hosts and portable imports
// cannot acquire a local launch target through this path.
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
                "localShell" | "localShellArgs" | "localStartDir" => true,
                // Electron v1.2.4 applies these fixed local-host UI normalization values
                // after creation. They are not SSH credentials or routing policy.
                "authPolicyVersion" => value == 1,
                // The old getHostOsSelection returns auto for a newly created
                // Linux host, while Windows/macOS persist the matching OS.
                "osOverride" => value == os || (os == "linux" && value == "auto"),
                "distro" => value == "",
                "startupCommand" => value.as_str().is_some_and(|cmd| {
                    cmd.is_empty() || (os == current_os && !cmd.contains('\0'))
                }),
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
    // A saved shell may use its discovery ID or its installed path.
    let program = if os == "windows" {
        shell.strip_suffix(".exe").unwrap_or(shell)
    } else {
        ["/bin/", "/usr/bin/", "/usr/local/bin/", "/opt/homebrew/bin/"]
            .iter().find_map(|prefix| shell.strip_prefix(prefix)).unwrap_or(shell)
    };
    let stock_args = match (os, program) {
        (_, "") => shell.is_empty() && args.is_empty(),
        ("windows", "cmd") => args.is_empty(),
        ("windows", id) if id.starts_with("wsl-") => matches!(args, [flag, name]
            if flag == "-d" && name.as_str().is_some_and(|s| !s.is_empty() && !s.starts_with('-') && !s.chars().any(char::is_control))),
        ("windows", "powershell" | "pwsh") => args.is_empty() || args == [Value::from("-NoLogo")],
        ("windows", "git-bash" | "cygwin") => {
            args.is_empty() || args == [Value::from("--login"), Value::from("-i")]
        }
        ("linux" | "macos", "bash" | "zsh" | "fish" | "ksh" | "sh" | "dash" | "tcsh" | "csh" | "nu" | "pwsh") => {
            args.is_empty() || args == [Value::from("-l")] || args == [Value::from("-i")]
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
                "protocols" => !group && v.as_array().is_some_and(|rows| {
                    rows.iter().all(|row| same_profile::companion(row, false))
                }),
                // EnvVar has no flattened extras. Do not silently discard fields.
                "environmentVariables" => v.as_array().is_some_and(|rows| {
                    rows.iter().all(|row| row.as_object().is_some_and(|fields| {
                        fields.len() == 2 && row["name"].is_string() && row["value"].is_string()
                    }))
                }),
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
                "sftpSudo" | "externalEditorShellIntegration" => !group && v == false,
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

#[cfg(any(test, windows, target_os = "linux"))]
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
pub(super) fn transfer_same_profile(
    payload: &mut SyncPayload, hosts: Vec<Value>, configs: Vec<Value>, groups: Vec<String>,
    profiles: Vec<Value>, global_proxy: Option<&str>,
) -> DesktopImport {
    transfer_checked(payload, hosts, configs, groups, profiles, global_proxy, true)
}

// Credential recovery may have removed a profile, identity or jump. Recheck
// the decrypted graph before clearing a missing default or importing rules.
pub(super) fn retain_resolved(payload: &mut SyncPayload, global_proxy: Option<&str>) {
    let identities: HashSet<_> = payload.identities.iter()
        .filter(|i| !i.username.trim().is_empty())
        .filter(|i| i.password.as_deref().is_some_and(|p| !p.is_empty()))
        .map(|i| i.id.as_str())
        .collect();
    let usable = |proxy: &crate::models::ProxyConfig| {
        proxy.identity_id.as_deref()
            .is_none_or(|id| id.is_empty() || identities.contains(id))
    };
    payload.proxy_profiles.retain(|profile| usable(&profile.config));
    let profiles: HashSet<_> = payload.proxy_profiles.iter().map(|p| p.id.as_str()).collect();
    let missing_global = global_proxy.is_some_and(|id| !profiles.contains(id));
    let resolved = |id: Option<&str>, inline: Option<&crate::models::ProxyConfig>| {
        id.is_none_or(|id| id.is_empty() || profiles.contains(id)) && inline.is_none_or(usable)
    };
    let mut blocked: HashSet<_> = payload.group_configs.iter()
        .filter(|g| !resolved(g.proxy_profile_id.as_deref(), g.proxy_config.as_ref()))
        .map(|g| g.path.clone())
        .collect();
    payload.group_configs.retain(|g| !under(&g.path, &blocked));
    payload.hosts.retain(|host| {
        resolved(host.proxy_profile_id.as_deref(), host.proxy_config.as_ref())
            && !under(host.group.as_deref().unwrap_or_default(), &blocked)
            && (!missing_global || routes::independent_of_default(host, &payload.group_configs))
    });
    routes::retain_complete(&mut payload.hosts, &mut payload.group_configs, &mut blocked);
    payload.custom_groups.retain(|path| !under(path, &blocked));
}

fn transfer_checked(
    payload: &mut SyncPayload, hosts: Vec<Value>, configs: Vec<Value>, groups: Vec<String>,
    profiles: Vec<Value>, global_proxy: Option<&str>, same_profile: bool,
) -> DesktopImport {
    // A missing collection is empty. A present but unreadable collection is
    // represented by [null]: no grouped host has a known inheritance path.
    let unknown_groups = same_profile && matches!(configs.as_slice(), [Value::Null]);
    let profile_count = profiles.len();
    let mut profiles = profiles;
    if same_profile {
        for profile in &mut profiles {
            if let Some(config) = profile.get_mut("config") { crate::models::sync::legacy_rows::proxy(config); }
            same_profile::repair_metadata(profile, Some("updatedAt"));
        }
    }
    payload.proxy_profiles = routes::profiles(profiles, same_profile);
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
    // Some("") deliberately fails closed for an unreadable default setting.
    let missing_global = global_proxy.is_some_and(|id| !payload.proxy_profiles.iter().any(|p| {
        p.id == id && !crate::models::sync::legacy_rows::invalid(&p.config)
    }));
    let total = hosts.len();
    let config_count = configs.len();
    let mut blocked = HashSet::new();
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for mut item in configs {
        if same_profile {
            crate::models::sync::legacy_rows::numeric_port(&mut item, "port");
            if let Some(config) = item.get_mut("proxyConfig") { crate::models::sync::legacy_rows::proxy(config); }
        }
        if same_profile { same_profile::repair_options(&mut item, true); }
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
    candidates.retain(|cfg| !under(&cfg.path, &blocked));
    let duplicates = routes::duplicates(&hosts);
    let mut imported = Vec::new();
    let mut repaired_hosts = HashSet::new();
    for mut item in hosts {
        if same_profile {
            crate::models::sync::legacy_rows::host(&mut item);
        }
        let repaired = same_profile && same_profile::repair_options(&mut item, false);
        if !accepts(&item, false) {
            continue;
        }
        let serial = item["protocol"] == "serial";
        crate::models::normalize_serial_port(&mut item);
        if !same_profile {
            crate::models::discard_invalid_icon_values(&mut item);
        }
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
            || (!path.is_empty() && (unknown_groups || !canonical(path) || under(path, &blocked)))
            || (missing_global && !routes::independent_of_default(&host, &candidates))
        {
            continue;
        }
        if repaired {
            repaired_hosts.insert(host.id.clone());
        }
        host.apply_local_host_defaults();
        imported.push(host);
    }
    routes::retain_complete(&mut imported, &mut candidates, &mut blocked);
    // Count a partial row once even if later pruned by a dependency.
    let mut report = DesktopImport {
        skipped_forwards: 0,
        skipped_proxies: profile_count - payload.proxy_profiles.len()
            + usize::from(same_profile && missing_global),
        imported_hosts: imported.len(),
        skipped_hosts: total - imported.iter().filter(|h| !repaired_hosts.contains(&h.id)).count(),
        skipped_group_configs: config_count - candidates.len(),
    };
    let mut unique = HashSet::new();
    let group_count = groups.len();
    payload.custom_groups = groups
        .into_iter()
        .filter(|path| canonical(path) && !under(path, &blocked) && unique.insert(path.clone()))
        .collect();
    if same_profile {
        report.skipped_group_configs += group_count - payload.custom_groups.len();
    }
    payload.group_configs = candidates;
    payload.hosts = imported;
    if same_profile { payload.refresh_desktop_routes(); }
    report
}
