//! Standalone OpenSSH export. Managed config writeback uses its own source scope.
use super::*;
use crate::models::KeySource;
use crate::remote_desktop::{enabled_protocol_entry, get_host_enabled_protocols};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

// Electron accepts Unicode letter and number categories in CLI aliases.
// char::is_alphanumeric also accepts some combining marks, changing collisions.
static INVALID_ALIAS_CHAR: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"[^\p{L}\p{N}._+-]").expect("valid SSH alias character class")
});

#[derive(Default)]
pub struct HostExport {
    pub text: String,
    pub exported: usize,
    pub skipped: usize,
    pub unreadable_passphrases: usize,
    pub unreadable_proxy_credentials: usize,
}

/// Only emit a route after all of its jumps are exportable. Missing dependencies
/// and cycles stay unresolved, including their downstream dependants.
fn complete_routes(hosts: &[Host]) -> HashSet<String> {
    let mut dependants = HashMap::<&str, Vec<usize>>::new();
    let mut pending = vec![0usize; hosts.len()];
    let mut ready = Vec::new();
    for (i, host) in hosts.iter().enumerate() {
        if let Some(chain) = &host.host_chain {
            pending[i] = chain.host_ids.len();
            for hop in &chain.host_ids {
                dependants.entry(hop).or_default().push(i);
            }
        }
        if pending[i] == 0 {
            ready.push(i);
        }
    }
    let mut valid = HashSet::new();
    while let Some(i) = ready.pop() {
        let id = &hosts[i].id;
        valid.insert(id.clone());
        for j in dependants.remove(id.as_str()).unwrap_or_default() {
            pending[j] -= 1;
            if pending[j] == 0 {
                ready.push(j);
            }
        }
    }
    valid
}

pub fn export_vault_ssh_config(payload: &SyncPayload) -> Result<HostExport, DomainError> {
    // Only the ambient default requires a live profile. A host/group reference
    // is an explicit route constraint even when its profile hasn't synced yet.
    // Dropping it here would export that host and its dependants as direct SSH.
    let global = payload
        .settings
        .as_ref()
        .and_then(|s| s.default_proxy_profile_id.as_deref())
        .map(str::trim)
        .filter(|id| !id.is_empty() && payload.proxy_profiles.iter().any(|p| p.id == *id));
    let mut hosts = Vec::new();
    for raw in &payload.hosts {
        let effective = crate::host_tree::resolve_effective_host(raw, &payload.group_configs, global);
        let mut host = effective.host;
        if effective.effective_proxy.is_some()
            || !get_host_enabled_protocols(&host).contains(&"ssh")
        {
            continue;
        }
        if !crate::protocol::can_serve_as_ssh_jump_host(host.protocol.as_ref()) {
            host.port = Some(
                enabled_protocol_entry(&host, "ssh")
                    .and_then(|p| p["port"].as_u64())
                    .and_then(|n| u16::try_from(n).ok())
                    .unwrap_or(22),
            );
        }
        host.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh));
        hosts.push(host);
    }
    let valid = complete_routes(&hosts);
    hosts.retain(|h| valid.contains(&h.id));
    let mut reserved = HashSet::new();
    for host in &mut hosts {
        let alias = safe_ssh_alias(&host.label, &host.hostname)?;
        if let std::borrow::Cow::Owned(clean) = INVALID_ALIAS_CHAR.replace_all(&alias, "_") {
            host.label = clean;
        } else if host.label.is_empty() {
            host.label = host.hostname.clone();
        }
        reserved.insert(safe_ssh_alias(&host.label, &host.hostname)?.to_lowercase());
    }
    let mut used = HashSet::new();
    let mut next = HashMap::new();
    let mut keychain = false;
    for host in &mut hosts {
        let alias = safe_ssh_alias(&host.label, &host.hostname)?.to_lowercase();
        if !used.insert(alias.clone()) {
            let suffix = next.entry(alias).or_insert(2usize);
            loop {
                let label = format!("{}-{suffix}", host.label);
                *suffix += 1;
                let candidate = safe_ssh_alias(&label, &host.hostname)?.to_lowercase();
                if !reserved.contains(&candidate) && used.insert(candidate) {
                    host.label = label;
                    break;
                }
            }
        }
        let login = crate::ssh_auth::resolve(
            host,
            &payload.keys,
            &payload.identities,
            crate::ssh_auth::has_direct_password(host),
        );
        let username = login.username.to_owned();
        let path = login
            .key
            .filter(|k| k.source == KeySource::Reference)
            .and_then(|k| k.file_path.clone())
            .filter(|s| !s.is_empty());
        if login.method == HostAuthMethod::Password {
            host.identity_file_paths = None;
        } else if let Some(path) = path {
            host.identity_file_paths = Some(vec![path]);
        }
        host.username = username;
        keychain |= host.use_keychain.is_some() || host.extras.contains_key("useKeychain");
    }
    let mut text = String::new();
    if keychain {
        text.push_str("IgnoreUnknown UseKeychain\n\n");
    }
    if !hosts.is_empty() {
        text.push_str(&serialize_ssh_hosts(&hosts, &hosts)?);
    }
    Ok(HostExport {
        text,
        exported: hosts.len(),
        skipped: payload.hosts.len() - hosts.len(),
        ..Default::default()
    })
}
