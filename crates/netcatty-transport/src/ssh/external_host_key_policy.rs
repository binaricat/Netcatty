//! Host-key policy helpers for external OpenSSH-driven protocols (Mosh, ET)
//! (`electron/bridges/externalSshHostKeyPolicy.cjs`).
//!
//! Covers:
//! - `build_authoritative_known_hosts_content` (`11b2-066`): builds a single
//!   authoritative `known_hosts` snapshot combining vault pins with filtered
//!   global and user system `known_hosts` (excluding vault-covered hosts while
//!   preserving admin `@revoked` entries and unrelated hosts on multi-host lines)
//! - `resolve_external_strict_host_key_checking` (`11b2-067`): `"no"` when
//!   `verify_host_keys == false`, `"accept-new"` for ET, `"ask"` for Mosh
//! - `build_external_host_key_ssh_options` (`11b2-069`): emits `UserKnownHostsFile`,
//!   `GlobalKnownHostsFile`, `KnownHostsCommand=none`, and `StrictHostKeyChecking`
//!   with proper whitespace/quote escaping.

use std::path::{Path, PathBuf};

use base64::Engine as _;

use crate::ssh::system_known_hosts::{hashed_host_field_matches, normalize_hostname};
use crate::types::KnownHostRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalSshProtocol {
    Et,
    Mosh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalSshOptionStyle {
    /// Bare `KEY=VALUE` strings (e.g., ET `--ssh-option`).
    Values,
    /// `["-o", "KEY=VALUE", ...]` argv list (e.g., `ssh` / `mosh --ssh`).
    Args,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostSelector {
    pub hostname: String,
    pub port: u16,
}

pub fn format_vault_known_host_line(
    record: &KnownHostRecord,
    hostname_override: Option<&str>,
    port_override: Option<u16>,
    bare_host_field: bool,
) -> Option<String> {
    let hostname = hostname_override
        .unwrap_or(&record.hostname)
        .trim();
    if hostname.is_empty() {
        return None;
    }
    let port = port_override.unwrap_or(if record.port == 0 { 22 } else { record.port });
    let host_field = if bare_host_field || port == 22 {
        hostname.to_string()
    } else {
        format!("[{hostname}]:{port}")
    };

    let pub_key = record.public_key_openssh.trim();
    let parts: Vec<&str> = pub_key.split_whitespace().collect();
    let (key_type, key_blob) = if parts.len() >= 2
        && (parts[0].starts_with("ssh-")
            || parts[0].starts_with("ecdsa-")
            || parts[0].starts_with("sk-"))
    {
        (parts[0].to_string(), parts[1].to_string())
    } else if parts.len() == 1
        && !parts[0].is_empty()
        && !(parts[0].len() >= 7 && parts[0][..7].eq_ignore_ascii_case("SHA256:"))
    {
        let blob = base64::engine::general_purpose::STANDARD
            .decode(parts[0])
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(parts[0]))
            .ok()?;
        if blob.len() < 8 {
            return None;
        }
        let type_len = u32::from_be_bytes([blob[0], blob[1], blob[2], blob[3]]) as usize;
        if type_len == 0 || type_len > 128 || 4 + type_len > blob.len() {
            return None;
        }
        let decoded_type = std::str::from_utf8(&blob[4..4 + type_len]).ok()?;
        if !(decoded_type.starts_with("ssh-")
            || decoded_type.starts_with("ecdsa-")
            || decoded_type.starts_with("sk-"))
        {
            return None;
        }
        (decoded_type.to_string(), parts[0].to_string())
    } else {
        return None;
    };

    if key_type.is_empty() || key_blob.is_empty() {
        return None;
    }
    Some(format!("{host_field} {key_type} {key_blob}"))
}

pub fn build_vault_known_hosts_content(
    known_hosts: &[KnownHostRecord],
    connection_hostname: Option<&str>,
    connection_port: u16,
    host_key_alias: Option<&str>,
    resolved_hostname: Option<&str>,
) -> String {
    if known_hosts.is_empty() {
        return String::new();
    }
    let conn_host = connection_hostname.map(normalize_hostname).unwrap_or_default();
    let conn_port = if connection_port == 0 {
        22
    } else {
        connection_port
    };
    let alias = host_key_alias.map(str::trim).unwrap_or("");
    let resolved = resolved_hostname.map(str::trim).unwrap_or("");

    let mut lines = Vec::new();
    for kh in known_hosts {
        let host = normalize_hostname(&kh.hostname);
        let port = if kh.port == 0 { 22 } else { kh.port };
        let is_conn = !conn_host.is_empty() && host == conn_host && port == conn_port;
        let line = if is_conn && !alias.is_empty() {
            format_vault_known_host_line(kh, Some(alias), None, true)
        } else if is_conn && !resolved.is_empty() && normalize_hostname(resolved) != conn_host {
            format_vault_known_host_line(kh, Some(resolved), Some(conn_port), false)
        } else {
            format_vault_known_host_line(kh, None, None, false)
        };
        if let Some(l) = line {
            lines.push(l);
        }
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

pub fn extract_vault_host_selectors(known_hosts: &[KnownHostRecord]) -> Vec<HostSelector> {
    let mut selectors = Vec::new();
    for kh in known_hosts {
        if format_vault_known_host_line(kh, None, None, false).is_none() {
            continue;
        }
        let hostname = normalize_hostname(&kh.hostname);
        if hostname.is_empty() {
            continue;
        }
        let port = if kh.port == 0 { 22 } else { kh.port };
        selectors.push(HostSelector { hostname, port });
    }
    selectors
}

fn opens_sh_glob_matches(pattern: &str, hostname: &str) -> bool {
    let pat = pattern.to_ascii_lowercase();
    let host = normalize_hostname(hostname);
    if pat.is_empty() || host.is_empty() {
        return false;
    }
    let mut regex_src = String::from("^");
    for ch in pat.chars() {
        match ch {
            '*' => regex_src.push_str(".*"),
            '?' => regex_src.push('.'),
            '.' | '+' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\' => {
                regex_src.push('\\');
                regex_src.push(ch);
            }
            other => regex_src.push(other),
        }
    }
    regex_src.push('$');
    regex::Regex::new(&regex_src).is_ok_and(|re| re.is_match(&host))
}

fn plain_host_pattern_matches_selector(token: &str, selector: &HostSelector) -> bool {
    if token.is_empty() || token.starts_with('!') {
        return false;
    }
    if let Some(rest) = token.strip_prefix('[') {
        if let Some((pat_host, port_str)) = rest.split_once("]:") {
            if let Ok(pat_port) = port_str.parse::<u16>() {
                if pat_port != selector.port {
                    return false;
                }
                if pat_host.contains('*') || pat_host.contains('?') {
                    return opens_sh_glob_matches(pat_host, &selector.hostname);
                }
                return normalize_hostname(pat_host) == selector.hostname;
            }
        }
        return false;
    }
    if token.contains('*') || token.contains('?') {
        return selector.port == 22 && opens_sh_glob_matches(token, &selector.hostname);
    }
    normalize_hostname(token) == selector.hostname && selector.port == 22
}

fn plain_host_field_matches_selector(host_field: &str, selector: &HostSelector) -> bool {
    let mut matched_positive = false;
    for pattern in host_field.split(',') {
        let token = pattern.trim();
        if token.is_empty() {
            continue;
        }
        if let Some(neg) = token.strip_prefix('!') {
            if plain_host_pattern_matches_selector(neg, selector) {
                return false;
            }
            continue;
        }
        if plain_host_pattern_matches_selector(token, selector) {
            matched_positive = true;
        }
    }
    matched_positive
}

fn host_field_matches_any_vault_selector(host_field: &str, selectors: &[HostSelector]) -> bool {
    if selectors.is_empty() {
        return false;
    }
    let field = host_field.trim();
    if field.is_empty() {
        return false;
    }
    if field.starts_with("|1|") {
        selectors
            .iter()
            .any(|s| hashed_host_field_matches(field, &s.hostname, s.port))
    } else {
        selectors
            .iter()
            .any(|s| plain_host_field_matches_selector(field, s))
    }
}

fn rewrite_host_field_excluding_vault_hosts(
    host_field: &str,
    vault_selectors: &[HostSelector],
) -> Option<String> {
    let field = host_field.trim();
    if field.is_empty() {
        return None;
    }
    if field.starts_with("|1|") {
        if host_field_matches_any_vault_selector(field, vault_selectors) {
            return None;
        }
        return Some(field.to_string());
    }
    let mut kept = Vec::new();
    for pattern in field.split(',') {
        let token = pattern.trim();
        if token.is_empty() {
            continue;
        }
        let positive = token.strip_prefix('!').unwrap_or(token);
        let matches_vault = vault_selectors
            .iter()
            .any(|s| plain_host_pattern_matches_selector(positive, s));
        if matches_vault {
            continue;
        }
        kept.push(token);
    }
    if !kept.iter().any(|p| !p.starts_with('!')) {
        return None;
    }
    Some(kept.join(","))
}

/// Filters system `known_hosts` content excluding vault-covered hosts while
/// preserving `@revoked` lines and unrelated hosts on multi-host lines.
pub fn filter_known_hosts_content_excluding_vault_hosts(
    content: &str,
    vault_selectors: &[HostSelector],
) -> String {
    if content.trim().is_empty() {
        return String::new();
    }
    if vault_selectors.is_empty() {
        return content.trim_end().to_string();
    }

    let mut kept = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            kept.push(raw_line.trim_end().to_string());
            continue;
        }

        let mut rest = line;
        let mut marker_prefix = String::new();
        let mut revoked = false;
        while rest.starts_with('@') {
            let Some(idx) = rest.find(char::is_whitespace) else {
                rest = "";
                break;
            };
            let marker = &rest[..idx];
            marker_prefix.push_str(marker);
            marker_prefix.push(' ');
            if marker == "@revoked" {
                revoked = true;
            }
            rest = rest[idx..].trim_start();
        }
        if rest.is_empty() {
            kept.push(raw_line.trim_end().to_string());
            continue;
        }

        let mut parts = rest.split_whitespace();
        let Some(host_field) = parts.next() else {
            continue;
        };
        let tail: Vec<&str> = parts.collect();
        if host_field_matches_any_vault_selector(host_field, vault_selectors) {
            if revoked {
                kept.push(raw_line.trim_end().to_string());
                continue;
            }
            let Some(rewritten) =
                rewrite_host_field_excluding_vault_hosts(host_field, vault_selectors)
            else {
                continue;
            };
            if tail.is_empty() {
                continue;
            }
            kept.push(format!("{marker_prefix}{rewritten} {}", tail.join(" ")).trim().to_string());
            continue;
        }
        kept.push(raw_line.trim_end().to_string());
    }
    kept.join("\n")
}

