use super::*;

pub const CREDENTIAL_ENCRYPTION_PREFIX: &str = "enc:v1:";

pub(super) const V10_HEADER: [u8; 3] = [0x76, 0x31, 0x30]; // "v10"
pub(super) const V11_HEADER: [u8; 3] = [0x76, 0x31, 0x31]; // "v11"

// Windows DPAPI blob prefix: Version (4) + provider GUID {df9d8cd0-1501-11d1-8c7a-00c04fc297eb} (16).
pub(super) const DPAPI_BLOB_PREFIX: [u8; 20] = [
    0x01, 0x00, 0x00, 0x00, 0xd0, 0x8c, 0x9d, 0xdf, 0x01, 0x15, 0xd1, 0x11, 0x8c, 0x7a, 0x00,
    0xc0, 0x4f, 0xc2, 0x97, 0xeb,
];

/// Minimum decoded sizes for complete Chromium OSCrypt blobs.
pub(super) const MIN_V10_V11_CIPHERTEXT_BYTES: usize = 19; // CBC: header(3) + one AES block(16)
pub(super) const MIN_V10_V11_GCM_CIPHERTEXT_BYTES: usize = 31; // GCM: header(3) + nonce(12) + tag(16)
pub(super) const MIN_DPAPI_CIPHERTEXT_BYTES: usize = DPAPI_BLOB_PREFIX.len() + 1;

pub(super) fn is_base64_pattern(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let mut seen_pad = false;
    for b in s.bytes() {
        if b == b'=' {
            seen_pad = true;
        } else if seen_pad {
            return false;
        } else if !(b.is_ascii_alphanumeric() || b == b'+' || b == b'/') {
            return false;
        }
    }
    true
}

pub(super) fn is_valid_v10_v11_ciphertext_length(byte_length: usize) -> bool {
    if byte_length >= MIN_V10_V11_GCM_CIPHERTEXT_BYTES {
        return true;
    }
    byte_length >= MIN_V10_V11_CIPHERTEXT_BYTES && (byte_length - 3).is_multiple_of(16)
}

/// Detect device-bound Chromium/Electron `safeStorage` `enc:v1:` ciphertext placeholders.
///
/// Requires a known platform header (`v10`, `v11`, or Windows DPAPI version+GUID)
/// AND a complete-enough decoded blob length.
pub fn is_encrypted_credential_placeholder(value: Option<&str>) -> bool {
    let Some(value) = value else {
        return false;
    };
    let Some(payload) = value.strip_prefix(CREDENTIAL_ENCRYPTION_PREFIX) else {
        return false;
    };
    if !is_base64_pattern(payload) {
        return false;
    }
    let Ok(decoded) = BASE64.decode(payload) else {
        return false;
    };
    if decoded.starts_with(&V10_HEADER) || decoded.starts_with(&V11_HEADER) {
        return is_valid_v10_v11_ciphertext_length(decoded.len());
    }
    if decoded.starts_with(&DPAPI_BLOB_PREFIX) {
        return decoded.len() >= MIN_DPAPI_CIPHERTEXT_BYTES;
    }
    false
}

/// Strip `enc:v1:` placeholders from a single credential value at connection boundaries.
pub fn sanitize_credential_value(value: Option<&str>) -> Option<String> {
    if is_encrypted_credential_placeholder(value) {
        return None;
    }
    value.map(str::to_string)
}

/// True when an SSH key source stores private key material inside the vault (`imported` or `generated`).
pub fn is_vault_stored_key_source(source: Option<KeySource>) -> bool {
    matches!(source, Some(KeySource::Imported | KeySource::Generated))
}

/// String variant matching `domain/credentials.ts:isVaultStoredKeySource`.
pub fn is_vault_stored_key_source_str(source: Option<&str>) -> bool {
    matches!(source, Some("imported" | "generated"))
}

/// Imported/generated keys store private material in the vault. Empty or
/// still-encrypted `private_key` means hydration has not finished (or failed).
pub fn needs_vault_stored_key_hydration(source: Option<KeySource>, private_key: Option<&str>) -> bool {
    if !is_vault_stored_key_source(source) {
        return false;
    }
    match private_key {
        None | Some("") => true,
        Some(pk) => is_encrypted_credential_placeholder(Some(pk)),
    }
}

