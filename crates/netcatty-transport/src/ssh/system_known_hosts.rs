//! System OpenSSH `known_hosts` trust source & certificate inner-key pinning
//! (`electron/bridges/sshBridge/systemKnownHosts.cjs`, `domain/sshPublicKey.shared.cjs`,
//! and `electron/bridges/hostKeyVerifier.cjs`).
//!
//! Handles:
//! - Reading and merging `~/.ssh/known_hosts` and `/etc/ssh/ssh_known_hosts`
//!   (or `%PROGRAMDATA%\ssh\known_hosts` on Windows)
//! - Exact plain host tokens, comma-separated lists, and `[host]:port` (wildcards
//!   and negations are intentionally ignored for safe exact-match trust)
//! - OpenSSH HMAC-SHA1 hashed host entries (`|1|<b64-salt>|<b64-hmac-sha1>`) with
//!   constant-time comparison across bare `hostname` and `[hostname]:port`
//! - `@revoked` markers as hard rejections that override any matching trusted entry
//! - `@cert-authority` lines skipped (CA delegation != literal host key pin)
//! - OpenSSH host certificate (`*-cert-v00@openssh.com`, `*-cert-v01@openssh.com`)
//!   inner public-key extraction for SHA-256 fingerprint pinning.

use std::path::PathBuf;

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::types::KnownHostRecord;

type HmacSha1 = Hmac<Sha1>;