pub fn default_global_known_hosts_paths() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let base = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".to_string());
        vec![
            PathBuf::from(&base).join("ssh").join("ssh_known_hosts"),
            PathBuf::from(&base).join("ssh").join("ssh_known_hosts2"),
        ]
    }
    #[cfg(not(windows))]
    {
        vec![
            PathBuf::from("/etc/ssh/ssh_known_hosts"),
            PathBuf::from("/etc/ssh/ssh_known_hosts2"),
        ]
    }
}

pub fn default_user_known_hosts_paths() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    vec![
        home.join(".ssh").join("known_hosts"),
        home.join(".ssh").join("known_hosts2"),
    ]
}

/// Builds one authoritative `known_hosts` snapshot combining vault pins with
/// filtered global and user system `known_hosts` (`11b2-066`).
/// Returns `""` when the vault has no usable pins.
pub fn build_authoritative_known_hosts_content(
    known_hosts: &[KnownHostRecord],
    hostname: &str,
    port: u16,
    host_key_alias: Option<&str>,
    resolved_hostname: Option<&str>,
    global_paths: Option<&[PathBuf]>,
    user_paths: Option<&[PathBuf]>,
) -> String {
    let conn_port = if port == 0 { 22 } else { port };
    let vault_content = build_vault_known_hosts_content(
        known_hosts,
        Some(hostname),
        conn_port,
        host_key_alias,
        resolved_hostname,
    );
    let vault_trimmed = vault_content.trim_end();
    if vault_trimmed.is_empty() {
        return String::new();
    }

    let mut selectors = extract_vault_host_selectors(known_hosts);
    let norm_host = normalize_hostname(hostname);
    let vault_pins_this_hop = selectors
        .iter()
        .any(|s| s.hostname == norm_host && s.port == conn_port);
    if vault_pins_this_hop {
        let mut extra_names = Vec::new();
        extra_names.push(norm_host.clone());
        if let Some(r) = resolved_hostname {
            let n = normalize_hostname(r);
            if !n.is_empty() && !extra_names.contains(&n) {
                extra_names.push(n);
            }
        }
        if let Some(a) = host_key_alias {
            let n = normalize_hostname(a);
            if !n.is_empty() && !extra_names.contains(&n) {
                extra_names.push(n);
            }
        }
        for name in extra_names {
            selectors.push(HostSelector {
                hostname: name.clone(),
                port: 22,
            });
            if conn_port != 22 {
                selectors.push(HostSelector {
                    hostname: name,
                    port: conn_port,
                });
            }
        }
    }

    let mut chunks = vec![vault_trimmed.to_string()];

    let globals = global_paths
        .map(|p| p.to_vec())
        .unwrap_or_else(default_global_known_hosts_paths);
    for path in globals {
        if let Ok(content) = std::fs::read_to_string(&path) {
            let filtered = filter_known_hosts_content_excluding_vault_hosts(&content, &selectors);
            if !filtered.is_empty() {
                chunks.push(filtered);
            }
        }
    }

    let users = user_paths
        .map(|p| p.to_vec())
        .unwrap_or_else(default_user_known_hosts_paths);
    for path in users {
        if let Ok(content) = std::fs::read_to_string(&path) {
            let filtered = filter_known_hosts_content_excluding_vault_hosts(&content, &selectors);
            if !filtered.is_empty() {
                chunks.push(filtered);
            }
        }
    }

    format!("{}\n", chunks.join("\n"))
}

