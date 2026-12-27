//! Allowlisted wire fields from Electron domain/pluginImporter.ts. Never deserialize a
//! plugin object directly into a vault model: extras may carry active host behavior.
use super::*;
use crate::{models::PluginConnectionConfig, plugin_connection};
use serde_json::json;

pub(super) fn text(v: &Value, max: usize) -> Option<&str> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('\0') && s.chars().count() <= max)
}

fn raw<'a>(v: &'a Value, name: &str, max: usize) -> Option<Option<&'a str>> {
    let Some(field) = v.get(name) else {
        return Some(None);
    };
    let s = field.as_str()?;
    (s.chars().count() <= max).then_some(Some(s))
}

fn tags(v: &Value) -> Vec<&str> {
    let mut seen = HashSet::new();
    v.as_array()
        .into_iter()
        .flatten()
        .take(128)
        .filter_map(|t| text(t, 256))
        .filter(|s| seen.insert(*s))
        .collect()
}

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub(super) fn host(v: &Value, now: i64) -> Option<Host> {
    let protocol = match v.get("protocol") {
        Some(p) => Some(text(p, 199)?),
        None => None,
    };
    let config = &v["pluginConnection"];
    if v.get("pluginConnection").is_some() && !config.is_object()
        || config.get("credentialId").is_some_and(|s| !s.is_string())
        || v.get("tags").is_some_and(|s| !s.is_array())
    {
        return None;
    }
    let plugin = protocol.is_some_and(|p| p.starts_with("plugin:"));
    let address = text(&v["hostname"], 1024)
        .or_else(|| plugin.then(|| text(&config["providerId"], 192)).flatten())?;
    let hostname = if protocol == Some("serial") {
        address
    } else {
        address.split_whitespace().next()?
    };
    let os = match v["os"].as_str() {
        Some(os @ ("windows" | "macos")) => os,
        _ => "linux",
    };
    let mut draft = json!({
        "id":id(), "hostname":hostname, "label":text(&v["label"],512).unwrap_or(address),
        "username":text(&v["username"],512).unwrap_or_default(), "tags":tags(&v["tags"]),
        "os":os, "osOverride":if os=="linux"{"auto"}else{os}, "distro":"",
        "createdAt":now, "ephemeral":false, "sshInputCompatibility":false, "authPolicyVersion":1, "protocol":protocol,
    });
    for (field, max) in [
        ("group", 512),
        ("identityId", 256),
        ("identityFileId", 256),
        ("telnetIdentityId", 256),
        ("notes", 65536),
        ("theme", 256),
        ("sftpEncoding", 64),
    ] {
        if let Some(value) = v.get(field) {
            value.as_str()?;
            if let Some(s) = text(value, max) {
                draft[field] = s.into()
            }
        }
    }
    for field in [
        "sshInputCompatibility",
        "moshEnabled",
        "etEnabled",
        "telnetEnabled",
        "sftpSudo",
        "requiresMfa",
        "useSshAgent",
        "identitiesOnly",
        "agentForwarding",
        "x11Forwarding",
        "showLineTimestamps",
        "disableDynamicTabTitle",
        "pinned",
        "autoOpenSftpPanel",
        "sftpFollowTerminalCwd",
    ] {
        if let Some(value) = v.get(field) {
            draft[field] = value.as_bool()?.into()
        }
    }
    for (field, min, max) in [
        ("port", 1, 65535),
        ("telnetPort", 1, 65535),
        ("etPort", 1, 65535),
        ("keepaliveInterval", 0, 3600),
        ("keepaliveCountMax", 1, 100),
    ] {
        if let Some(value) = v.get(field) {
            draft[field] = value.as_u64().filter(|n| (min..=max).contains(n))?.into()
        }
    }
    if let Some(value) = v.get("deviceType") {
        draft["deviceType"] = value
            .as_str()
            .filter(|s| matches!(*s, "general" | "network"))?
            .into()
    }
    if let Some(value) = v.get("sftpFileProtocol") {
        draft["sftpFileProtocol"] = value.as_str()?.into()
    }
    // Electron's SFTP bridge normalizes case and aliases (e.g. utf8 -> utf-8) while
    // preserving valid WHATWG/encoding_rs charsets (shift_jis, big5, euc-jp, euc-kr, etc.).
    // Truly unsupported or non-POSIX encodings still reject the draft rather than substituting.
    if let Some(s) = draft["sftpEncoding"].as_str() {
        let encoding = crate::models::SftpFilenameEncoding::from_label(s)?;
        draft["sftpEncoding"] = encoding.as_str().into();
    }
    let mut host: Host = serde_json::from_value(draft).ok()?;
    if plugin {
        let raw = PluginConnectionConfig {
            provider_id: config["providerId"].as_str()?.to_owned(),
            authentication_provider_id: config["authenticationProviderId"]
                .as_str()
                .map(str::to_owned),
            credential_id: None,
            configuration: config.get("configuration")?.clone(),
            extras: Default::default(),
        };
        let mut clean = plugin_connection::sanitize(protocol?, raw)?;
        // Source IDs can be short. Only resolved host-owned IDs will be written.
        clean.credential_id = text(&config["credentialId"], 256).map(str::to_owned);
        host.plugin_connection = Some(clean);
        plugin_connection::strip_builtin_fields(&mut host);
    } else if host
        .protocol
        .as_ref()
        .is_some_and(|p| p.built_in().is_none())
    {
        return None;
    }
    // Imported V1 records have explicit settings. The legacy serial-port and
    // mutually-exclusive protocol migrations do not apply to these drafts.
    Some(host)
}

pub(super) fn identity(v: &Value, now: i64) -> Option<Identity> {
    serde_json::from_value(json!({
        "id":id(),"label":text(&v["label"],512)?,"username":text(&v["username"],512)?,
        "authMethod":text(&v["authMethod"],32)?,"password":raw(v,"password",65536)?,
        "keyId":text(&v["keyId"],256),"created":now,
    }))
    .ok()
}

pub(super) fn key(v: &Value, now: i64) -> Option<SshKey> {
    let private = raw(v, "privateKey", 2 * 1024 * 1024)?.unwrap_or_default();
    let file = text(&v["filePath"], 8192);
    if private.is_empty() && file.is_none() {
        return None;
    }
    let kind = text(&v["type"], 32).filter(|s| matches!(*s, "RSA" | "ECDSA" | "ED25519"))?;
    serde_json::from_value(json!({
        "id":id(),"label":text(&v["label"],512)?,"type":kind,"privateKey":private,
        "publicKey":raw(v,"publicKey",1024*1024)?, "certificate":raw(v,"certificate",1024*1024)?,
        "passphrase":raw(v,"passphrase",65536)?,"filePath":file, "created":now,
        "category": match v["category"].as_str(){Some(c@("certificate"|"identity"))=>c,_=>"key"},
        "source":if private.is_empty() {"reference"}else{"imported"},
    }))
    .ok()
}

pub(super) fn snippet(v: &Value) -> Option<Snippet> {
    let command = raw(v, "command", 1024 * 1024)??;
    if command.is_empty() || command.contains('\0') {
        return None;
    }
    serde_json::from_value(json!({
        "id":id(),"label":text(&v["label"],512)?,"command":command, "tags":tags(&v["tags"]),
        "kind":if v["kind"]=="script"{"script"}else{"snippet"},"description":text(&v["description"],4096),
    })).ok()
}
