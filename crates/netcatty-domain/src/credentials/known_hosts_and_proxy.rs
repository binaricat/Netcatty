use super::*;

/// Compute unpadded SHA-256 base64 fingerprint (without `SHA256:` prefix) from a stored `publicKey`
/// field, unwrapping OpenSSH v00/v01 certificates (`domain/knownHosts.ts:124-140`).
pub fn fingerprint_from_public_key(public_key: Option<&str>) -> String {
    let Some(raw) = public_key else {
        return String::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("SHA256:")) {
        return trimmed[7..].trim_end_matches('=').to_string();
    }
    let mut parts = trimmed.split_whitespace();
    if let (Some(alg), Some(b64)) = (parts.next(), parts.next()) {
        if is_ssh_key_type_prefix(alg) {
            if let Some(bytes) = decode_ssh_base64(b64) {
                let target = extract_certificate_public_key(&bytes);
                return sha256_unpadded_base64(target.as_deref().unwrap_or(&bytes));
            }
        }
    }
    trimmed.trim_end_matches('=').to_string()
}

/// Upsert a `KnownHost` matching by `id` first, then normalized `(hostname.trim().to_lowercase(), port, key_type)`,
/// preserving `id`, `discovered_at`, and `converted_to_host_id` (`domain/knownHosts.ts:11-39`).
pub fn upsert_known_host(
    known_hosts: &[crate::models::KnownHost],
    incoming: crate::models::KnownHost,
) -> Vec<crate::models::KnownHost> {
    let norm = |s: &str| s.trim().to_ascii_lowercase();
    let idx = known_hosts
        .iter()
        .position(|existing| existing.id == incoming.id)
        .or_else(|| {
            known_hosts.iter().position(|existing| {
                norm(&existing.hostname) == norm(&incoming.hostname)
                    && existing.port == incoming.port
                    && existing.key_type == incoming.key_type
            })
        });
    let mut out = known_hosts.to_vec();
    match idx {
        None => out.push(incoming),
        Some(i) => {
            let existing = &known_hosts[i];
            let mut updated = incoming.clone();
            updated.id = existing.id.clone();
            updated.discovered_at = existing.discovered_at;
            updated.converted_to_host_id = existing
                .converted_to_host_id
                .clone()
                .or(incoming.converted_to_host_id);
            updated.last_seen = incoming.last_seen.or(Some(incoming.discovered_at));
            if updated.order.is_none() {
                updated.order = existing.order;
            }
            for (k, v) in &existing.extras {
                updated.extras.entry(k.clone()).or_insert_with(|| v.clone());
            }
            out[i] = updated;
        }
    }
    out
}

/// Backfill missing `fingerprint`/`key_type` and migrate legacy full-certificate fingerprints to
/// the underlying public key (`domain/knownHosts.ts:154-186`).
pub fn normalize_known_host(known_host: &crate::models::KnownHost) -> Option<crate::models::KnownHost> {
    // Earlier native imports saved just the key blob and sometimes copied it into the fingerprint.
    let bare = known_host.public_key.trim();
    if !bare.contains(char::is_whitespace) && is_typed_ssh_blob(&known_host.key_type, bare) {
        let mut updated = known_host.clone();
        updated.public_key = format!("{} {bare}", known_host.key_type);
        if known_host.fingerprint.as_deref().is_none_or(|fp| fp.is_empty() || fp.trim_end_matches('=') == bare.trim_end_matches('=')) {
            updated.fingerprint = Some(fingerprint_from_public_key(Some(&updated.public_key)));
        }
        return Some(normalize_known_host(&updated).unwrap_or(updated));
    }
    let has_fp = known_host
        .fingerprint
        .as_deref()
        .is_some_and(|s| !s.is_empty());
    let has_kt = !known_host.key_type.is_empty() && known_host.key_type != "unknown";

    let mut parts = known_host.public_key.trim().split_whitespace();
    let migrate_cert = match (parts.next(), parts.next()) {
        (Some(alg), Some(b64))
            if alg.ends_with("-cert-v00@openssh.com") || alg.ends_with("-cert-v01@openssh.com") =>
        {
            decode_ssh_base64(b64).is_some_and(|cert_bytes| {
                extract_certificate_public_key(&cert_bytes).is_some()
                    && {
                        let legacy_fp = sha256_unpadded_base64(&cert_bytes);
                        let cur = known_host.fingerprint.as_deref().unwrap_or("");
                        let stripped = if cur.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("SHA256:")) {
                            &cur[7..]
                        } else {
                            cur
                        };
                        stripped.trim_end_matches('=') == legacy_fp
                    }
            })
        }
        _ => false,
    };

    if has_fp && has_kt && !migrate_cert {
        return None;
    }

    let derived_fp = if has_fp && !migrate_cert {
        known_host.fingerprint.clone().unwrap_or_default()
    } else {
        fingerprint_from_public_key(Some(&known_host.public_key))
    };
    let derived_kt = if has_kt {
        known_host.key_type.clone()
    } else {
        let first = known_host
            .public_key
            .split_whitespace()
            .next()
            .unwrap_or("");
        if is_ssh_key_type_prefix(first) {
            first.to_string()
        } else {
            String::new()
        }
    };

    let fp_changed =
        !derived_fp.is_empty() && known_host.fingerprint.as_deref() != Some(derived_fp.as_str());
    let kt_changed = !derived_kt.is_empty() && known_host.key_type != derived_kt;
    if !fp_changed && !kt_changed {
        return None;
    }
    let mut next = known_host.clone();
    if fp_changed {
        next.fingerprint = Some(derived_fp);
    }
    if kt_changed {
        next.key_type = derived_kt;
    }
    Some(next)
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn known_host_name(host: &str) -> &str {
    host.trim().trim_start_matches('[').trim_end_matches(']')
}