const HASH_MARKER: &str = "|1|";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedKnownHostLine {
    pub revoked: bool,
    pub cert_authority: bool,
    pub host_field: String,
    pub key_type: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemKnownHostCheck {
    Trusted,
    Revoked,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyClassification {
    Trusted {
        known_host: KnownHostRecord,
    },
    Changed {
        known_host: KnownHostRecord,
        expected_fingerprint: String,
    },
    Unknown,
}

pub fn normalize_fingerprint(value: &str) -> String {
    let trimmed = value.trim();
    let without_prefix = if trimmed.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("SHA256:")) {
        &trimmed[7..]
    } else {
        trimmed
    };
    without_prefix.trim_end_matches('=').to_string()
}

pub fn normalize_hostname(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

/// Extracts the inner public-key wire blob from an OpenSSH `*-cert-v00@openssh.com`
/// or `*-cert-v01@openssh.com` certificate blob (`domain/sshPublicKey.shared.cjs`).
/// Returns `None` for non-certificates or truncated/malformed envelopes.
pub fn extract_certificate_public_key(blob: &[u8]) -> Option<Vec<u8>> {
    let mut offset = 0usize;
    let read_string = |off: &mut usize| -> Option<&[u8]> {
        if *off + 4 > blob.len() {
            return None;
        }
        let len = u32::from_be_bytes([blob[*off], blob[*off + 1], blob[*off + 2], blob[*off + 3]])
            as usize;
        *off += 4;
        if *off + len > blob.len() {
            return None;
        }
        let slice = &blob[*off..*off + len];
        *off += len;
        Some(slice)
    };
    let skip = |off: &mut usize, n: usize| -> Option<()> {
        if *off + n > blob.len() {
            return None;
        }
        *off += n;
        Some(())
    };

    let type_bytes = read_string(&mut offset)?;
    if type_bytes.len() > 128 {
        return None;
    }
    let type_str = std::str::from_utf8(type_bytes).ok()?;
    let (prefix, v01) = if let Some(p) = type_str.strip_suffix("-cert-v01@openssh.com") {
        (p, true)
    } else if let Some(p) = type_str.strip_suffix("-cert-v00@openssh.com") {
        (p, false)
    } else {
        return None;
    };

    let base_type: &str = match prefix {
        "rsa-sha2-256" | "rsa-sha2-512" | "ssh-rsa" => "ssh-rsa",
        "ssh-dss" => "ssh-dss",
        "ssh-ed25519" => "ssh-ed25519",
        "sk-ssh-ed25519" => "sk-ssh-ed25519@openssh.com",
        "sk-ecdsa-sha2-nistp256" => "sk-ecdsa-sha2-nistp256@openssh.com",
        "ecdsa-sha2-nistp256" => "ecdsa-sha2-nistp256",
        "ecdsa-sha2-nistp384" => "ecdsa-sha2-nistp384",
        "ecdsa-sha2-nistp521" => "ecdsa-sha2-nistp521",
        _ => return None,
    };

    let fields: usize = match base_type {
        "ssh-rsa" => 2,
        "ssh-dss" => 4,
        "ssh-ed25519" => 1,
        "sk-ssh-ed25519@openssh.com" => 2,
        "sk-ecdsa-sha2-nistp256@openssh.com" => 3,
        "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" | "ecdsa-sha2-nistp521" => 2,
        _ => return None,
    };

    // v01 places the nonce before the key material; v00 places it after constraints.
    if v01 {
        let _nonce = read_string(&mut offset)?;
    }

    let key_start = offset;
    for i in 0..fields {
        let field = read_string(&mut offset)?;
        let is_application = base_type.starts_with("sk-") && i == fields - 1;
        if field.is_empty() && !is_application {
            return None;
        }
        if i == 0 && base_type.contains("ed25519") && field.len() != 32 {
            return None;
        }
        if i == 0 && base_type.contains("ecdsa") {
            let curve = base_type
                .strip_prefix("sk-")
                .unwrap_or(base_type)
                .strip_suffix("@openssh.com")
                .unwrap_or(base_type)
                .strip_prefix("ecdsa-sha2-")
                .unwrap_or("");
            if field.len() > 8 || std::str::from_utf8(field).ok() != Some(curve) {
                return None;
            }
        }
    }
    let key_end = offset;

    // Validate the outer certificate envelope so truncated/malformed blobs
    // retain their full-blob fingerprint instead of gaining an inner-key match.
    if v01 {
        skip(&mut offset, 8)?; // serial
    }
    skip(&mut offset, 4)?; // host/user cert type
    let _key_id = read_string(&mut offset)?;
    let _principals = read_string(&mut offset)?;
    skip(&mut offset, 16)?; // valid_after + valid_before
    let _critical_options = read_string(&mut offset)?;
    let _extensions = read_string(&mut offset)?;
    let _reserved = read_string(&mut offset)?;
    let signature_key = read_string(&mut offset)?;
    let signature = read_string(&mut offset)?;
    if signature_key.is_empty() || signature.is_empty() || offset != blob.len() {
        return None;
    }

    let mut out = Vec::with_capacity(4 + base_type.len() + (key_end - key_start));
    out.extend_from_slice(&(base_type.len() as u32).to_be_bytes());
    out.extend_from_slice(base_type.as_bytes());
    out.extend_from_slice(&blob[key_start..key_end]);
    Some(out)
}

/// Computes the unpadded base64 SHA-256 fingerprint of a base64 OpenSSH public-key
/// or certificate wire blob (extracting the inner public key for certificates).
pub fn fingerprint_from_key_blob(base64_key: &str) -> Option<String> {
    if base64_key.is_empty() {
        return None;
    }
    let blob = base64::engine::general_purpose::STANDARD
        .decode(base64_key)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(base64_key))
        .ok()?;
    if blob.is_empty() {
        return None;
    }
    Some(fingerprint_from_raw_wire_blob(&blob))
}

/// Computes the unpadded base64 SHA-256 fingerprint of a raw OpenSSH wire blob.
pub fn fingerprint_from_raw_wire_blob(blob: &[u8]) -> String {
    let target = extract_certificate_public_key(blob);
    let digest = Sha256::digest(target.as_deref().unwrap_or(blob));
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest)
}

pub fn fingerprint_from_public_key(public_key: &str) -> String {
    let trimmed = public_key.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("SHA256:")) {
        return normalize_fingerprint(trimmed);
    }
    let mut parts = trimmed.split_whitespace();
    if let (Some(ktype), Some(blob)) = (parts.next(), parts.next()) {
        if ktype.starts_with("ssh-") || ktype.starts_with("ecdsa-") || ktype.starts_with("sk-") {
            if let Some(fp) = fingerprint_from_key_blob(blob) {
                return fp;
            }
            return String::new();
        }
    }
    normalize_fingerprint(trimmed)
}

pub fn get_known_host_fingerprint(record: &KnownHostRecord) -> String {
    let stored = normalize_fingerprint(&record.fingerprint_sha256);
    let mut parts = record.public_key_openssh.trim().split_whitespace();
    if let (Some(ktype), Some(blob_b64)) = (parts.next(), parts.next()) {
        if ktype.ends_with("-cert-v01@openssh.com") || ktype.ends_with("-cert-v00@openssh.com") {
            if let Ok(blob) = base64::engine::general_purpose::STANDARD
                .decode(blob_b64)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(blob_b64))
            {
                let legacy = base64::engine::general_purpose::STANDARD_NO_PAD
                    .encode(Sha256::digest(&blob));
                if stored.is_empty() || stored == legacy {
                    return fingerprint_from_public_key(&record.public_key_openssh);
                }
            }
        }
    }
    if !stored.is_empty() {
        stored
    } else {
        fingerprint_from_public_key(&record.public_key_openssh)
    }
}