/// Scan a sync payload for any fields that still carry device-bound `enc:v1:` ciphertext.
/// Returns the dotted paths of all offending fields across all 11 secret slots.
pub fn find_sync_payload_encrypted_credential_paths(payload: &SyncPayload) -> Vec<String> {
    let mut issues = Vec::new();

    for (index, host) in payload.hosts.iter().enumerate() {
        if is_encrypted_credential_placeholder(host.password.as_deref()) {
            issues.push(format!("hosts[{index}].password"));
        }
        if is_encrypted_credential_placeholder(host.telnet_password.as_deref()) {
            issues.push(format!("hosts[{index}].telnetPassword"));
        }
        if is_encrypted_credential_placeholder(
            host.proxy_config
                .as_ref()
                .and_then(|c| c.password.as_deref()),
        ) {
            issues.push(format!("hosts[{index}].proxyConfig.password"));
        }
        if is_encrypted_credential_placeholder(host.totp.as_ref().map(|t| t.uri.as_str())) {
            issues.push(format!("hosts[{index}].totp.uri"));
        }
    }

    for (index, key) in payload.keys.iter().enumerate() {
        if is_encrypted_credential_placeholder(Some(key.private_key.as_str())) {
            issues.push(format!("keys[{index}].privateKey"));
        }
        if is_encrypted_credential_placeholder(key.passphrase.as_deref()) {
            issues.push(format!("keys[{index}].passphrase"));
        }
    }

    for (index, identity) in payload.identities.iter().enumerate() {
        if is_encrypted_credential_placeholder(identity.password.as_deref()) {
            issues.push(format!("identities[{index}].password"));
        }
    }

    for (index, profile) in payload.proxy_profiles.iter().enumerate() {
        if is_encrypted_credential_placeholder(profile.config.password.as_deref()) {
            issues.push(format!("proxyProfiles[{index}].config.password"));
        }
    }

    for (index, config) in payload.group_configs.iter().enumerate() {
        if is_encrypted_credential_placeholder(config.password.as_deref()) {
            issues.push(format!("groupConfigs[{index}].password"));
        }
        if is_encrypted_credential_placeholder(config.telnet_password.as_deref()) {
            issues.push(format!("groupConfigs[{index}].telnetPassword"));
        }
        if is_encrypted_credential_placeholder(
            config
                .proxy_config
                .as_ref()
                .and_then(|c| c.password.as_deref()),
        ) {
            issues.push(format!("groupConfigs[{index}].proxyConfig.password"));
        }
    }

    issues
}

/// Clear device-bound `enc:v1:` placeholders from a portable sync payload so recovery
/// restores a usable vault shell without looping on undecryptable local ciphertext.
pub fn strip_sync_payload_encrypted_credentials(payload: &SyncPayload) -> SyncPayload {
    let mut next = payload.clone();

    for host in &mut next.hosts {
        if is_encrypted_credential_placeholder(host.password.as_deref()) {
            host.password = None;
        }
        if is_encrypted_credential_placeholder(host.telnet_password.as_deref()) {
            host.telnet_password = None;
        }
        if let Some(proxy) = host.proxy_config.as_mut() {
            if is_encrypted_credential_placeholder(proxy.password.as_deref()) {
                proxy.password = None;
            }
        }
        if host
            .totp
            .as_ref()
            .is_some_and(|t| is_encrypted_credential_placeholder(Some(t.uri.as_str())))
        {
            host.totp = None;
        }
    }

    for key in &mut next.keys {
        if is_encrypted_credential_placeholder(Some(key.private_key.as_str())) {
            key.private_key.clear();
        }
        if is_encrypted_credential_placeholder(key.passphrase.as_deref()) {
            key.passphrase = None;
        }
    }

    for identity in &mut next.identities {
        if is_encrypted_credential_placeholder(identity.password.as_deref()) {
            identity.password = None;
        }
    }

    for profile in &mut next.proxy_profiles {
        if is_encrypted_credential_placeholder(profile.config.password.as_deref()) {
            profile.config.password = None;
        }
    }

    for config in &mut next.group_configs {
        if is_encrypted_credential_placeholder(config.password.as_deref()) {
            config.password = None;
        }
        if is_encrypted_credential_placeholder(config.telnet_password.as_deref()) {
            config.telnet_password = None;
        }
        if let Some(proxy) = config.proxy_config.as_mut() {
            if is_encrypted_credential_placeholder(proxy.password.as_deref()) {
                proxy.password = None;
            }
        }
    }

    next
}