/// RC3 could import a lone Electron placeholder without leaving a partial receipt.
pub fn normalize_native_known_hosts(snapshot: &mut crate::models::VaultSnapshot) -> bool {
    let pins = &mut snapshot.payload.known_hosts;
    let changed = normalize_known_hosts(pins);
    let count = pins.len();
    #[cfg(any(windows, target_os = "linux"))]
    snapshot.inactive_known_hosts.extend(pins.extract_if(.., |pin| {
        known_host_name(&pin.hostname).eq_ignore_ascii_case("(hashed)")
    }));
    changed || count != pins.len()
}

pub fn normalize_known_hosts(known_hosts: &mut [crate::models::KnownHost]) -> bool {
    let mut changed = false;
    for item in known_hosts.iter_mut() {
        if let Some(updated) = normalize_known_host(item) {
            *item = updated;
            changed = true;
        }
    }
    changed
}

#[derive(Debug, Clone)]
pub struct HostKeyInfoLike {
    pub hostname: String,
    pub port: Option<u16>,
    pub key_type: String,
    pub fingerprint: String,
    pub public_key: Option<String>,
    pub known_host_id: Option<String>,
}

/// Construct a durable `KnownHost` from verified host-key info (`domain/knownHosts.ts:217-236`).
pub fn create_known_host_from_host_key_info(
    info: &HostKeyInfoLike,
    default_port: Option<u16>,
    now_ms: i64,
    id_suffix: Option<&str>,
) -> crate::models::KnownHost {
    let suffix = id_suffix.map(ToOwned::to_owned).unwrap_or_else(|| {
        uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(9)
            .collect()
    });
    let id = info
        .known_host_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("kh-{now_ms}-{suffix}"));
    let port = info
        .port
        .filter(|p| *p > 0)
        .or(default_port.filter(|p| *p > 0))
        .unwrap_or(22);
    let public_key = info
        .public_key
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("SHA256:{}", info.fingerprint));
    crate::models::KnownHost {
        id,
        hostname: info.hostname.clone(),
        port,
        key_type: info.key_type.clone(),
        public_key,
        fingerprint: Some(info.fingerprint.clone()),
        discovered_at: now_ms,
        last_seen: None,
        converted_to_host_id: None,
        order: None,
        extras: Default::default(),
    }
}

// ============================================================================
// Port Forwarding Persistence (`domain/portForwardingPersistence.ts`, `10a-159`, `10a-160`)
// ============================================================================

/// Strip live runtime `status`/`error` before writing storage or sync payloads.
pub fn to_persisted_port_forwarding_rule(
    rule: &crate::models::PortForwardRule,
) -> crate::models::PortForwardRule {
    let mut next = rule.clone();
    next.status = crate::models::PortForwardStatus::Inactive;
    next.error = None;
    next
}

pub fn to_persisted_port_forwarding_rules(
    rules: &[crate::models::PortForwardRule],
) -> Vec<crate::models::PortForwardRule> {
    rules.iter().map(to_persisted_port_forwarding_rule).collect()
}