/// Builds canonical OpenSSH lookup tokens (`host` on port 22, `[host]:port` otherwise),
/// preserving both raw and lowercase host variants for hashed entries.
pub fn build_lookup_tokens(hostname: &str, port: u16) -> Vec<String> {
    let raw = hostname.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    let effective_port = if port == 0 { 22 } else { port };
    let lower = raw.to_ascii_lowercase();
    let mut out = Vec::with_capacity(2);
    let format_tok = |h: &str| {
        if effective_port != 22 {
            format!("[{h}]:{effective_port}")
        } else {
            h.to_string()
        }
    };
    let first = format_tok(raw);
    out.push(first.clone());
    let second = format_tok(&lower);
    if second != first {
        out.push(second);
    }
    out
}

pub fn plain_host_field_matches(host_field: &str, hostname: &str, port: u16) -> bool {
    let want_host = normalize_hostname(hostname);
    if want_host.is_empty() {
        return false;
    }
    let want_port = if port == 0 { 22 } else { port };
    for pattern in host_field.split(',') {
        let token = pattern.trim();
        if token.is_empty() {
            continue;
        }
        // Conservative exact-match: skip negations and wildcards.
        if token.starts_with('!') || token.contains('*') || token.contains('?') {
            continue;
        }
        if let Some(rest) = token.strip_prefix('[') {
            if let Some((host, port_str)) = rest.split_once("]:") {
                if let Ok(parsed_port) = port_str.parse::<u16>() {
                    if normalize_hostname(host) == want_host && parsed_port == want_port {
                        return true;
                    }
                }
            }
            continue;
        }
        if normalize_hostname(token) == want_host && want_port == 22 {
            return true;
        }
    }
    false
}

/// Constant-time comparison for equal-length byte slices.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn hashed_host_field_matches(host_field: &str, hostname: &str, port: u16) -> bool {
    let Some(rest) = host_field.strip_prefix(HASH_MARKER) else {
        return false;
    };
    let Some((salt_b64, expected_b64)) = rest.split_once('|') else {
        return false;
    };
    if salt_b64.is_empty() || expected_b64.is_empty() {
        return false;
    }
    let Ok(salt) = base64::engine::general_purpose::STANDARD
        .decode(salt_b64)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(salt_b64))
    else {
        return false;
    };
    let Ok(expected) = base64::engine::general_purpose::STANDARD
        .decode(expected_b64)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(expected_b64))
    else {
        return false;
    };
    if salt.is_empty() || expected.is_empty() {
        return false;
    }

    for token in build_lookup_tokens(hostname, port) {
        let Ok(mut mac) = HmacSha1::new_from_slice(&salt) else {
            continue;
        };
        mac.update(token.as_bytes());
        let computed = mac.finalize().into_bytes();
        if ct_eq(computed.as_slice(), &expected) {
            return true;
        }
    }
    false
}

pub fn host_field_matches(host_field: &str, hostname: &str, port: u16) -> bool {
    if host_field.starts_with(HASH_MARKER) {
        hashed_host_field_matches(host_field, hostname, port)
    } else {
        plain_host_field_matches(host_field, hostname, port)
    }
}

pub fn parse_known_hosts_line(raw_line: &str) -> Option<ParsedKnownHostLine> {
    let line = raw_line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }

    let mut rest = line;
    let mut revoked = false;
    let mut cert_authority = false;

    while rest.starts_with('@') {
        let idx = rest.find(char::is_whitespace)?;
        let marker = &rest[..idx];
        if marker == "@revoked" {
            revoked = true;
        } else if marker == "@cert-authority" {
            cert_authority = true;
        }
        rest = rest[idx..].trim_start();
    }

    let mut parts = rest.split_whitespace();
    let host_field = parts.next()?;
    let key_type = parts.next()?;
    let key_blob = parts.next()?;
    let fingerprint = fingerprint_from_key_blob(key_blob)?;

    Some(ParsedKnownHostLine {
        revoked,
        cert_authority,
        host_field: host_field.to_string(),
        key_type: key_type.to_string(),
        fingerprint,
    })
}

