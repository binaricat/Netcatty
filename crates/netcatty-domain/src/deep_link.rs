//! `ssh://` and `jms://` deep-link parsing and host dispatch.
//!
//! Mirrors `domain/sshDeepLink.ts` and `domain/jmsDeepLink.ts` at
//! `binaricat/Netcatty@2006ae156`. Quick Connect (`protocol::parse_quick_connect`)
//! stays a separate typed-address parser. OS protocol registration is not part of
//! this module.

pub mod telnet;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use percent_encoding::percent_decode_str;
use serde_json::{Map, Value};

use crate::models::{
    BuiltInHostProtocol, Host, HostAuthMethod, HostProtocol, RdpConfig, VncConfig,
};
use crate::remote_desktop::{parse_rdp_file, parsed_rdp_file_to_rdp_config};

const DEFAULT_SSH_PORT: u16 = 22;
const JMS_PREFIX: &str = "jms://";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshDeepLinkTarget {
    pub raw_url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub hostname: String,
    pub port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JmsDeepLinkTarget {
    pub protocol: String,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub label: String,
    pub domain: Option<String>,
    pub rdp_config: Option<RdpConfig>,
    pub vnc_config: Option<VncConfig>,
    pub raw_rdp_file_content: Option<String>,
    pub raw_rdp_file_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JmsDeepLinkParse {
    Target(JmsDeepLinkTarget),
    UnsupportedProtocol { protocol: String },
    Invalid,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SshDeepLinkPlan {
    ConnectSaved(Host),
    ConnectEphemeral(Host),
    OpenDraft(Host),
}

pub fn parse_ssh_deep_link(raw_url: &str) -> Option<SshDeepLinkTarget> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("ssh") {
        return None;
    }
    let hostname = parsed.host_str().map(normalize_hostname)?;
    if hostname.is_empty() {
        return None;
    }
    let port = parsed.port();
    if port == Some(0) {
        return None;
    }
    let username = parsed.username();
    let username = if username.is_empty() {
        None
    } else {
        let decoded = decode_component(username).trim().to_string();
        (!decoded.is_empty()).then_some(decoded)
    };
    let password = parsed.password().filter(|value| !value.is_empty()).map(decode_component);
    Some(SshDeepLinkTarget {
        raw_url: trimmed.to_string(),
        username,
        password,
        hostname,
        port,
    })
}

pub fn should_handle_ssh_deep_link(raw_url: &str, enabled: bool) -> bool {
    enabled && parse_ssh_deep_link(raw_url).is_some()
}

pub fn find_ssh_deep_link_host<'a>(
    hosts: &'a [Host],
    target: &SshDeepLinkTarget,
) -> Option<&'a Host> {
    let target_host = normalize_hostname(&target.hostname);
    let target_port = target.port.unwrap_or(DEFAULT_SSH_PORT);
    let mut matched = hosts.iter().filter(|host| {
        if !is_primary_ssh_host(host) {
            return false;
        }
        if normalize_hostname(&host.hostname) != target_host {
            return false;
        }
        if let Some(username) = target.username.as_deref() {
            if host.username.trim() != username {
                return false;
            }
        }
        host.port.unwrap_or(DEFAULT_SSH_PORT) == target_port
    });
    let first = matched.next()?;
    matched.next().is_none().then_some(first)
}

// A bastion's one-shot local forward can disappear after a failed first
// handshake. Include the supported legacy algorithms on these SSH links
// only, keeping modern algorithms first and explicit host choices intact.
fn loopback_legacy_default(hostname: &str) -> Option<bool> {
    matches!(
        normalize_hostname(hostname).as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
    .then_some(true)
}

pub fn build_ssh_deep_link_connection_host(host: &Host) -> Host {
    let mut host = host.clone();
    host.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh));
    host.mosh_enabled = Some(false);
    host.et_enabled = Some(false);
    host.legacy_algorithms = host
        .legacy_algorithms
        .or_else(|| loopback_legacy_default(&host.hostname));
    host
}

pub fn build_ssh_deep_link_host_draft(target: &SshDeepLinkTarget, id: &str, now: i64) -> Host {
    Host {
        id: id.to_string(),
        label: connection_label(target.username.as_deref(), &target.hostname),
        hostname: target.hostname.clone(),
        username: target.username.clone().unwrap_or_default(),
        port: target.port,
        group: Some(String::new()),
        tags: Vec::new(),
        os: "linux".into(),
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
        ssh_input_compatibility: Some(false),
        legacy_algorithms: loopback_legacy_default(&target.hostname),
        created_at: Some(now),
        ..Host::default()
    }
}