/// Reset legacy stored `active`/`connecting` rules to `inactive` while preserving historical
/// `error` diagnostics (`domain/portForwardingPersistence.ts:35-48`).
pub fn migrate_port_forwarding_rules_from_storage(
    rules: &[crate::models::PortForwardRule],
) -> Vec<crate::models::PortForwardRule> {
    rules
        .iter()
        .map(|rule| {
            if matches!(
                rule.status,
                crate::models::PortForwardStatus::Active
                    | crate::models::PortForwardStatus::Connecting
            ) {
                let mut next = rule.clone();
                next.status = crate::models::PortForwardStatus::Inactive;
                next.error = None;
                next
            } else {
                rule.clone()
            }
        })
        .collect()
}

// ============================================================================
// Proxy Profile Normalization & Reference Cleanup (`domain/proxyProfiles.ts`,
// `10a-166`, `10a-171`, `10a-172`)
// ============================================================================

pub fn is_empty_proxy_config_draft(config: Option<&crate::models::ProxyConfig>) -> bool {
    let Some(cfg) = config else {
        return true;
    };
    if cfg.kind == crate::models::ProxyType::Command {
        return cfg.command.as_deref().is_none_or(|c| c.trim().is_empty());
    }
    cfg.host.trim().is_empty()
        && cfg.username.as_deref().is_none_or(|u| u.trim().is_empty())
        && cfg.password.as_deref().is_none_or(|p| p.trim().is_empty())
}

/// Normalize a manual `ProxyConfig` draft (`domain/proxyProfiles.ts:28-52`).
pub fn normalize_manual_proxy_config(
    config: Option<&crate::models::ProxyConfig>,
) -> Option<crate::models::ProxyConfig> {
    let cfg = config?;
    if is_empty_proxy_config_draft(Some(cfg)) {
        return None;
    }
    if cfg.kind == crate::models::ProxyType::Command {
        return Some(crate::models::ProxyConfig {
            kind: crate::models::ProxyType::Command,
            host: String::new(),
            port: 0,
            username: None,
            password: None,
            identity_id: None,
            command: cfg.command.as_deref().map(|c| c.trim().to_string()),
            extras: cfg.extras.clone(),
        });
    }
    let mut normalized = crate::models::ProxyConfig {
        kind: cfg.kind,
        host: cfg.host.trim().to_string(),
        port: cfg.port,
        username: None,
        password: None,
        identity_id: None,
        command: None,
        extras: cfg.extras.clone(),
    };
    if let Some(id) = cfg.identity_id.as_deref().filter(|s| !s.is_empty()) {
        normalized.identity_id = Some(id.to_string());
    } else {
        normalized.username = cfg
            .username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        normalized.password = cfg
            .password
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
    }
    Some(normalized)
}

pub fn find_proxy_profile<'a>(
    proxy_profile_id: Option<&str>,
    proxy_profiles: &'a [crate::models::ProxyProfile],
) -> Option<&'a crate::models::ProxyProfile> {
    let id = proxy_profile_id.filter(|s| !s.is_empty())?;
    proxy_profiles.iter().find(|p| p.id == id)
}

/// Resolve `host.proxy_profile_id` into `host.proxy_config` while keeping explicit custom
/// `proxy_config` ahead of a profile reference (`domain/proxyProfiles.ts:204-215`).
pub fn materialize_host_proxy_profile(
    host: &crate::models::Host,
    proxy_profiles: &[crate::models::ProxyProfile],
) -> crate::models::Host {
    if host.proxy_config.is_some() || host.proxy_profile_id.is_none() {
        return host.clone();
    }
    let Some(profile) = find_proxy_profile(host.proxy_profile_id.as_deref(), proxy_profiles) else {
        return host.clone();
    };
    let mut next = host.clone();
    next.proxy_config = Some(profile.config.clone());
    next
}

/// Clear dangling `proxy_profile_id` references on all `hosts` and `group_configs` when a proxy
/// profile is deleted (`domain/proxyProfiles.ts:226-240`).
pub fn remove_proxy_profile_references(
    proxy_profile_id: &str,
    hosts: &mut [crate::models::Host],
    group_configs: &mut [crate::models::GroupConfig],
) -> bool {
    let mut changed = false;
    for host in hosts.iter_mut() {
        if host.proxy_profile_id.as_deref() == Some(proxy_profile_id) {
            host.proxy_profile_id = None;
            changed = true;
        }
    }
    for cfg in group_configs.iter_mut() {
        if cfg.proxy_profile_id.as_deref() == Some(proxy_profile_id) {
            cfg.proxy_profile_id = None;
            changed = true;
        }
    }
    changed
}
