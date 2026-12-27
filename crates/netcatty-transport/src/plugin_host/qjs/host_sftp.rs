//! Parameter validation for `vault.host-sftp` (`vault.sftp.*`) and the
//! `vault.host-actions` group/annotation operations (`vault.listGroups`,
//! `vault.updateHostNotes`, `vault.updateHostTags`).
use super::Json;
use crate::plugin_host::{
    host_sftp::{decode_write_payload, validate_safe_delete_path},
    package::validator,
};
use std::sync::LazyLock;

/// Electron's control-message budget (8 MiB) for large SFTP reads, writes, and directory listings.
pub const HOST_SFTP_RPC_LIMIT: usize = 8 << 20;

static PROBE: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("VaultHostProbeParams"));
static EXEC: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("VaultHostExecParams"));
static SELECT_HOSTS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultSelectHostsParams"));
static CONNECT: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultHostConnectParams"));
static RESOLVE: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultResolveHostBindingsParams"));
static REVOKE: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultHostBindingRevokeParams"));
static TUNNEL: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("HostByteStreamConnectRequest"));
static PATH_PARAMS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultHostSftpPathParams"));
static READ_PARAMS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultHostSftpReadParams"));
static WRITE_PARAMS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultHostSftpWriteParams"));
static DELETE_PARAMS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultHostSftpDeleteParams"));
static UPDATE_NOTES: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultUpdateHostNotesParams"));
static UPDATE_TAGS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("VaultUpdateHostTagsParams"));

pub(super) const SFTP_METHODS: [&str; 6] = [
    "vault.sftp.listDir",
    "vault.sftp.stat",
    "vault.sftp.readFile",
    "vault.sftp.writeFile",
    "vault.sftp.mkdir",
    "vault.sftp.delete",
];

pub(super) const VAULT_ANNOTATION_METHODS: [&str; 3] = [
    "vault.listGroups",
    "vault.updateHostNotes",
    "vault.updateHostTags",
];

pub(super) fn handles(method: &str) -> bool {
    SFTP_METHODS.contains(&method)
        || VAULT_ANNOTATION_METHODS.contains(&method)
        || matches!(
            method,
            "vault.execHostCommand"
                | "vault.probeHost"
                | "vault.selectHosts"
                | "vault.requestConnect"
                | "vault.resolveHostBindings"
                | "vault.revokeHostBinding"
                | "network.stream.connectViaHost"
        )
}

pub(super) fn uses_large_reply(method: &str) -> bool {
    matches!(method, "vault.sftp.readFile" | "vault.sftp.listDir")
}

// A durable picker may narrow what it accepts after explicit selection.
// Only the public connection fields participate, never vault IDs or credentials.
fn expected_hosts(value: &Json) -> bool {
    let Some(items) = value.as_array() else { return false };
    if !(1..=128).contains(&items.len()) {
        return false;
    }
    let mut seen = std::collections::BTreeSet::new();
    items.iter().all(|host| {
        let Some(fields) = host.as_object() else { return false };
        fields.len() == 6
            && ["label", "hostname", "username", "protocol", "group"].iter().all(|&key| {
                host[key].as_str().is_some_and(|s| s.len() <= 1024 && !s.contains('\0'))
            })
            && host["hostname"] != ""
            && host["port"].as_u64().is_some_and(|p| (1..=65535).contains(&p))
            && matches!(host["protocol"].as_str(), Some("ssh" | "rdp" | "vnc"))
            && seen.insert((
                host["label"].as_str(), host["hostname"].as_str(), host["port"].as_u64(),
                host["username"].as_str(), host["protocol"].as_str(), host["group"].as_str(),
            ))
    })
}

pub(super) fn validate(method: &str, args: &mut Json) -> bool {
    let Some(values) = args.as_array_mut() else {
        return false;
    };
    values.truncate(1);
    match method {
        "vault.probeHost" => values.first().is_some_and(|v| PROBE.is_valid(v)),
        "vault.execHostCommand" => values.first().is_some_and(|v| {
            EXEC.is_valid(v) && v["command"].as_str().is_some_and(|s| s.len() <= 8192)
        }),
        "vault.selectHosts" => values.first().is_some_and(|v| {
            let mut base = v.clone();
            let Some(fields) = base.as_object_mut() else { return false };
            if let Some(expected) = fields.remove("expectedHostMetadata") {
                if v["durable"] != true || !expected_hosts(&expected) {
                    return false;
                }
            }
            let Some(reuse) = fields.remove("reuseHostBindingTokens") else {
                return SELECT_HOSTS.is_valid(&base);
            };
            let Some(tokens) = reuse.as_array() else { return false };
            if v["durable"] != true || !(1..=128).contains(&tokens.len()) {
                return false;
            }
            let mut seen = std::collections::BTreeSet::new();
            if !tokens.iter().all(|token| {
                token.as_str().is_some_and(|s| s.starts_with("hb_") && seen.insert(s))
                    && REVOKE.is_valid(&serde_json::json!({"hostBindingToken":token}))
            }) {
                return false;
            }
            SELECT_HOSTS.is_valid(&base)
        }),
        "vault.requestConnect" => values.first().is_some_and(|v| CONNECT.is_valid(v)),
        "vault.resolveHostBindings" => values.first().is_some_and(|v| RESOLVE.is_valid(v)),
        // The SDK accepts the token as a string, the contract describes
        // the object the Electron runtime wraps around that argument.
        "vault.revokeHostBinding" => values
            .first()
            .is_some_and(|v| REVOKE.is_valid(&serde_json::json!({"hostBindingToken":v}))),
        "network.stream.connectViaHost" => values.first().is_some_and(|v| TUNNEL.is_valid(v)),
        "vault.listGroups" => {
            values.clear();
            true
        }
        "vault.updateHostNotes" => values.first().is_some_and(|v| UPDATE_NOTES.is_valid(v)),
        "vault.updateHostTags" => values.first().is_some_and(|v| UPDATE_TAGS.is_valid(v)),
        "vault.sftp.listDir" | "vault.sftp.stat" | "vault.sftp.mkdir" => {
            values.first().is_some_and(|v| PATH_PARAMS.is_valid(v))
        }
        "vault.sftp.readFile" => values.first().is_some_and(|v| READ_PARAMS.is_valid(v)),
        "vault.sftp.writeFile" => values.first().is_some_and(|v| {
            if !WRITE_PARAMS.is_valid(v) {
                return false;
            }
            let Some(data) = v["data"].as_str() else {
                return false;
            };
            let encoding = v.get("encoding").and_then(Json::as_str).unwrap_or("utf8");
            decode_write_payload(data, encoding).is_ok()
        }),
        "vault.sftp.delete" => values.first().is_some_and(|v| {
            DELETE_PARAMS.is_valid(v)
                && v["path"]
                    .as_str()
                    .is_some_and(|p| validate_safe_delete_path(p).is_ok())
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
