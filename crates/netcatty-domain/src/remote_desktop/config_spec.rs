use super::*;
use crate::collation::js_whitespace;

pub const DEFAULT_RDP_PORT: u16 = 3389;
pub use netcatty_quick_connect::{DEFAULT_VNC_PORT, parse_vnc_port_or_display};
pub const DEFAULT_RDP_WIDTH: u32 = 1920;
pub const DEFAULT_RDP_HEIGHT: u32 = 1080;
pub const DEFAULT_RDP_COLOR_DEPTH: u8 = 32;
pub const DEFAULT_VNC_QUALITY: u8 = 6;
pub const DEFAULT_VNC_COMPRESSION_LEVEL: u8 = 2;

/// Official `formatVncDisplayNumber` (`domain/remoteDesktop.ts:498-503`).
pub fn format_vnc_display_number(port: u16) -> Option<String> {
    if (DEFAULT_VNC_PORT..=DEFAULT_VNC_PORT + 99).contains(&port) {
        Some(format!(":{}", port - DEFAULT_VNC_PORT))
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteDesktopProtocol {
    Vnc,
    Rdp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteDesktopCredentialSource {
    Identity,
    Host,
    Prompt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteDesktopConnectionSpec {
    pub protocol: RemoteDesktopProtocol,
    pub is_companion: bool,
    pub label: String,
    pub hostname: String,
    pub host_hostname: String,
    pub port: u16,
    pub username: String,
    pub domain: String,
    pub password: Option<String>,
    pub identity_id: Option<String>,
    pub credential_source: RemoteDesktopCredentialSource,
    pub needs_password_prompt: bool,
    pub tunnel_via_host_ssh: bool,
    pub tunnel_target_host: String,
    pub host_chain: Option<HostChainConfig>,
    pub proxy_profile_id: Option<String>,
    pub proxy_config: Option<ProxyConfig>,
    pub direct_proxy: Option<bool>,
    pub rdp_config: Option<RdpConfig>,
    pub vnc_config: Option<VncConfig>,
}

pub(super) fn trim_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(|s| s.trim_matches(js_whitespace))
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(super) fn is_valid_port(port: u16) -> bool {
    port >= 1
}

/// Split Windows `DOMAIN\username` into `(username, domain)`.
/// Preserves JumpServer `user|token_uuid` and UPN `user@corp.example` verbatim.
pub fn split_windows_user_domain(
    username: Option<&str>,
    explicit_domain: Option<&str>,
) -> (String, String) {
    let raw_user = username.map(|s| s.trim_matches(js_whitespace)).unwrap_or("");
    let clean_explicit = explicit_domain.map(|s| s.trim_matches(js_whitespace)).unwrap_or("");
    if let Some((parsed_domain, parsed_user)) = raw_user.split_once('\\') {
        let domain = if !clean_explicit.is_empty() {
            clean_explicit.to_owned()
        } else {
            parsed_domain.trim_matches(js_whitespace).to_owned()
        };
        return (parsed_user.trim_matches(js_whitespace).to_owned(), domain);
    }
    (raw_user.to_owned(), clean_explicit.to_owned())
}

/// Official `sanitizeRdpConfig` (`domain/remoteDesktop.ts:539-592`):
/// strictly allowlists non-sensitive `RdpConfig` fields, strips plaintext `password`,
/// local `sharedFolders`/`localDrives`, and unknown `extras`, and clamps dimensions `200..=8192`.
pub fn sanitize_rdp_config(config: &RdpConfig) -> Option<RdpConfig> {
    let mut out = RdpConfig::default();
    let mut any = false;

    if let Some(v) = config.enabled {
        out.enabled = Some(v);
        any = true;
    }
    if let Some(v) = config.default_connect {
        out.default_connect = Some(v);
        any = true;
    }
    if let Some(p) = config.port.filter(|&p| is_valid_port(p)) {
        out.port = Some(p);
        any = true;
    }
    if let Some(d) = trim_non_empty(config.domain.as_deref()) {
        out.domain = Some(d);
        any = true;
    }
    if let Some(id) = config.identity_id.as_deref() {
        if id.is_empty() {
            out.identity_id = Some(String::new());
            any = true;
        } else if let Some(trimmed) = trim_non_empty(Some(id)) {
            out.identity_id = Some(trimmed);
            any = true;
        }
    }
    if let Some(u) = trim_non_empty(config.username.as_deref()) {
        out.username = Some(u);
        any = true;
    }
    if let Some(v) = config.use_host_credentials {
        out.use_host_credentials = Some(v);
        any = true;
    }
    if let Some(v) = config.tunnel_via_host_ssh {
        out.tunnel_via_host_ssh = Some(v);
        any = true;
    }
    if let Some(t) = trim_non_empty(config.tunnel_target_host.as_deref()) {
        out.tunnel_target_host = Some(t);
        any = true;
    }
    if let Some(m) = config.resolution_mode {
        out.resolution_mode = Some(m);
        any = true;
    }
    if let Some(m) = config.multi_monitor_mode {
        out.multi_monitor_mode = Some(m);
        any = true;
    }
    if let Some(w) = config.width {
        out.width = Some(w.clamp(200, 8192));
        any = true;
    }
    if let Some(h) = config.height {
        out.height = Some(h.clamp(200, 8192));
        any = true;
    }
    if let Some(bpp) = config.color_depth.filter(|&d| matches!(d, 16 | 24 | 32)) {
        out.color_depth = Some(bpp);
        any = true;
    }
    if let Some(v) = config.audio_enabled {
        out.audio_enabled = Some(v);
        any = true;
    }
    if let Some(v) = config.clipboard_sync {
        out.clipboard_sync = Some(v);
        any = true;
    }
    if let Some(v) = config.clipboard_files_enabled {
        out.clipboard_files_enabled = Some(v);
        any = true;
    }
    if let Some(m) = config.security_mode {
        out.security_mode = Some(m);
        any = true;
    }
    if let Some(v) = config.windows_tls {
        out.windows_tls = Some(v);
        any = true;
    }
    if let Some(v) = config.ignore_cert_errors {
        out.ignore_cert_errors = Some(v);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.load_balance_info.as_deref()) {
        out.load_balance_info = Some(s);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.alternate_shell.as_deref()) {
        out.alternate_shell = Some(s);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.shell_working_dir.as_deref()) {
        out.shell_working_dir = Some(s);
        any = true;
    }
    if let Some(v) = config.remote_application_mode {
        out.remote_application_mode = Some(v);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.remote_application_program.as_deref()) {
        out.remote_application_program = Some(s);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.remote_application_cmdline.as_deref()) {
        out.remote_application_cmdline = Some(s);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.remote_application_name.as_deref()) {
        out.remote_application_name = Some(s);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.remote_application_file.as_deref()) {
        out.remote_application_file = Some(s);
        any = true;
    }
    if let Some(s) = trim_non_empty(config.remote_application_icon.as_deref()) {
        out.remote_application_icon = Some(s);
        any = true;
    }
    if let Some(v) = config.remote_application_expand_cmdline {
        out.remote_application_expand_cmdline = Some(v);
        any = true;
    }
    if let Some(v) = config.remote_application_expand_working_dir {
        out.remote_application_expand_working_dir = Some(v);
        any = true;
    }
    if let Some(v) = config.disable_remote_app_caps_check {
        out.disable_remote_app_caps_check = Some(v);
        any = true;
    }

    // Never retain plaintext `password`, `sharedFolders`, `localDrives`, or unknown `extras`.
    out.extras.clear();
    any.then_some(out)
}

/// Official `normalizeRdpConfig` (`domain/remoteDesktop.ts:638-643`).
pub fn normalize_rdp_config(config: Option<&RdpConfig>) -> RdpConfig {
    let mut out = RdpConfig {
        port: Some(DEFAULT_RDP_PORT),
        resolution_mode: Some(RdpResolutionMode::Dynamic),
        width: Some(DEFAULT_RDP_WIDTH),
        height: Some(DEFAULT_RDP_HEIGHT),
        color_depth: Some(DEFAULT_RDP_COLOR_DEPTH),
        audio_enabled: Some(true),
        clipboard_sync: Some(true),
        clipboard_files_enabled: Some(true),
        security_mode: Some(RdpSecurityMode::Auto),
        ignore_cert_errors: Some(false),
        ..RdpConfig::default()
    };
    if let Some(s) = config.and_then(sanitize_rdp_config) {
        if s.enabled.is_some() { out.enabled = s.enabled; }
        if s.default_connect.is_some() { out.default_connect = s.default_connect; }
        if s.port.is_some() { out.port = s.port; }
        if s.domain.is_some() { out.domain = s.domain; }
        if s.identity_id.is_some() { out.identity_id = s.identity_id; }
        if s.username.is_some() { out.username = s.username; }
        if s.use_host_credentials.is_some() { out.use_host_credentials = s.use_host_credentials; }
        if s.tunnel_via_host_ssh.is_some() { out.tunnel_via_host_ssh = s.tunnel_via_host_ssh; }
        if s.tunnel_target_host.is_some() { out.tunnel_target_host = s.tunnel_target_host; }
        if s.resolution_mode.is_some() { out.resolution_mode = s.resolution_mode; }
        if s.multi_monitor_mode.is_some() { out.multi_monitor_mode = s.multi_monitor_mode; }
        if s.width.is_some() { out.width = s.width; }
        if s.height.is_some() { out.height = s.height; }
        if s.color_depth.is_some() { out.color_depth = s.color_depth; }
        if s.audio_enabled.is_some() { out.audio_enabled = s.audio_enabled; }
        if s.clipboard_sync.is_some() { out.clipboard_sync = s.clipboard_sync; }
        if s.clipboard_files_enabled.is_some() { out.clipboard_files_enabled = s.clipboard_files_enabled; }
        if s.security_mode.is_some() { out.security_mode = s.security_mode; }
        out.windows_tls = s.windows_tls;
        if s.ignore_cert_errors.is_some() { out.ignore_cert_errors = s.ignore_cert_errors; }
        if s.load_balance_info.is_some() { out.load_balance_info = s.load_balance_info; }
        if s.alternate_shell.is_some() { out.alternate_shell = s.alternate_shell; }
        if s.shell_working_dir.is_some() { out.shell_working_dir = s.shell_working_dir; }
        if s.remote_application_mode.is_some() { out.remote_application_mode = s.remote_application_mode; }
        if s.remote_application_program.is_some() { out.remote_application_program = s.remote_application_program; }
        if s.remote_application_cmdline.is_some() { out.remote_application_cmdline = s.remote_application_cmdline; }
        if s.remote_application_name.is_some() { out.remote_application_name = s.remote_application_name; }
        if s.remote_application_file.is_some() { out.remote_application_file = s.remote_application_file; }
        if s.remote_application_icon.is_some() { out.remote_application_icon = s.remote_application_icon; }
        if s.remote_application_expand_cmdline.is_some() { out.remote_application_expand_cmdline = s.remote_application_expand_cmdline; }
        if s.remote_application_expand_working_dir.is_some() { out.remote_application_expand_working_dir = s.remote_application_expand_working_dir; }
        if s.disable_remote_app_caps_check.is_some() { out.disable_remote_app_caps_check = s.disable_remote_app_caps_check; }
    }
    out
}

/// Official `sanitizeVncConfig` (`domain/remoteDesktop.ts:598-636`):
/// strips plaintext `password` and unknown `extras`, clamps `quality` & `compression_level` to `0..=9`.
pub fn sanitize_vnc_config(config: &VncConfig) -> Option<VncConfig> {
    let mut out = VncConfig::default();
    let mut any = false;

    if let Some(v) = config.enabled {
        out.enabled = Some(v);
        any = true;
    }
    if let Some(v) = config.default_connect {
        out.default_connect = Some(v);
        any = true;
    }
    if let Some(p) = config.port.filter(|&p| is_valid_port(p)) {
        out.port = Some(p);
        any = true;
    }
    if let Some(id) = config.identity_id.as_deref() {
        if id.is_empty() {
            out.identity_id = Some(String::new());
            any = true;
        } else if let Some(trimmed) = trim_non_empty(Some(id)) {
            out.identity_id = Some(trimmed);
            any = true;
        }
    }
    if let Some(u) = trim_non_empty(config.username.as_deref()) {
        out.username = Some(u);
        any = true;
    }
    if let Some(v) = config.use_host_credentials {
        out.use_host_credentials = Some(v);
        any = true;
    }
    if let Some(v) = config.tunnel_via_host_ssh {
        out.tunnel_via_host_ssh = Some(v);
        any = true;
    }
    if let Some(t) = trim_non_empty(config.tunnel_target_host.as_deref()) {
        out.tunnel_target_host = Some(t);
        any = true;
    }
    if let Some(m) = config.scaling_mode {
        out.scaling_mode = Some(m);
        any = true;
    }
    if let Some(q) = config.quality {
        out.quality = Some(q.min(9));
        any = true;
    }
    if let Some(c) = config.compression_level {
        out.compression_level = Some(c.min(9));
        any = true;
    }
    if let Some(v) = config.view_only {
        out.view_only = Some(v);
        any = true;
    }
    if let Some(v) = config.shared_session {
        out.shared_session = Some(v);
        any = true;
    }
    if let Some(v) = config.clipboard_sync {
        out.clipboard_sync = Some(v);
        any = true;
    }
    if let Some(v) = config.show_remote_cursor {
        out.show_remote_cursor = Some(v);
        any = true;
    }

    out.extras.clear();
    any.then_some(out)
}

/// Official `normalizeVncConfig` (`domain/remoteDesktop.ts:645-650`).
pub fn normalize_vnc_config(config: Option<&VncConfig>) -> VncConfig {
    let mut out = VncConfig {
        port: Some(DEFAULT_VNC_PORT),
        scaling_mode: Some(VncScalingMode::Fit),
        quality: Some(DEFAULT_VNC_QUALITY),
        compression_level: Some(DEFAULT_VNC_COMPRESSION_LEVEL),
        view_only: Some(false),
        shared_session: Some(true),
        clipboard_sync: Some(true),
        show_remote_cursor: Some(true),
        ..VncConfig::default()
    };
    if let Some(s) = config.and_then(sanitize_vnc_config) {
        if s.enabled.is_some() { out.enabled = s.enabled; }
        if s.default_connect.is_some() { out.default_connect = s.default_connect; }
        if s.port.is_some() { out.port = s.port; }
        if s.identity_id.is_some() { out.identity_id = s.identity_id; }
        if s.username.is_some() { out.username = s.username; }
        if s.use_host_credentials.is_some() { out.use_host_credentials = s.use_host_credentials; }
        if s.tunnel_via_host_ssh.is_some() { out.tunnel_via_host_ssh = s.tunnel_via_host_ssh; }
        if s.tunnel_target_host.is_some() { out.tunnel_target_host = s.tunnel_target_host; }
        if s.scaling_mode.is_some() { out.scaling_mode = s.scaling_mode; }
        if s.quality.is_some() { out.quality = s.quality; }
        if s.compression_level.is_some() { out.compression_level = s.compression_level; }
        if s.view_only.is_some() { out.view_only = s.view_only; }
        if s.shared_session.is_some() { out.shared_session = s.shared_session; }
        if s.clipboard_sync.is_some() { out.clipboard_sync = s.clipboard_sync; }
        if s.show_remote_cursor.is_some() { out.show_remote_cursor = s.show_remote_cursor; }
    }
    out
}

pub fn is_vnc_protocol(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.eq_ignore_ascii_case("vnc"))
}

pub fn is_rdp_protocol(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.eq_ignore_ascii_case("rdp"))
}

pub fn is_remote_desktop_protocol(value: Option<&str>) -> bool {
    is_vnc_protocol(value) || is_rdp_protocol(value)
}

pub(super) fn protocol_name(host: &Host) -> &str {
    host.protocol.as_ref().map(HostProtocol::as_str).unwrap_or("ssh")
}

pub(super) fn blocks_desktop_companion(host: &Host) -> bool {
    match host.protocol.as_ref() {
        Some(HostProtocol::Plugin(_)) => true,
        Some(protocol) => {
            let name = protocol.as_str();
            matches!(name, "local" | "serial") || name.starts_with("plugin:")
        }
        None => false,
    }
}

pub fn has_companion_rdp(host: &Host) -> bool {
    !blocks_desktop_companion(host)
        && !is_rdp_protocol(Some(protocol_name(host)))
        && host.rdp_config.as_ref().is_some_and(|config| config.enabled == Some(true))
}

pub fn has_companion_vnc(host: &Host) -> bool {
    !blocks_desktop_companion(host)
        && !is_vnc_protocol(Some(protocol_name(host)))
        && host.vnc_config.as_ref().is_some_and(|config| config.enabled == Some(true))
}

pub fn get_available_remote_desktop_protocols(host: &Host) -> Vec<&'static str> {
    let mut protocols = Vec::new();
    if has_companion_rdp(host) {
        protocols.push("rdp");
    }
    if has_companion_vnc(host) {
        protocols.push("vnc");
    }
    protocols
}

pub fn enabled_protocol_entry<'a>(host: &'a Host, name: &str) -> Option<&'a Value> {
    host.extras.get("protocols")?.as_array()?.iter().find(|entry| {
        entry["protocol"].as_str() == Some(name) && entry["enabled"] == true
    })
}