/// Returns default OpenSSH system `known_hosts` paths (`~/.ssh/known_hosts` +
/// `/etc/ssh/ssh_known_hosts` on Unix or `%PROGRAMDATA%\ssh\known_hosts` on Windows).
pub fn get_system_known_hosts_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = dirs::home_dir() {
        paths.push(home.join(".ssh").join("known_hosts"));
    }
    #[cfg(windows)]
    {
        let program_data =
            std::env::var("PROGRAMDATA").unwrap_or_else(|_| "C:\\ProgramData".to_string());
        paths.push(PathBuf::from(program_data).join("ssh").join("known_hosts"));
    }
    #[cfg(not(windows))]
    {
        paths.push(PathBuf::from("/etc/ssh/ssh_known_hosts"));
    }
    paths
}

pub fn read_system_known_hosts_content() -> String {
    read_known_hosts_files(&get_system_known_hosts_paths())
}

pub fn read_known_hosts_files(paths: &[PathBuf]) -> String {
    let mut combined = String::new();
    for path in paths {
        if let Ok(content) = std::fs::read_to_string(path) {
            if !content.is_empty() {
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(&content);
            }
        }
    }
    combined
}

/// Evaluates `known_hosts` content for `(hostname, port, fingerprint)`.
/// `@revoked` matching entries ALWAYS return `SystemKnownHostCheck::Revoked`,
/// overriding any non-revoked trusted entry in the same or another file.
pub fn check_known_hosts_content(
    content: &str,
    hostname: &str,
    port: u16,
    fingerprint: &str,
) -> SystemKnownHostCheck {
    let want_fp = normalize_fingerprint(fingerprint);
    if hostname.trim().is_empty() || want_fp.is_empty() || content.is_empty() {
        return SystemKnownHostCheck::Unknown;
    }

    let mut trusted = false;
    for line in content.lines() {
        let Some(entry) = parse_known_hosts_line(line) else {
            continue;
        };
        if entry.cert_authority {
            continue;
        }
        if entry.fingerprint != want_fp {
            continue;
        }
        if !host_field_matches(&entry.host_field, hostname, port) {
            continue;
        }
        if entry.revoked {
            return SystemKnownHostCheck::Revoked;
        }
        trusted = true;
    }

    if trusted {
        SystemKnownHostCheck::Trusted
    } else {
        SystemKnownHostCheck::Unknown
    }
}

pub fn check_system_known_hosts(
    hostname: &str,
    port: u16,
    fingerprint: &str,
) -> SystemKnownHostCheck {
    let content = read_system_known_hosts_content();
    check_known_hosts_content(&content, hostname, port, fingerprint)
}

pub fn is_host_key_trusted_by_system(hostname: &str, port: u16, fingerprint: &str) -> bool {
    check_system_known_hosts(hostname, port, fingerprint) == SystemKnownHostCheck::Trusted
}

/// Mirrors `classifyHostKey` in `electron/bridges/hostKeyVerifier.cjs`:
/// 1. Any record for `(host, port)` with matching fingerprint -> `Trusted`
/// 2. Record for `(host, port, keyType)` with non-matching fingerprint -> `Changed`
/// 3. Otherwise -> `Unknown`
pub fn classify_host_key(
    known_hosts: &[KnownHostRecord],
    hostname: &str,
    port: u16,
    key_type: &str,
    fingerprint: &str,
) -> HostKeyClassification {
    let want_fp = normalize_fingerprint(fingerprint);
    let want_host = normalize_hostname(hostname);
    let want_port = if port == 0 { 22 } else { port };

    let candidates: Vec<(KnownHostRecord, String)> = known_hosts
        .iter()
        .filter(|kh| {
            let (parsed_host, parsed_port) = parse_vault_known_host_pattern(&kh.hostname);
            if parsed_host.is_empty() || parsed_host == "(hashed)" {
                return false;
            }
            let kh_port = if kh.port != 0 {
                kh.port
            } else {
                parsed_port.unwrap_or(22)
            };
            parsed_host == want_host && kh_port == want_port
        })
        .filter_map(|kh| {
            let fp = get_known_host_fingerprint(kh);
            if fp.is_empty() {
                None
            } else {
                Some((kh.clone(), fp))
            }
        })
        .collect();

    if candidates.is_empty() {
        return HostKeyClassification::Unknown;
    }

    if let Some((kh, _)) = candidates.iter().find(|(_, fp)| *fp == want_fp) {
        return HostKeyClassification::Trusted {
            known_host: kh.clone(),
        };
    }

    let norm_type = key_type.trim();
    if !norm_type.is_empty() && norm_type != "unknown" {
        if let Some((kh, fp)) = candidates
            .iter()
            .find(|(kh, _)| kh.key_type.trim() == norm_type)
        {
            return HostKeyClassification::Changed {
                known_host: kh.clone(),
                expected_fingerprint: fp.clone(),
            };
        }
    }

    HostKeyClassification::Unknown
}