pub fn build_ssh_deep_link_open_host(
    hosts: &[Host],
    target: &SshDeepLinkTarget,
    id: &str,
    now: i64,
) -> Host {
    match find_ssh_deep_link_host(hosts, target) {
        Some(host) => build_ssh_deep_link_connection_host(host),
        None => build_ssh_deep_link_connection_host(&build_ssh_deep_link_host_draft(target, id, now)),
    }
}

pub fn build_ssh_deep_link_ephemeral_host(target: &SshDeepLinkTarget, id: &str, now: i64) -> Host {
    let mut host = build_ssh_deep_link_host_draft(target, id, now);
    apply_one_time_password(&mut host, target.password.as_deref());
    host.mosh_enabled = Some(false);
    host.et_enabled = Some(false);
    mark_ephemeral(&mut host);
    host
}

/// Keep non-credential settings from the group-resolved saved host, then clear
/// `group` so a later effective-host pass cannot put vault credentials back.
pub fn build_ssh_deep_link_ephemeral_host_from_saved(
    effective_saved_host: &Host,
    target: &SshDeepLinkTarget,
    id: &str,
    now: i64,
) -> Host {
    let mut host = effective_saved_host.clone();
    host.id = id.to_string();
    host.created_at = Some(now);
    if let Some(username) = target.username.clone() {
        host.username = username;
    }
    apply_one_time_password(&mut host, target.password.as_deref());
    host.extras.remove("gpuiHostPassword");
    host.identity_id = None;
    host.identity_file_id = None;
    host.identity_file_paths = None;
    host.save_password = Some(false);
    host.group = Some(String::new());
    host.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh));
    host.mosh_enabled = Some(false);
    host.et_enabled = Some(false);
    host.legacy_algorithms = host
        .legacy_algorithms
        .or_else(|| loopback_legacy_default(&target.hostname));
    mark_ephemeral(&mut host);
    host.backed_by_saved_host = Some(true);
    host
}

pub fn plan_ssh_deep_link(
    target: &SshDeepLinkTarget,
    matched_effective: Option<&Host>,
    original: Option<&Host>,
    id: &str,
    now: i64,
) -> SshDeepLinkPlan {
    if target.password.is_some() {
        let host = match matched_effective {
            Some(saved) => build_ssh_deep_link_ephemeral_host_from_saved(saved, target, id, now),
            None => build_ssh_deep_link_ephemeral_host(target, id, now),
        };
        return SshDeepLinkPlan::ConnectEphemeral(host);
    }
    match original {
        Some(saved) => {
            let mut connection = build_ssh_deep_link_connection_host(saved);
            // A saved connection resolves group defaults again when dialing.
            // Do not install a synthetic host override over an inherited choice.
            if matched_effective.is_some_and(|host| host.legacy_algorithms.is_some()) {
                connection.legacy_algorithms = saved.legacy_algorithms;
            }
            SshDeepLinkPlan::ConnectSaved(connection)
        }
        None => SshDeepLinkPlan::OpenDraft(build_ssh_deep_link_host_draft(target, id, now)),
    }
}

pub fn is_supported_jms_protocol(protocol: &str) -> bool {
    matches!(
        protocol.to_ascii_lowercase().as_str(),
        "ssh" | "sftp" | "telnet" | "rdp" | "vnc"
    )
}

pub fn parse_jms_deep_link(raw_url: &str) -> Option<JmsDeepLinkTarget> {
    let payload = parse_jms_payload(raw_url)?;
    let protocol = non_empty_string(payload.get("protocol"))?.to_ascii_lowercase();
    extract_jms_target(&payload, &protocol)
}

pub fn parse_jms_deep_link_result(raw_url: &str) -> JmsDeepLinkParse {
    let Some(payload) = parse_jms_payload(raw_url) else {
        return JmsDeepLinkParse::Invalid;
    };
    let Some(protocol) = non_empty_string(payload.get("protocol")).map(|value| value.to_ascii_lowercase())
    else {
        return JmsDeepLinkParse::Invalid;
    };
    if !is_supported_jms_protocol(&protocol) {
        return JmsDeepLinkParse::UnsupportedProtocol { protocol };
    }
    match extract_jms_target(&payload, &protocol) {
        Some(target) => JmsDeepLinkParse::Target(target),
        None => JmsDeepLinkParse::Invalid,
    }
}