pub fn get_host_enabled_protocols(host: &Host) -> Vec<&'static str> {
    if blocks_desktop_companion(host) {
        return Vec::new();
    }
    let name = protocol_name(host);
    let mut protocols = Vec::new();
    if matches!(name, "ssh" | "mosh" | "et") || host.protocol.is_none()
        || enabled_protocol_entry(host, "ssh").is_some() {
        protocols.push("ssh");
    }
    if is_rdp_protocol(Some(name)) || host.rdp_config.as_ref().is_some_and(|config| config.enabled == Some(true)) {
        protocols.push("rdp");
    }
    if is_vnc_protocol(Some(name)) || host.vnc_config.as_ref().is_some_and(|config| config.enabled == Some(true)) {
        protocols.push("vnc");
    }
    if name.eq_ignore_ascii_case("telnet") || host.telnet_enabled == Some(true)
        || enabled_protocol_entry(host, "telnet").is_some() {
        protocols.push("telnet");
    }
    protocols
}

/// Companion RDP wins over companion VNC. SSH, Mosh, and ET keep their saved port.
pub fn resolve_host_default_connect_protocol(host: &Host) -> &str {
    let name = protocol_name(host);
    if matches!(name, "ssh" | "mosh" | "et") {
        if host.rdp_config.as_ref().is_some_and(|config| config.enabled == Some(true) && config.default_connect == Some(true)) {
            return "rdp";
        }
        if host.vnc_config.as_ref().is_some_and(|config| config.enabled == Some(true) && config.default_connect == Some(true)) {
            return "vnc";
        }
    }
    name
}

