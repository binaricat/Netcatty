//! Build host mutations on a provisional snapshot. Only the runtime persists credentials.
use super::*;
use crate::host_tree::{
    find_host_delete_jump_reference_error, find_vault_group_config_jump_reference,
    normalize_group_target_path, resolve_effective_host,
};
use crate::models::{
    EnvVar, HostAuthMethod, HostChainConfig, HostProtocol, IdentityAuthMethod, MultiLineRunMode,
};
use std::collections::HashSet;
mod auth;
mod create;
mod serial;
mod settings;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct HostChanges {
    pub reply: Value,
    pub copy_identity_password: Option<String>,
    pub passphrases: Vec<(String, String)>,
    pub changed: bool,
}

fn flag(v: &Value) -> Option<bool> {
    if let Some(b) = v.as_bool() {
        return Some(b);
    }
    match v.as_str()?.trim().to_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}
fn port(v: &Value) -> Option<u16> {
    if let Some(n) = v.as_f64() {
        return (n.fract() == 0. && (1.0..=65535.0).contains(&n)).then_some(n as u16);
    }
    let s = v.as_str()?.trim();
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|n| *n > 0)
}
fn safe(raw: &str, key: &str) -> Result<(), String> {
    if raw.contains(['\r', '\n', '\0']) {
        return Err(format!("{key} must not contain line breaks or null bytes."));
    }
    Ok(())
}
fn field<'a>(a: &'a Value, key: &str) -> Result<&'a str, String> {
    a[key]
        .as_str()
        .ok_or_else(|| format!("{key} must be a string."))
}
fn group(s: &str) -> Option<String> {
    let path = normalize_group_target_path(s);
    (!path.is_empty()).then_some(path)
}
fn tags(v: &Value) -> Result<Vec<String>, String> {
    let parsed;
    let list = match v {
        Value::Null => return Ok(vec![]),
        Value::Array(a) => a,
        Value::String(s) => {
            parsed = if s.trim().starts_with('[') {
                serde_json::from_str::<Vec<Value>>(s)
                    .map_err(|_| "tags must be a valid JSON array.")?
            } else {
                s.split([',', ';', '，']).map(Value::from).collect()
            };
            &parsed
        }
        _ => return Err("tags must be an array or comma-separated string.".into()),
    };
    let mut seen = HashSet::new();
    Ok(list
        .iter()
        .map(|v| text(v).trim().to_owned())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect())
}
fn kind(h: &Host) -> &str {
    h.protocol
        .as_ref()
        .map(HostProtocol::as_str)
        .unwrap_or("ssh")
}
fn default_port(proto: &str) -> u16 {
    match proto {
        "telnet" => 23,
        "rdp" => 3389,
        "vnc" => 5900,
        _ => 22,
    }
}
fn protocol(v: &Value, update: bool) -> Result<HostProtocol, String> {
    let raw = v.as_str().unwrap_or("").trim().to_lowercase();
    let name = match raw.as_str() {
        "ssh2" => "ssh",
        "ssh" | "telnet" | "rdp" | "local" | "vnc" => &raw,
        "serial" if update => "serial",
        _ if update => {
            return Err("protocol must be ssh, telnet, local, serial, rdp, or vnc.".into())
        }
        _ => return Err("protocol must be ssh, telnet, local, rdp, or vnc.".into()),
    };
    serde_json::from_value(json!(name)).map_err(|e| e.to_string())
}
fn set_os(h: &mut Host, v: &Value) -> Result<(), String> {
    let raw = v.as_str().unwrap_or("").trim().to_lowercase();
    let name = match raw.as_str() {
        "auto" | "linux" | "freebsd" | "unknown" => raw.as_str(),
        "macos" | "mac" | "osx" | "darwin" => "macos",
        "windows" | "win" => "windows",
        _ => return Err("os must be auto, linux, windows, macos, freebsd, or unknown.".into()),
    };
    h.os_override = Some(name.into());
    h.os = if matches!(name, "windows" | "macos") {
        name
    } else {
        "linux"
    }
    .into();
    Ok(())
}
const PORT_ERROR: &str = "port must be an integer between 1 and 65535.";
fn add_group(p: &mut SyncPayload, h: &Host) {
    if let Some(g) = &h.group {
        if !p.custom_groups.contains(g) {
            p.custom_groups.push(g.clone());
        }
    }
}