pub fn build_jms_deep_link_ephemeral_host(target: &JmsDeepLinkTarget, id: &str, now: i64) -> Host {
    let protocol = target.protocol.to_ascii_lowercase();
    if protocol == "rdp" || protocol == "vnc" {
        return build_jms_desktop_host(target, id, now, protocol == "rdp");
    }
    let mut host = Host {
        id: id.to_string(),
        label: target.label.clone(),
        hostname: target.hostname.clone(),
        username: target.username.clone(),
        port: Some(target.port),
        password: (!target.password.is_empty()).then(|| target.password.clone()),
        auth_method: (!target.password.is_empty()).then_some(HostAuthMethod::Password),
        save_password: Some(false),
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
        group: Some(String::new()),
        tags: Vec::new(),
        os: "linux".into(),
        created_at: Some(now),
        mosh_enabled: Some(false),
        et_enabled: Some(false),
        ..Host::default()
    };
    if protocol == "sftp" {
        host.auto_open_sftp_panel = Some(true);
    }
    mark_ephemeral(&mut host);
    host
}

/// `ssh://` and `jms://` arguments, in argv order. Other schemes stay with their own handlers.
pub const DEFAULT_TELNET_PORT: u16 = 23;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelnetDeepLinkTarget {
    pub raw_url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub hostname: String,
    pub port: u16,
}

pub fn parse_telnet_deep_link(raw_url: &str) -> Option<TelnetDeepLinkTarget> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("telnet") {
        return None;
    }
    let hostname = parsed.host_str().map(normalize_hostname)?;
    if hostname.is_empty() {
        return None;
    }
    let port = match parsed.port() {
        Some(0) => return None,
        Some(p) => p,
        None => DEFAULT_TELNET_PORT,
    };
    let username = parsed.username();
    let username = if username.is_empty() {
        None
    } else {
        let decoded = decode_component(username).trim().to_string();
        (!decoded.is_empty()).then_some(decoded)
    };
    let password = parsed
        .password()
        .filter(|value| !value.is_empty())
        .map(decode_component);
    Some(TelnetDeepLinkTarget {
        raw_url: trimmed.to_string(),
        username,
        password,
        hostname,
        port,
    })
}

pub fn should_handle_telnet_deep_link(raw_url: &str, enabled: bool) -> bool {
    enabled && parse_telnet_deep_link(raw_url).is_some()
}

pub fn build_telnet_deep_link_ephemeral_host(
    target: &TelnetDeepLinkTarget,
    id: &str,
    now_ms: i64,
) -> Host {
    let mut host = Host {
        id: id.to_string(),
        label: connection_label(target.username.as_deref(), &target.hostname),
        group: Some(String::new()),
        hostname: target.hostname.clone(),
        port: Some(target.port),
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),
        telnet_enabled: Some(true),
        telnet_port: Some(target.port),
        telnet_username: target.username.clone(),
        telnet_password: target.password.clone(),
        save_password: Some(false),
        mosh_enabled: Some(false),
        et_enabled: Some(false),
        username: target.username.clone().unwrap_or_default(),
        created_at: Some(now_ms),
        ..Host::default()
    };
    host.ephemeral = Some(true);
    host
}

/// Check whether a Keychain identity can be selected in Quick Connect without
/// clobbering a JumpServer composite login (`user@asset@bastion`, VAULT-01).
pub fn is_quick_connect_identity_compatible(
    identity_username: &str,
    is_jump_server_login: bool,
    target_username: Option<&str>,
) -> bool {
    if !is_jump_server_login {
        return true;
    }
    let id_user = identity_username.trim();
    if id_user.is_empty() {
        return true;
    }
    target_username
        .map(str::trim)
        .is_some_and(|target| !target.is_empty() && target.eq_ignore_ascii_case(id_user))
}