fn parse_vault_known_host_pattern(hostname: &str) -> (String, Option<u16>) {
    let first = hostname.trim().split(',').next().unwrap_or("").trim();
    if first.is_empty() {
        return (String::new(), None);
    }
    if let Some(rest) = first.strip_prefix('[') {
        if let Some((h, p)) = rest.split_once("]:") {
            if let Ok(port) = p.parse::<u16>() {
                return (normalize_hostname(h), Some(port));
            }
        }
    }
    (normalize_hostname(first), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_ed25519_wire_blob(seed: u8) -> Vec<u8> {
        let kt = b"ssh-ed25519";
        let pk = [seed; 32];
        let mut blob = Vec::new();
        blob.extend_from_slice(&(kt.len() as u32).to_be_bytes());
        blob.extend_from_slice(kt);
        blob.extend_from_slice(&(pk.len() as u32).to_be_bytes());
        blob.extend_from_slice(&pk);
        blob
    }

    fn make_ed25519_cert_v01_blob(seed: u8) -> Vec<u8> {
        let mut blob = Vec::new();
        let push_str = |buf: &mut Vec<u8>, bytes: &[u8]| {
            buf.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            buf.extend_from_slice(bytes);
        };
        push_str(&mut blob, b"ssh-ed25519-cert-v01@openssh.com");
        push_str(&mut blob, b"nonce123456789012345678901234567");
        push_str(&mut blob, &[seed; 32]); // inner ed25519 pubkey
        blob.extend_from_slice(&1u64.to_be_bytes()); // serial
        blob.extend_from_slice(&2u32.to_be_bytes()); // host cert type
        push_str(&mut blob, b"host-cert-1"); // key id
        push_str(&mut blob, b""); // principals
        blob.extend_from_slice(&0u64.to_be_bytes()); // valid_after
        blob.extend_from_slice(&u64::MAX.to_be_bytes()); // valid_before
        push_str(&mut blob, b""); // critical options
        push_str(&mut blob, b""); // extensions
        push_str(&mut blob, b""); // reserved
        push_str(&mut blob, b"ca-key-bytes"); // signature key
        push_str(&mut blob, b"sig-bytes"); // signature
        blob
    }

    fn hash_openssh_hostname(token: &str, salt: &[u8]) -> String {
        let mut mac = HmacSha1::new_from_slice(salt).unwrap();
        mac.update(token.as_bytes());
        let digest = mac.finalize().into_bytes();
        format!(
            "|1|{}|{}",
            base64::engine::general_purpose::STANDARD.encode(salt),
            base64::engine::general_purpose::STANDARD.encode(digest)
        )
    }

    #[test]
    fn reads_and_merges_multiple_known_hosts_files() {
        let dir = tempfile::tempdir().unwrap();
        let f1 = dir.path().join("known_hosts");
        let f2 = dir.path().join("ssh_known_hosts");
        let b1 = base64::engine::general_purpose::STANDARD.encode(make_ed25519_wire_blob(1));
        let b2 = base64::engine::general_purpose::STANDARD.encode(make_ed25519_wire_blob(2));
        std::fs::write(&f1, format!("host1.example ssh-ed25519 {b1}\n")).unwrap();
        std::fs::write(&f2, format!("[host2.example]:2222 ssh-ed25519 {b2}\n")).unwrap();

        let merged = read_known_hosts_files(&[f1, dir.path().join("missing"), f2]);
        let fp1 = fingerprint_from_key_blob(&b1).unwrap();
        let fp2 = fingerprint_from_key_blob(&b2).unwrap();

        assert_eq!(
            check_known_hosts_content(&merged, "host1.example", 22, &fp1),
            SystemKnownHostCheck::Trusted
        );
        assert_eq!(
            check_known_hosts_content(&merged, "host2.example", 2222, &fp2),
            SystemKnownHostCheck::Trusted
        );
        assert_eq!(
            check_known_hosts_content(&merged, "host2.example", 22, &fp2),
            SystemKnownHostCheck::Unknown
        );
    }

    #[test]
    fn matches_openssh_hashed_hostnames_for_bare_and_bracketed_port() {
        let blob = base64::engine::general_purpose::STANDARD.encode(make_ed25519_wire_blob(9));
        let fp = fingerprint_from_key_blob(&blob).unwrap();
        let salt1 = b"01234567890123456789";
        let salt2 = b"abcdefghij0123456789";

        let h_default = hash_openssh_hostname("example.com", salt1);
        let h_port = hash_openssh_hostname("[example.com]:2222", salt2);
        let content = format!(
            "{h_default} ssh-ed25519 {blob}\n{h_port} ssh-ed25519 {blob}\n"
        );

        assert_eq!(
            check_known_hosts_content(&content, "example.com", 22, &fp),
            SystemKnownHostCheck::Trusted
        );
        assert_eq!(
            check_known_hosts_content(&content, "EXAMPLE.COM", 22, &fp),
            SystemKnownHostCheck::Trusted
        );
        assert_eq!(
            check_known_hosts_content(&content, "example.com", 2222, &fp),
            SystemKnownHostCheck::Trusted
        );
        assert_eq!(
            check_known_hosts_content(&content, "example.com", 2200, &fp),
            SystemKnownHostCheck::Unknown
        );
    }

    #[test]
    fn revoked_marker_overrides_any_matching_trusted_entry_and_skips_ca() {
        let blob = base64::engine::general_purpose::STANDARD.encode(make_ed25519_wire_blob(5));
        let fp = fingerprint_from_key_blob(&blob).unwrap();

        let content = format!(
            "example.com ssh-ed25519 {blob}\n@revoked example.com ssh-ed25519 {blob}\n"
        );
        assert_eq!(
            check_known_hosts_content(&content, "example.com", 22, &fp),
            SystemKnownHostCheck::Revoked
        );

        let ca_only = format!("@cert-authority example.com ssh-ed25519 {blob}\n");
        assert_eq!(
            check_known_hosts_content(&ca_only, "example.com", 22, &fp),
            SystemKnownHostCheck::Unknown
        );

        let wildcard_only = format!("*.example.com ssh-ed25519 {blob}\n");
        assert_eq!(
            check_known_hosts_content(&wildcard_only, "a.example.com", 22, &fp),
            SystemKnownHostCheck::Unknown
        );
    }

    #[test]
    fn certificate_pins_inner_public_key_fingerprint() {
        let raw_inner = make_ed25519_wire_blob(77);
        let cert_blob = make_ed25519_cert_v01_blob(77);

        let extracted = extract_certificate_public_key(&cert_blob).expect("valid v01 cert");
        assert_eq!(extracted, raw_inner);

        let inner_fp = fingerprint_from_raw_wire_blob(&raw_inner);
        let cert_fp = fingerprint_from_raw_wire_blob(&cert_blob);
        assert_eq!(inner_fp, cert_fp);

        // Truncated certificate must NOT extract inner key.
        assert!(extract_certificate_public_key(&cert_blob[..cert_blob.len() - 4]).is_none());
    }

    #[test]
    fn classify_host_key_distinguishes_trusted_changed_and_unknown_by_algorithm() {
        let b1 = base64::engine::general_purpose::STANDARD.encode(make_ed25519_wire_blob(1));
        let fp1 = fingerprint_from_key_blob(&b1).unwrap();
        let b2 = base64::engine::general_purpose::STANDARD.encode(make_ed25519_wire_blob(2));
        let fp2 = fingerprint_from_key_blob(&b2).unwrap();

        let saved = vec![KnownHostRecord {
            hostname: "srv.example".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: format!("SHA256:{fp1}"),
            public_key_openssh: format!("ssh-ed25519 {b1}"),
        }];

        assert!(matches!(
            classify_host_key(&saved, "srv.example", 22, "ssh-ed25519", &fp1),
            HostKeyClassification::Trusted { .. }
        ));
        // Same host & type, different fingerprint -> Changed
        assert!(matches!(
            classify_host_key(&saved, "srv.example", 22, "ssh-ed25519", &fp2),
            HostKeyClassification::Changed { .. }
        ));
        // Same host, DIFFERENT algorithm -> Unknown (first-time prompt, not mismatch)
        assert!(matches!(
            classify_host_key(&saved, "srv.example", 22, "ssh-rsa", &fp2),
            HostKeyClassification::Unknown
        ));
    }
}