fn effective(p: &SyncPayload, h: &Host) -> Host {
    resolve_effective_host(h, &p.group_configs, None).host
}
fn key_path(p: &SyncPayload, h: &Host) -> Option<String> {
    let host = effective(p, h);
    let identity = p
        .identities
        .iter()
        .find(|i| Some(&i.id) == host.identity_id.as_ref());
    let id = identity
        .and_then(|i| i.key_id.as_ref())
        .or(host.identity_file_id.as_ref());
    p.keys
        .iter()
        .find(|k| Some(&k.id) == id)
        .and_then(|k| k.file_path.clone())
        .or_else(|| host.identity_file_paths?.into_iter().next())
        .filter(|v| !v.trim().is_empty())
}
fn managed(p: &SyncPayload, h: &mut Host, relabeled: bool) -> Result<(), String> {
    fn check(host: &Host) -> Result<(), String> {
        if host.hostname.contains([',', '@', '#']) || host.hostname.contains(char::is_whitespace) {
            return Err(
                "hostname contains characters that are unsafe for an SSH jump host.".into(),
            );
        }
        if host.username.contains([',', '#']) || host.username.contains(char::is_whitespace) {
            return Err(
                "username contains characters that are unsafe for an SSH jump host.".into(),
            );
        }
        Ok(())
    }
    let ids: HashSet<_> = p
        .extras
        .get("managedSources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| s["id"].as_str())
        .collect();
    if ids.is_empty() && kind(h) == "ssh" {
        return Ok(());
    }
    let label = h.label.clone();
    let prior = h.managed_source_id.clone();
    crate::importers::managed_sources::bind_managed_group(h, p);
    if prior == h.managed_source_id && !relabeled {
        h.label = label
    }
    if h.managed_source_id.is_some() {
        for id in h.host_chain.iter().flat_map(|chain| &chain.host_ids) {
            if let Some(host) = p.hosts.iter().find(|j| j.id == *id) {
                check(host)?
            }
        }
    }
    if p.hosts.iter().any(|other| {
        other.id != h.id
            && kind(other) == "ssh"
            && other
                .managed_source_id
                .as_deref()
                .is_some_and(|id| ids.contains(id))
            && other
                .host_chain
                .as_ref()
                .is_some_and(|c| c.host_ids.contains(&h.id))
    }) {
        check(h)?
    }
    Ok(())
}
fn validate_graph(p: &SyncPayload, old: &Host, h: &Host) -> Result<(), String> {
    let mut hosts: Vec<_> = p.hosts.iter().map(|v| effective(p, v)).collect();
    let before = groups::jump_errors(&hosts);
    let updated = effective(p, h);
    let group_ref = find_vault_group_config_jump_reference(&p.group_configs, &old.id).is_some()
        && kind(&effective(p, old)) == "ssh"
        && kind(&updated) != "ssh";
    *hosts.iter_mut().find(|v| v.id == h.id).unwrap() = updated;
    if let Some((_, err)) = groups::jump_errors(&hosts)
        .into_iter()
        .find(|issue| !before.contains(issue))
    {
        if err
            == format!(
                "Jump host \"{}\" does not support SSH jump connections.",
                h.id
            )
        {
            return Err("A host used as a jump host must keep an SSH connection type.".into());
        }
        return Err(err);
    }
    if group_ref {
        return Err("A host used as a group jump host must keep an SSH connection type.".into());
    }
    Ok(())
}

fn patch(p: &SyncPayload, old: &Host, a: &Value, out: &mut HostChanges) -> Result<Host, String> {
    let mut h = old.clone();
    let read = |keys: &[&str]| -> Result<Option<String>, String> {
        keys.iter()
            .find_map(|key| a.get(key))
            .map(|v| {
                let raw = v
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| format!("{} must not be empty.", keys[0]))?;
                safe(raw, keys[0])?;
                Ok(raw.trim().to_owned())
            })
            .transpose()
    };
    let label = read(&["label", "name"])?;
    let relabeled = label.is_some();
    if let Some(label) = label {
        h.label = label
    }
    let hostname = read(&["hostname", "host", "ip"])?;
    let provided = hostname.is_some();
    if let Some(name) = hostname {
        h.hostname = name
    }
    if let Some(v) = a.get("port") {
        h.port = Some(port(v).ok_or(PORT_ERROR)?)
    }
    if a.get("group").is_some() {
        h.group = group(field(a, "group")?)
    }
    if let Some(v) = a.get("protocol") {
        h.protocol = Some(protocol(v, true)?);
        if kind(&h) != "serial" {
            if kind(old) == "serial" && !provided {
                return Err(
                    "hostname is required when changing a serial host to a network protocol."
                        .into(),
                );
            }
            if a.get("port").is_none()
                && (kind(old) == "serial"
                    || old.port.is_none()
                    || old.port == Some(default_port(kind(old))))
            {
                h.port = Some(default_port(kind(&h)))
            }
        }
        if kind(&h) != "ssh" {
            h.mosh_enabled = Some(false);
            h.et_enabled = Some(false)
        }
    }
    if provided && kind(&h) != "serial" && h.hostname.contains(char::is_whitespace) {
        return Err("hostname must not contain whitespace.".into());
    }
    if let Some(v) = a.get("os") {
        set_os(&mut h, v)?
    }
    auth::select_identity(p, &mut h, a)?;
    settings::apply(p, &mut h, a)?;
    serial::apply(&mut h, old, a, provided)?;
    let e = effective(p, &h);
    if e.mosh_enabled == Some(true) && e.et_enabled == Some(true) {
        return Err("Mosh and ET cannot both be enabled.".into());
    }
    if kind(&e) != "ssh" && (e.mosh_enabled == Some(true) || e.et_enabled == Some(true)) {
        return Err("Mosh and ET require the SSH protocol.".into());
    }
    out.copy_identity_password = auth::patch_auth(p, &mut h, a)?;
    if let Some(v) = a.get("tags") {
        h.tags = tags(v)?
    }
    if a.get("notes").is_some() {
        let n = field(a, "notes")?.trim();
        h.notes = (!n.is_empty()).then(|| n.into())
    }
    managed(p, &mut h, relabeled)?;
    validate_graph(p, old, &h)?;
    Ok(h)
}