pub fn collect_scheme_deep_links(args: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<String> {
    args.into_iter()
        .filter_map(|arg| {
            let raw = arg.as_ref().trim();
            let lower = raw.to_ascii_lowercase();
            (lower.starts_with("ssh://")
                || lower.starts_with("jms://")
                || lower.starts_with("telnet://"))
            .then(|| raw.to_string())
        })
        .collect()
}

pub fn host_is_ephemeral(host: &Host) -> bool {
    host.is_ephemeral()
}

pub fn host_opens_sftp_panel(host: &Host) -> bool {
    host.effective_auto_open_sftp_panel() == Some(true)
}

fn build_jms_desktop_host(target: &JmsDeepLinkTarget, id: &str, now: i64, rdp: bool) -> Host {
    let password = (!target.password.is_empty()).then(|| target.password.clone());
    let mut rdp_config = target.rdp_config.clone().unwrap_or_else(|| RdpConfig {
        port: Some(target.port),
        ..RdpConfig::default()
    });
    rdp_config.port = Some(target.port);
    if let Some(domain) = target.domain.clone().filter(|value| !value.is_empty()) {
        rdp_config.domain = Some(domain);
    }
    rdp_config.extras.remove("password");
    let mut vnc_config = target.vnc_config.clone().unwrap_or_default();
    vnc_config.port = Some(target.port);
    vnc_config.extras.remove("password");
    let mut host = Host {
        id: id.to_string(),
        label: target.label.clone(),
        hostname: target.hostname.clone(),
        username: target.username.clone(),
        port: Some(target.port),
        password,
        save_password: Some(false),
        auth_method: (!target.password.is_empty()).then_some(HostAuthMethod::Password),
        auth_policy_version: (!target.password.is_empty()).then_some(1),
        group: Some(String::new()),
        tags: Vec::new(),
        os: if rdp { "windows" } else { "linux" }.into(),
        os_override: Some(if rdp { "windows" } else { "auto" }.into()),
        protocol: Some(HostProtocol::BuiltIn(if rdp {
            BuiltInHostProtocol::Rdp
        } else {
            BuiltInHostProtocol::Vnc
        })),
        ssh_input_compatibility: Some(false),
        mosh_enabled: Some(false),
        et_enabled: Some(false),
        created_at: Some(now),
        rdp_config: rdp.then_some(rdp_config),
        vnc_config: (!rdp).then_some(vnc_config),
        ..Host::default()
    };
    mark_ephemeral(&mut host);
    host
}

fn extract_jms_target(payload: &Map<String, Value>, protocol: &str) -> Option<JmsDeepLinkTarget> {
    if protocol == "rdp" {
        if let Some(embedded) = extract_embedded_rdp_target(payload) {
            return Some(embedded);
        }
    }
    let token = payload.get("token").and_then(Value::as_object);
    let token_id = non_empty_string(token.and_then(|token| token.get("id")).or_else(|| payload.get("id")))?;
    let token_value =
        non_empty_string(token.and_then(|token| token.get("value")).or_else(|| payload.get("value")))?;
    let endpoint = payload.get("endpoint").and_then(Value::as_object)?;
    let hostname = non_empty_string(endpoint.get("host"))?;
    let port = endpoint_port(endpoint, protocol)?;
    let asset = payload.get("asset").and_then(Value::as_object);
    let label = non_empty_string(asset.and_then(|asset| asset.get("name")))
        .or_else(|| non_empty_string(payload.get("name")))
        .unwrap_or_else(|| hostname.clone());
    Some(JmsDeepLinkTarget {
        protocol: protocol.to_string(),
        hostname,
        port,
        username: format!("JMS-{token_id}"),
        password: token_value,
        label,
        domain: None,
        rdp_config: None,
        vnc_config: None,
        raw_rdp_file_content: None,
        raw_rdp_file_name: None,
    })
}

fn extract_embedded_rdp_target(payload: &Map<String, Value>) -> Option<JmsDeepLinkTarget> {
    let file = payload.get("file").and_then(Value::as_object)?;
    let raw_content = file.get("content").and_then(Value::as_str).unwrap_or("");
    if raw_content.trim().is_empty() {
        return None;
    }
    let parsed = parse_rdp_file(raw_content);
    if parsed.hostname.is_empty() {
        return None;
    }
    let token = payload.get("token").and_then(Value::as_object);
    let token_id = non_empty_string(token.and_then(|token| token.get("id")).or_else(|| payload.get("id")));
    let token_value =
        non_empty_string(token.and_then(|token| token.get("value")).or_else(|| payload.get("value")));
    let asset = payload.get("asset").and_then(Value::as_object);
    let file_name = non_empty_string(file.get("name"));
    let file_base = file_name.as_deref().map(|name| strip_rdp_suffix(name).trim().to_string());
    let label = non_empty_string(asset.and_then(|asset| asset.get("name")))
        .or_else(|| non_empty_string(payload.get("name")))
        .or_else(|| file_base.filter(|name| !name.is_empty()))
        .unwrap_or_else(|| parsed.hostname.clone());
    let username = if parsed.username.is_empty() {
        token_id.as_deref().map(|id| format!("JMS-{id}")).unwrap_or_default()
    } else {
        parsed.username.clone()
    };
    Some(JmsDeepLinkTarget {
        protocol: "rdp".into(),
        hostname: parsed.hostname.clone(),
        port: parsed.port,
        username,
        password: token_value.unwrap_or_default(),
        label,
        domain: parsed.domain.clone(),
        rdp_config: Some(parsed_rdp_file_to_rdp_config(&parsed)),
        vnc_config: None,
        raw_rdp_file_content: Some(raw_content.to_string()),
        raw_rdp_file_name: file_name,
    })
}

fn endpoint_port(endpoint: &Map<String, Value>, protocol: &str) -> Option<u16> {
    if let Some(value) = endpoint.get("port").filter(|value| !value.is_null()) {
        return parse_port_value(value);
    }
    let alternate = match protocol {
        "rdp" => "rdp_port",
        "vnc" => "vnc_port",
        _ => return None,
    };
    endpoint.get(alternate).filter(|value| !value.is_null()).and_then(parse_port_value)
}

fn parse_port_value(value: &Value) -> Option<u16> {
    match value {
        Value::Number(number) => {
            let port = number.as_u64()?;
            (1..=65535).contains(&port).then_some(port as u16)
        }
        Value::String(text) => {
            let port = text.trim().parse::<u16>().ok()?;
            (1..=65535).contains(&port).then_some(port)
        }
        _ => None,
    }
}

fn parse_jms_payload(raw_url: &str) -> Option<Map<String, Value>> {
    let trimmed = raw_url.trim();
    let encoded = trimmed
        .get(..JMS_PREFIX.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(JMS_PREFIX))
        .map(|_| trimmed[JMS_PREFIX.len()..].trim_end_matches('/'))?;
    if encoded.is_empty() {
        return None;
    }
    let json_text = decode_base64_payload(encoded)?;
    let parsed: Value = serde_json::from_str(&json_text).ok()?;
    parsed.as_object().cloned()
}

fn decode_base64_payload(encoded: &str) -> Option<String> {
    let mut normalized = encoded.replace('-', "+").replace('_', "/");
    while !normalized.len().is_multiple_of(4) {
        normalized.push('=');
    }
    let bytes = BASE64.decode(normalized).ok()?;
    String::from_utf8(bytes).ok()
}

fn non_empty_string(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn apply_one_time_password(host: &mut Host, password: Option<&str>) {
    if let Some(password) = password {
        host.password = Some(password.to_string());
        host.auth_method = Some(HostAuthMethod::Password);
    }
    host.save_password = Some(false);
}

fn mark_ephemeral(host: &mut Host) {
    host.ephemeral = Some(true);
}

fn strip_rdp_suffix(name: &str) -> &str {
    let trimmed = name.trim();
    trimmed
        .get(..trimmed.len().saturating_sub(4))
        .filter(|_| trimmed.len() >= 4 && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case(".rdp"))
        .unwrap_or(trimmed)
}

fn connection_label(username: Option<&str>, hostname: &str) -> String {
    match username {
        Some(username) => format!("{username}@{hostname}"),
        None => hostname.to_owned(),
    }
}

fn is_primary_ssh_host(host: &Host) -> bool {
    matches!(
        host.protocol,
        None | Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh))
    )
}

fn normalize_hostname(value: &str) -> String {
    let trimmed = value.trim();
    let unwrapped = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(trimmed);
    unwrapped.to_ascii_lowercase()
}

fn decode_component(value: &str) -> String {
    // Electron falls back to the complete original component when decodeURIComponent
    // fails. Partial decoding can select a different saved username.
    if value.split('%').skip(1).any(|part| {
        part.len() < 2 || !part.as_bytes()[..2].iter().all(u8::is_ascii_hexdigit)
    }) {
        return value.to_owned();
    }
    percent_decode_str(value)
        .decode_utf8()
        .map(|decoded| decoded.into_owned())
        .unwrap_or_else(|_| value.to_owned())
}

#[cfg(test)]
mod tests;