pub(super) fn usable_credential(value: Option<&str>) -> Option<String> {
    let v = value?;
    if v.is_empty() || is_encrypted_credential_placeholder(Some(v)) {
        return None;
    }
    Some(v.to_string())
}

pub(super) fn heal_poisoned_credential(
    preferred_entity_present: bool,
    preferred_value: Option<&str>,
    fallback_value: Option<&str>,
) -> Option<String> {
    if preferred_entity_present {
        if is_encrypted_credential_placeholder(preferred_value) {
            return usable_credential(fallback_value);
        }
        return usable_credential(preferred_value);
    }
    usable_credential(fallback_value)
}

/// Before three-way merge, replace device-bound `enc:v1:` secrets on `poisoned`
/// with usable values from `preferred` then `fallback`.
///
/// Explicit preferred-side deletions (empty/absent secrets on a present entity)
/// are authoritative and are not revived from `fallback`.
pub fn heal_poisoned_secrets_for_merge(
    poisoned: &SyncPayload,
    preferred: &SyncPayload,
    fallback: Option<&SyncPayload>,
) -> SyncPayload {
    let mut next = poisoned.clone();

    let preferred_hosts: HashMap<&str, _> = preferred
        .hosts
        .iter()
        .map(|h| (h.id.as_str(), h))
        .collect();
    let fallback_hosts: HashMap<&str, _> = fallback
        .map(|fb| fb.hosts.iter().map(|h| (h.id.as_str(), h)).collect())
        .unwrap_or_default();

    for host in &mut next.hosts {
        let pref = preferred_hosts.get(host.id.as_str()).copied();
        let fb = fallback_hosts.get(host.id.as_str()).copied();

        if is_encrypted_credential_placeholder(host.password.as_deref()) {
            host.password = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|h| h.password.as_deref()),
                fb.and_then(|h| h.password.as_deref()),
            );
        }
        if is_encrypted_credential_placeholder(host.telnet_password.as_deref()) {
            host.telnet_password = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|h| h.telnet_password.as_deref()),
                fb.and_then(|h| h.telnet_password.as_deref()),
            );
        }
        if let Some(proxy) = host.proxy_config.as_mut() {
            if is_encrypted_credential_placeholder(proxy.password.as_deref()) {
                proxy.password = heal_poisoned_credential(
                    pref.is_some(),
                    pref.and_then(|h| h.proxy_config.as_ref().and_then(|p| p.password.as_deref())),
                    fb.and_then(|h| h.proxy_config.as_ref().and_then(|p| p.password.as_deref())),
                );
            }
        }
        if host
            .totp
            .as_ref()
            .is_some_and(|t| is_encrypted_credential_placeholder(Some(t.uri.as_str())))
        {
            let healed = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|h| h.totp.as_ref().map(|t| t.uri.as_str())),
                fb.and_then(|h| h.totp.as_ref().map(|t| t.uri.as_str())),
            );
            if let Some(uri) = healed {
                if let Some(totp) = host.totp.as_mut() {
                    totp.uri = uri;
                }
            } else {
                host.totp = None;
            }
        }
    }

    let preferred_keys: HashMap<&str, _> = preferred
        .keys
        .iter()
        .map(|k| (k.id.as_str(), k))
        .collect();
    let fallback_keys: HashMap<&str, _> = fallback
        .map(|fb| fb.keys.iter().map(|k| (k.id.as_str(), k)).collect())
        .unwrap_or_default();

    for key in &mut next.keys {
        let pref = preferred_keys.get(key.id.as_str()).copied();
        let fb = fallback_keys.get(key.id.as_str()).copied();

        if is_encrypted_credential_placeholder(Some(key.private_key.as_str())) {
            key.private_key = heal_poisoned_credential(
                pref.is_some(),
                pref.map(|k| k.private_key.as_str()),
                fb.map(|k| k.private_key.as_str()),
            )
            .unwrap_or_default();
        }
        if is_encrypted_credential_placeholder(key.passphrase.as_deref()) {
            key.passphrase = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|k| k.passphrase.as_deref()),
                fb.and_then(|k| k.passphrase.as_deref()),
            );
        }
    }

    let preferred_identities: HashMap<&str, _> = preferred
        .identities
        .iter()
        .map(|i| (i.id.as_str(), i))
        .collect();
    let fallback_identities: HashMap<&str, _> = fallback
        .map(|fb| fb.identities.iter().map(|i| (i.id.as_str(), i)).collect())
        .unwrap_or_default();

    for identity in &mut next.identities {
        if is_encrypted_credential_placeholder(identity.password.as_deref()) {
            let pref = preferred_identities.get(identity.id.as_str()).copied();
            let fb = fallback_identities.get(identity.id.as_str()).copied();
            identity.password = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|i| i.password.as_deref()),
                fb.and_then(|i| i.password.as_deref()),
            );
        }
    }

    let preferred_profiles: HashMap<&str, _> = preferred
        .proxy_profiles
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let fallback_profiles: HashMap<&str, _> = fallback
        .map(|fb| fb.proxy_profiles.iter().map(|p| (p.id.as_str(), p)).collect())
        .unwrap_or_default();

    for profile in &mut next.proxy_profiles {
        if is_encrypted_credential_placeholder(profile.config.password.as_deref()) {
            let pref = preferred_profiles.get(profile.id.as_str()).copied();
            let fb = fallback_profiles.get(profile.id.as_str()).copied();
            profile.config.password = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|p| p.config.password.as_deref()),
                fb.and_then(|p| p.config.password.as_deref()),
            );
        }
    }

    let preferred_group_configs: HashMap<&str, _> = preferred
        .group_configs
        .iter()
        .map(|g| (g.path.as_str(), g))
        .collect();
    let fallback_group_configs: HashMap<&str, _> = fallback
        .map(|fb| fb.group_configs.iter().map(|g| (g.path.as_str(), g)).collect())
        .unwrap_or_default();

    for config in &mut next.group_configs {
        let pref = preferred_group_configs.get(config.path.as_str()).copied();
        let fb = fallback_group_configs.get(config.path.as_str()).copied();

        if is_encrypted_credential_placeholder(config.password.as_deref()) {
            config.password = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|g| g.password.as_deref()),
                fb.and_then(|g| g.password.as_deref()),
            );
        }
        if is_encrypted_credential_placeholder(config.telnet_password.as_deref()) {
            config.telnet_password = heal_poisoned_credential(
                pref.is_some(),
                pref.and_then(|g| g.telnet_password.as_deref()),
                fb.and_then(|g| g.telnet_password.as_deref()),
            );
        }
        if let Some(proxy) = config.proxy_config.as_mut() {
            if is_encrypted_credential_placeholder(proxy.password.as_deref()) {
                proxy.password = heal_poisoned_credential(
                    pref.is_some(),
                    pref.and_then(|g| g.proxy_config.as_ref().and_then(|p| p.password.as_deref())),
                    fb.and_then(|g| g.proxy_config.as_ref().and_then(|p| p.password.as_deref())),
                );
            }
        }
    }

    next
}

// ============================================================================
// SSH Key Type Detection (`domain/keyTypeDetect.ts`, `10a-071`, `10a-073`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SshKeyTypeInfo {
    pub key_type: crate::models::KeyType,
    /// RSA: 4096/2048/1024, ECDSA: 521/384/256
    pub key_size: Option<u32>,
}