pub fn has_valid_rdp_fixed_resolution(
    mode: Option<RdpResolutionMode>,
    width: Option<u32>,
    height: Option<u32>,
) -> bool {
    if mode != Some(RdpResolutionMode::Fixed) {
        return true;
    }
    matches!(width, Some(value) if (200..=8192).contains(&value))
        && matches!(height, Some(value) if (200..=8192).contains(&value))
}

pub(super) fn parse_rdp_dimension(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let number: u32 = trimmed.parse().ok()?;
    (200..=8192).contains(&number).then_some(number)
}

pub fn has_valid_rdp_fixed_resolution_draft(config: &RdpConfig, width_draft: &str, height_draft: &str) -> bool {
    let pick = |draft: &str, stored: Option<u32>| {
        let draft = draft.trim();
        if draft.is_empty() {
            stored.filter(|value| (200..=8192).contains(value))
        } else {
            parse_rdp_dimension(draft)
        }
    };
    has_valid_rdp_fixed_resolution(
        config.resolution_mode,
        pick(width_draft, config.width),
        pick(height_draft, config.height),
    )
}

/// Official `resolveRemoteDesktopConnectionSpec` (`domain/remoteDesktop.ts:779-890`):
/// resolves standalone vs companion credentials (`identity -> host -> prompt`),
/// enforces companion SSH tunneling default (`127.0.0.1` unless `tunnel_via_host_ssh == Some(false)`),
/// never reads passwords from `rdpConfig`/`vncConfig`, and splits Windows `DOMAIN\user`.
pub fn resolve_remote_desktop_connection_spec(
    host: &Host,
    protocol: RemoteDesktopProtocol,
    identities: &[Identity],
) -> RemoteDesktopConnectionSpec {
    let host_proto_matches = match (protocol, host.protocol.as_ref()) {
        (RemoteDesktopProtocol::Rdp, Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp))) => true,
        (RemoteDesktopProtocol::Vnc, Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Vnc))) => true,
        _ => false,
    };
    let is_companion = !host_proto_matches;

    let rdp_cfg = (protocol == RemoteDesktopProtocol::Rdp)
        .then(|| normalize_rdp_config(host.rdp_config.as_ref()));
    let vnc_cfg = (protocol == RemoteDesktopProtocol::Vnc)
        .then(|| normalize_vnc_config(host.vnc_config.as_ref()));

    let active_port = match protocol {
        RemoteDesktopProtocol::Rdp => rdp_cfg.as_ref().and_then(|c| c.port).unwrap_or(DEFAULT_RDP_PORT),
        RemoteDesktopProtocol::Vnc => vnc_cfg.as_ref().and_then(|c| c.port).unwrap_or(DEFAULT_VNC_PORT),
    };
    let port = if is_companion {
        active_port
    } else {
        let explicit_cfg_port = match protocol {
            RemoteDesktopProtocol::Rdp => host.rdp_config.as_ref().and_then(|c| c.port).filter(|&p| is_valid_port(p)),
            RemoteDesktopProtocol::Vnc => host.vnc_config.as_ref().and_then(|c| c.port).filter(|&p| is_valid_port(p)),
        };
        explicit_cfg_port
            .or_else(|| host.port.filter(|&p| is_valid_port(p)))
            .unwrap_or(active_port)
    };

    let (cfg_tunnel_ssh, cfg_tunnel_target, cfg_identity_id, cfg_username, cfg_use_host_creds) =
        match protocol {
            RemoteDesktopProtocol::Rdp => {
                let c = rdp_cfg.as_ref().unwrap();
                (
                    c.tunnel_via_host_ssh,
                    c.tunnel_target_host.as_deref(),
                    c.identity_id.as_deref(),
                    c.username.as_deref(),
                    c.use_host_credentials,
                )
            }
            RemoteDesktopProtocol::Vnc => {
                let c = vnc_cfg.as_ref().unwrap();
                (
                    c.tunnel_via_host_ssh,
                    c.tunnel_target_host.as_deref(),
                    c.identity_id.as_deref(),
                    c.username.as_deref(),
                    c.use_host_credentials,
                )
            }
        };

    let tunnel_via_host_ssh = is_companion && cfg_tunnel_ssh != Some(false);
    let tunnel_target_host = trim_non_empty(cfg_tunnel_target).unwrap_or_else(|| "127.0.0.1".into());
    let host_hostname = host.hostname.trim().to_owned();
    let target_hostname = if tunnel_via_host_ssh {
        tunnel_target_host.clone()
    } else {
        host_hostname.clone()
    };

    let find_identity = |id: Option<&str>| -> Option<&Identity> {
        let id = id.filter(|s| !s.is_empty())?;
        identities.iter().find(|item| item.id == id)
    };

    let raw_username;
    let mut explicit_domain = if protocol == RemoteDesktopProtocol::Rdp {
        rdp_cfg
            .as_ref()
            .and_then(|c| c.domain.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let password: Option<String>;
    let mut resolved_identity_id: Option<String> = None;
    // SSH key selection is independent of the saved desktop password.
    let credential_source;

    if !is_companion {
        let identity_ref = host
            .identity_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| cfg_identity_id.filter(|s| !s.is_empty()));
        if let Some(identity) = find_identity(identity_ref) {
            resolved_identity_id = Some(identity.id.clone());
            raw_username = identity.username.clone();
            if protocol == RemoteDesktopProtocol::Rdp && explicit_domain.is_empty() {
                if let Some(d) = identity.domain.as_deref() {
                    explicit_domain = d.to_owned();
                }
            }
            password = identity.password.clone();
            credential_source = RemoteDesktopCredentialSource::Identity;
        } else {
            raw_username = if !host.username.is_empty() {
                host.username.clone()
            } else {
                cfg_username.unwrap_or("").to_owned()
            };
            password = host.password.clone();
            credential_source = if password.as_ref().is_some_and(|p| !p.is_empty()) {
                RemoteDesktopCredentialSource::Host
            } else {
                RemoteDesktopCredentialSource::Prompt
            };
        }
    } else if let Some(companion_identity) = find_identity(cfg_identity_id) {
        resolved_identity_id = Some(companion_identity.id.clone());
        raw_username = companion_identity.username.clone();
        if protocol == RemoteDesktopProtocol::Rdp && explicit_domain.is_empty() {
            if let Some(d) = companion_identity.domain.as_deref() {
                explicit_domain = d.to_owned();
            }
        }
        password = companion_identity.password.clone();
        credential_source = RemoteDesktopCredentialSource::Identity;
    } else if cfg_use_host_creds == Some(true) {
        if let Some(host_identity) = find_identity(host.identity_id.as_deref()) {
            resolved_identity_id = Some(host_identity.id.clone());
            raw_username = cfg_username
                .filter(|s| !s.is_empty())
                .unwrap_or(host_identity.username.as_str())
                .to_owned();
            if protocol == RemoteDesktopProtocol::Rdp && explicit_domain.is_empty() {
                if let Some(d) = host_identity.domain.as_deref() {
                    explicit_domain = d.to_owned();
                }
            }
            password = host_identity.password.clone();
            credential_source = RemoteDesktopCredentialSource::Identity;
        } else {
            raw_username = cfg_username
                .filter(|s| !s.is_empty())
                .unwrap_or(host.username.as_str())
                .to_owned();
            password = host.password.clone();
            credential_source = if password.as_ref().is_some_and(|p| !p.is_empty()) {
                RemoteDesktopCredentialSource::Host
            } else {
                RemoteDesktopCredentialSource::Prompt
            };
        }
    } else {
        raw_username = cfg_username.unwrap_or("").to_owned();
        password = None;
        credential_source = RemoteDesktopCredentialSource::Prompt;
    }

    let (username, domain) = if protocol == RemoteDesktopProtocol::Rdp {
        split_windows_user_domain(Some(&raw_username), Some(&explicit_domain))
    } else {
        (raw_username.trim().to_owned(), String::new())
    };
    let needs_password_prompt = !password.as_ref().is_some_and(|p| !p.is_empty());

    let final_rdp = rdp_cfg.map(|mut c| {
        c.port = Some(port);
        if !domain.is_empty() {
            c.domain = Some(domain.clone());
        }
        c
    });
    let final_vnc = vnc_cfg.map(|mut c| {
        c.port = Some(port);
        c
    });

    RemoteDesktopConnectionSpec {
        protocol,
        is_companion,
        label: trim_non_empty(Some(&host.label)).unwrap_or_else(|| host_hostname.clone()),
        hostname: target_hostname,
        host_hostname,
        port,
        username,
        domain,
        password,
        identity_id: resolved_identity_id,
        credential_source,
        needs_password_prompt,
        tunnel_via_host_ssh,
        tunnel_target_host,
        host_chain: host.host_chain.clone(),
        proxy_profile_id: host.proxy_profile_id.clone(),
        proxy_config: host.proxy_config.clone(),
        direct_proxy: host.direct_proxy,
        rdp_config: final_rdp,
        vnc_config: final_vnc,
    }
}

// ============================================================================
// `.rdp` File Decoder, Parser & Generator (`domain/rdpFileParser.ts`)
// ============================================================================