/// Resolves OpenSSH `StrictHostKeyChecking` mode (`11b2-067`):
/// - `verify_host_keys == false` -> `"no"`
/// - `ExternalSshProtocol::Et` -> `"accept-new"`
/// - `ExternalSshProtocol::Mosh` -> `"ask"`
pub fn resolve_external_strict_host_key_checking(
    verify_host_keys: bool,
    protocol: ExternalSshProtocol,
) -> &'static str {
    if !verify_host_keys {
        return "no";
    }
    match protocol {
        ExternalSshProtocol::Et => "accept-new",
        ExternalSshProtocol::Mosh => "ask",
    }
}

/// Quotes an OpenSSH option value when it contains whitespace or double quotes.
pub fn quote_openssh_option_value(value: &str) -> String {
    if value.is_empty() || (!value.chars().any(char::is_whitespace) && !value.contains('"')) {
        return value.to_string();
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Emits OpenSSH host-key options (`UserKnownHostsFile`, `GlobalKnownHostsFile`,
/// `KnownHostsCommand=none`, `StrictHostKeyChecking=...`) (`11b2-069`).
pub fn build_external_host_key_ssh_options(
    authoritative_known_hosts_path: Option<&Path>,
    empty_known_hosts_path: Option<&Path>,
    verify_host_keys: bool,
    protocol: ExternalSshProtocol,
    style: ExternalSshOptionStyle,
) -> Vec<String> {
    let mut values = Vec::new();

    if !verify_host_keys {
        if let Some(empty_path) = empty_known_hosts_path
            .map(|p| p.to_string_lossy().trim().to_string())
            .filter(|s| !s.is_empty())
        {
            let quoted = quote_openssh_option_value(&empty_path);
            values.push(format!("UserKnownHostsFile={quoted}"));
            values.push(format!("GlobalKnownHostsFile={quoted}"));
        }
        values.push("KnownHostsCommand=none".to_string());
        values.push("StrictHostKeyChecking=no".to_string());
    } else {
        if let Some(trust_path) = authoritative_known_hosts_path
            .map(|p| p.to_string_lossy().trim().to_string())
            .filter(|s| !s.is_empty())
        {
            let quoted = quote_openssh_option_value(&trust_path);
            values.push(format!("UserKnownHostsFile={quoted}"));
            values.push(format!("GlobalKnownHostsFile={quoted}"));
            values.push("KnownHostsCommand=none".to_string());
        }
        let strict = resolve_external_strict_host_key_checking(verify_host_keys, protocol);
        values.push(format!("StrictHostKeyChecking={strict}"));
    }

    match style {
        ExternalSshOptionStyle::Values => values,
        ExternalSshOptionStyle::Args => {
            let mut args = Vec::with_capacity(values.len() * 2);
            for v in values {
                args.push("-o".to_string());
                args.push(v);
            }
            args
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_key_b64(seed: u8) -> String {
        let kt = b"ssh-ed25519";
        let pk = [seed; 32];
        let mut blob = Vec::new();
        blob.extend_from_slice(&(kt.len() as u32).to_be_bytes());
        blob.extend_from_slice(kt);
        blob.extend_from_slice(&(pk.len() as u32).to_be_bytes());
        blob.extend_from_slice(&pk);
        base64::engine::general_purpose::STANDARD.encode(blob)
    }

    #[test]
    fn resolves_strict_host_key_checking_per_protocol() {
        assert_eq!(
            resolve_external_strict_host_key_checking(false, ExternalSshProtocol::Et),
            "no"
        );
        assert_eq!(
            resolve_external_strict_host_key_checking(false, ExternalSshProtocol::Mosh),
            "no"
        );
        assert_eq!(
            resolve_external_strict_host_key_checking(true, ExternalSshProtocol::Et),
            "accept-new"
        );
        assert_eq!(
            resolve_external_strict_host_key_checking(true, ExternalSshProtocol::Mosh),
            "ask"
        );
    }

    #[test]
    fn builds_external_host_key_ssh_options_and_quotes_whitespace_paths() {
        let path_with_spaces = PathBuf::from("/tmp/Netcatty User/known_hosts");

        let et_opts = build_external_host_key_ssh_options(
            Some(&path_with_spaces),
            None,
            true,
            ExternalSshProtocol::Et,
            ExternalSshOptionStyle::Values,
        );
        assert_eq!(
            et_opts,
            vec![
                "UserKnownHostsFile=\"/tmp/Netcatty User/known_hosts\"",
                "GlobalKnownHostsFile=\"/tmp/Netcatty User/known_hosts\"",
                "KnownHostsCommand=none",
                "StrictHostKeyChecking=accept-new",
            ]
        );

        let mosh_disabled = build_external_host_key_ssh_options(
            None,
            Some(Path::new("/tmp/empty_kh")),
            false,
            ExternalSshProtocol::Mosh,
            ExternalSshOptionStyle::Args,
        );
        assert_eq!(
            mosh_disabled,
            vec![
                "-o",
                "UserKnownHostsFile=/tmp/empty_kh",
                "-o",
                "GlobalKnownHostsFile=/tmp/empty_kh",
                "-o",
                "KnownHostsCommand=none",
                "-o",
                "StrictHostKeyChecking=no",
            ]
        );
    }

    #[test]
    fn builds_authoritative_known_hosts_stripping_vault_hosts_but_keeping_revoked_and_other_hops() {
        let dir = tempfile::tempdir().unwrap();
        let global_path = dir.path().join("ssh_known_hosts");
        let user_path = dir.path().join("known_hosts");

        let k_vault = sample_key_b64(1);
        let k_sys_stale = sample_key_b64(2);
        let k_other = sample_key_b64(3);
        let k_revoked = sample_key_b64(4);

        std::fs::write(
            &global_path,
            format!(
                "@revoked target.example ssh-ed25519 {k_revoked}\n\
                 jump.example,target.example ssh-ed25519 {k_other}\n\
                 *.example ssh-ed25519 {k_sys_stale}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            &user_path,
            format!(
                "target.example ssh-ed25519 {k_sys_stale}\n\
                 unrelated.org ssh-ed25519 {k_other}\n"
            ),
        )
        .unwrap();

        let vault = vec![KnownHostRecord {
            hostname: "target.example".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: String::new(),
            public_key_openssh: format!("ssh-ed25519 {k_vault}"),
        }];

        let content = build_authoritative_known_hosts_content(
            &vault,
            "target.example",
            22,
            None,
            None,
            Some(&[global_path]),
            Some(&[user_path]),
        );

        // Vault pin present
        assert!(content.contains(&format!("target.example ssh-ed25519 {k_vault}")));
        // Admin @revoked preserved
        assert!(content.contains(&format!("@revoked target.example ssh-ed25519 {k_revoked}")));
        // Multi-host line rewritten to keep jump.example while excluding target.example
        assert!(content.contains(&format!("jump.example ssh-ed25519 {k_other}")));
        assert!(!content.contains("jump.example,target.example"));
        // Stale system pin and wildcard covering target.example stripped
        assert!(!content.contains(&k_sys_stale));
        // Unrelated user host preserved
        assert!(content.contains(&format!("unrelated.org ssh-ed25519 {k_other}")));
    }
}