const FIELDS:&str="label name hostname host ip port username password savePassword keyPath keypath group tags notes protocol os identityId jumpHostIds proxyProfileId startupCommand startupCommandRunMode environmentVariables moshEnabled moshServerPath etEnabled etPort serialConfig";

pub fn apply(p: &mut SyncPayload, name: &str, a: &Value) -> Result<HostChanges, String> {
    if name == "vault_hosts_create" {
        return create::batch(p, a);
    }
    let raw = a["hostId"].as_str().unwrap_or("");
    let id = if name == "host_notes_set" {
        raw
    } else {
        raw.trim()
    };
    if id.is_empty() && name != "host_notes_set" {
        return Err("hostId is required.".into());
    }
    let index = p
        .hosts
        .iter()
        .position(|h| h.id == id)
        .ok_or_else(|| format!("Host \"{id}\" was not found."))?;
    let old = &p.hosts[index];
    let mut out = HostChanges::default();
    match name {
        "host_notes_set" => {
            p.hosts[index].notes = Some(a["notes"].as_str().unwrap_or("").into());
            out.reply = json!({"ok":true,"hostId":id});
        }
        "vault_hosts_delete" => {
            if find_host_delete_jump_reference_error(&p.hosts, &p.group_configs, id).is_some() {
                let prefix =
                    if find_vault_group_config_jump_reference(&p.group_configs, id).is_some() {
                        "group "
                    } else {
                        ""
                    };
                return Err(format!(
                    "Host \"{id}\" is still used as a {prefix}jump host."
                ));
            }
            out.reply =
                json!({"ok":true,"hostId":id,"deletedHost":host_metadata(p.hosts.remove(index))});
        }
        "vault_hosts_update" => {
            let pass = a
                .get("passphrase")
                .map(|_| field(a, "passphrase"))
                .transpose()?;
            let edit = FIELDS.split_whitespace().any(|key| a.get(key).is_some());
            if !edit && pass.is_none() {
                return Err("At least one host field is required.".into());
            }
            let h = if edit {
                patch(p, old, a, &mut out)?
            } else {
                old.clone()
            };
            if let Some(value) = pass {
                let cleared = value.is_empty()
                    && a.get("keyPath")
                        .or_else(|| a.get("keypath"))
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.trim().is_empty());
                let path = cleared
                    .then(|| old.identity_file_paths.as_ref()?.first().cloned())
                    .flatten()
                    .or_else(|| key_path(p, &h))
                    .or_else(|| value.is_empty().then(|| key_path(p, old)).flatten())
                    .ok_or("A keyPath is required when passphrase is provided.")?;
                out.passphrases.push((path, value.into()));
            }
            out.reply = json!({"ok":true,"hostId":id,"host":host_metadata(h.clone())});
            if edit {
                add_group(p, &h);
                p.hosts[index] = h;
            }
            out.changed = edit;
            return Ok(out);
        }
        _ => return Err("Unknown host mutation.".into()),
    }
    out.changed = true;
    Ok(out)
}
