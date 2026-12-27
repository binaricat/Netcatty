//! Transport protocol precedence (`telnet -> et -> mosh -> ssh`) and Quick Connect URI parser.

use url::Url;

use crate::error::DomainError;
use crate::host_tree::format_host_port;
use crate::models::{BuiltInHostProtocol, Host, HostProtocol};

/// Only local Windows IPC paths qualify as serial endpoints.
pub fn is_windows_named_pipe_path(path: &str) -> bool {
    let normalized = path.trim().to_ascii_lowercase();
    normalized.strip_prefix(r"\\.\pipe\")
        .or_else(|| normalized.strip_prefix(r"\\?\pipe\"))
        .is_some_and(|name| !name.is_empty() && !name.contains(['\r', '\n', '\0']))
}

/// A saved SSH-compatible endpoint can be used as a jump regardless of its terminal transport flags.
pub fn can_serve_as_ssh_jump_host(protocol: Option<&HostProtocol>) -> bool {
    matches!(protocol, None | Some(HostProtocol::BuiltIn(
        BuiltInHostProtocol::Ssh | BuiltInHostProtocol::Mosh | BuiltInHostProtocol::Et
    )))
}

/// Select the protocol for a terminal session after applying its host overrides.
pub fn resolve_terminal_protocol(host: &Host) -> HostProtocol {
    use BuiltInHostProtocol::{Et, Local, Mosh, Ssh};

    if let Some(protocol) = &host.protocol {
        if protocol != &HostProtocol::BuiltIn(Ssh) {
            return protocol.clone();
        }
    }
    HostProtocol::BuiltIn(if host.mosh_enabled == Some(true) {
        Mosh
    } else if host.et_enabled == Some(true) {
        Et
    } else if host.hostname == "localhost" {
        Local
    } else {
        Ssh
    })
}

/// Roaming shell flags suppress the saved device type on the session host only.
pub fn suppress_device_type_for_shell_transport(mut host: Host) -> Host {
    if host.mosh_enabled == Some(true) || host.et_enabled == Some(true) {
        host.device_type = None;
    }
    host
}

/// Offer Electron's #2367 opt-in only for an effective plain SSH host.
/// A manual vendor selection affects the suggestion, not the transport probe.
pub fn suggest_network_device_mode(host: &Host) -> bool {
    crate::appearance::is_saved_vault_host(Some(host))
        && host.device_type.as_deref() != Some("network")
        && resolve_terminal_protocol(host).as_str() == "ssh"
        && crate::host_tree::classify_distro_id(Some(crate::host_tree::get_effective_host_distro(host)))
            == crate::host_tree::DeviceClass::NetworkDevice
}

pub const NETWORK_DEVICE_TIP_PREFIX: &str = "netcatty_network_device_suggest_handled_v1:";

pub fn is_terminal_network_device(host: &Host) -> bool {
    host.device_type.as_deref() == Some("network")
        || crate::host_tree::classify_distro_id(host.distro.as_deref()) == crate::host_tree::DeviceClass::NetworkDevice
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalDropMode {
    LocalPaths,
    Zmodem,
    RemoteFiles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalDropPolicy {
    pub mode: TerminalDropMode,
    pub zmodem_sftp_fallback: bool,
    pub uses_source_ssh: bool,
}

/// External drops follow the declared host, even when an SSH target runs a local PTY.
pub fn terminal_drop_policy(protocol: Option<&str>, roaming: bool, network: bool) -> TerminalDropPolicy {
    let mode = if protocol == Some("local") {
        TerminalDropMode::LocalPaths
    } else if !network && (roaming || matches!(protocol, Some("ssh" | "serial" | "telnet"))) {
        TerminalDropMode::Zmodem
    } else {
        TerminalDropMode::RemoteFiles
    };
    TerminalDropPolicy {
        mode,
        zmodem_sftp_fallback: protocol == Some("ssh") || roaming,
        uses_source_ssh: !roaming && matches!(protocol, None | Some("ssh")),
    }
}

/// Determine the preferred transport for a host, matching desktop/iOS parity:
/// - Explicit non-SSH primary protocols (`local`, `serial`, `rdp`, `vnc`, `telnet`, `plugin:*`) win.
/// - For terminal/SSH hosts, flag precedence is strictly: **telnet -> et -> mosh -> ssh**.
pub fn preferred_transport(host: &Host) -> HostProtocol {
    if let Some(ref proto) = host.protocol {
        match proto {
            HostProtocol::Plugin(_) => return proto.clone(),
            HostProtocol::BuiltIn(
                BuiltInHostProtocol::Local
                | BuiltInHostProtocol::Serial
                | BuiltInHostProtocol::Rdp
                | BuiltInHostProtocol::Vnc
                | BuiltInHostProtocol::Telnet,
            ) => return proto.clone(),
            HostProtocol::BuiltIn(BuiltInHostProtocol::Et) => {
                if host.telnet_enabled == Some(true) {
                    return HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet);
                }
                return proto.clone();
            }
            HostProtocol::BuiltIn(BuiltInHostProtocol::Mosh) => {
                if host.telnet_enabled == Some(true) {
                    return HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet);
                }
                if host.et_enabled == Some(true) {
                    return HostProtocol::BuiltIn(BuiltInHostProtocol::Et);
                }
                return proto.clone();
            }
            HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh) => {}
        }
    }

    if host.telnet_enabled == Some(true) {
        return HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet);
    }
    if host.et_enabled == Some(true) {
        return HostProtocol::BuiltIn(BuiltInHostProtocol::Et);
    }
    if host.mosh_enabled == Some(true) {
        return HostProtocol::BuiltIn(BuiltInHostProtocol::Mosh);
    }
    HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)
}

/// Whether this host supports SFTP file browsing.
pub fn supports_sftp(host: &Host) -> bool {
    matches!(
        preferred_transport(host),
        HostProtocol::BuiltIn(
            BuiltInHostProtocol::Ssh | BuiltInHostProtocol::Mosh | BuiltInHostProtocol::Et
        )
    )
}

/// Effective display port for the host's preferred transport.
pub fn display_port(host: &Host) -> u16 {
    match preferred_transport(host) {
        HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet) => {
            host.telnet_port.or(host.port).unwrap_or(23)
        }
        HostProtocol::BuiltIn(BuiltInHostProtocol::Et) => host.et_port.unwrap_or(2022),
        HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp) => host
            .rdp_config
            .as_ref()
            .and_then(|r| r.port)
            .or(host.port)
            .unwrap_or(3389),
        HostProtocol::BuiltIn(BuiltInHostProtocol::Vnc) => host
            .vnc_config
            .as_ref()
            .and_then(|v| v.port)
            .or(host.port)
            .unwrap_or(5900),
        HostProtocol::BuiltIn(BuiltInHostProtocol::Local | BuiltInHostProtocol::Serial) => 0,
        _ => host.port.unwrap_or(22),
    }
}

/// Formatted `user@host:port` (or serial path / local shell) summary for headers and cards.
pub fn connection_address(host: &Host) -> String {
    match preferred_transport(host) {
        HostProtocol::BuiltIn(BuiltInHostProtocol::Serial) => host
            .serial_config
            .as_ref()
            .map(|s| format!("{} @ {}", s.path, s.baud_rate))
            .unwrap_or_else(|| host.hostname.clone()),
        HostProtocol::BuiltIn(BuiltInHostProtocol::Local) => host
            .local_shell_name
            .clone()
            .or_else(|| host.local_shell.clone())
            .unwrap_or_else(|| "Local Shell".to_string()),
        _ => {
            let port = display_port(host);
            let default_port = preferred_transport(host)
                .built_in()
                .map(BuiltInHostProtocol::default_port)
                .unwrap_or(22);
            let hp = if port > 0 && port != default_port {
                format_host_port(&host.hostname, Some(port))
            } else {
                host.hostname.clone()
            };
            if host.username.is_empty() {
                hp
            } else {
                format!("{}@{hp}", host.username)
            }
        }
    }
}

/// Parsed Quick Connect target supporting `user@host:port`, `ssh://`, `telnet://`, `mosh://`,
/// `et://`, `rdp://`, `vnc://`, `serial://`, and JumpServer `jms://` deep links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConnectTarget {
    pub protocol: BuiltInHostProtocol,
    pub hostname: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub auto_open_sftp: bool,
    pub raw_uri: Option<String>,
}

pub fn parse_quick_connect(input: &str) -> Result<QuickConnectTarget, DomainError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(DomainError::Validation("empty quick-connect input".into()));
    }

    // Handle scheme URIs (`ssh://`, `telnet://`, `rdp://`, `vnc://`, `mosh://`, `et://`, `jms://`, `serial://`)
    if let Some(scheme_end) = trimmed.find("://") {
        let scheme = trimmed[..scheme_end].to_ascii_lowercase();
        if scheme == "jms" {
            // JumpServer deep link: `jms://<base64-or-url>` — preserve payload in raw_uri.
            let rest = &trimmed[scheme_end + 3..];
            if rest.is_empty() {
                return Err(DomainError::Validation("empty jms:// payload".into()));
            }
            return Ok(QuickConnectTarget {
                protocol: BuiltInHostProtocol::Ssh,
                hostname: rest.to_string(),
                port: 22,
                username: None,
                password: None,
                auto_open_sftp: false,
                raw_uri: Some(trimmed.to_string()),
            });
        }
        if scheme == "serial" {
            let path = &trimmed[scheme_end + 3..];
            if path.is_empty() {
                return Err(DomainError::Validation("missing serial port path".into()));
            }
            return Ok(QuickConnectTarget {
                protocol: BuiltInHostProtocol::Serial,
                hostname: path.to_string(),
                port: 0,
                username: None,
                password: None,
                auto_open_sftp: false,
                raw_uri: Some(trimmed.to_string()),
            });
        }

        let (protocol, auto_open_sftp) = match scheme.as_str() {
            "ssh" => (BuiltInHostProtocol::Ssh, false),
            "sftp" => (BuiltInHostProtocol::Ssh, true),
            "telnet" => (BuiltInHostProtocol::Telnet, false),
            "mosh" => (BuiltInHostProtocol::Mosh, false),
            "et" => (BuiltInHostProtocol::Et, false),
            "rdp" => (BuiltInHostProtocol::Rdp, false),
            "vnc" => (BuiltInHostProtocol::Vnc, false),
            other => {
                return Err(DomainError::Validation(format!(
                    "unsupported quick-connect scheme: {other}"
                )));
            }
        };

        let parsed = Url::parse(trimmed)
            .map_err(|e| DomainError::Validation(format!("invalid URI '{trimmed}': {e}")))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| DomainError::Validation("missing hostname in URI".into()))?
            .trim_matches(|c| c == '[' || c == ']')
            .to_string();
        let port = parsed.port().unwrap_or_else(|| protocol.default_port());
        let username = if parsed.username().is_empty() {
            None
        } else {
            Some(parsed.username().to_string())
        };
        let password = parsed.password().map(ToString::to_string);

        return Ok(QuickConnectTarget {
            protocol,
            hostname: host,
            port,
            username,
            password,
            auto_open_sftp,
            raw_uri: Some(trimmed.to_string()),
        });
    }

    // Handle `ssh user@host -p 2222` style shorthand
    let cleaned = trimmed.strip_prefix("ssh ").map(str::trim).unwrap_or(trimmed);
    let mut tokens = cleaned.split_whitespace().peekable();
    let mut explicit_port: Option<u16> = None;
    let mut target_part: Option<String> = None;

    while let Some(tok) = tokens.next() {
        if tok == "-p" {
            let p_str = tokens
                .next()
                .ok_or_else(|| DomainError::Validation("expected port after -p".into()))?;
            let p = p_str
                .parse::<u16>()
                .map_err(|_| DomainError::Validation(format!("invalid port '{p_str}'")))?;
            explicit_port = Some(p);
        } else if !tok.starts_with('-') && target_part.is_none() {
            target_part = Some(tok.to_string());
        }
    }

    let target = target_part
        .ok_or_else(|| DomainError::Validation("missing target host".into()))?;
    let (username, hostport) = match target.rsplit_once('@') {
        Some((u, hp)) if !u.is_empty() => (Some(u.to_string()), hp),
        Some((_, hp)) => (None, hp),
        None => (None, target.as_str()),
    };

    let (hostname, inline_port) = split_host_and_port(hostport)?;
    let port = explicit_port.or(inline_port).unwrap_or(22);

    Ok(QuickConnectTarget {
        protocol: BuiltInHostProtocol::Ssh,
        hostname,
        port,
        username,
        password: None,
        auto_open_sftp: false,
        raw_uri: None,
    })
}

fn split_host_and_port(input: &str) -> Result<(String, Option<u16>), DomainError> {
    if let Some(rest) = input.strip_prefix('[') {
        let (addr, after) = rest
            .split_once(']')
            .ok_or_else(|| DomainError::Validation("unclosed IPv6 bracket".into()))?;
        if addr.is_empty() {
            return Err(DomainError::Validation("empty IPv6 address".into()));
        }
        if after.is_empty() {
            return Ok((addr.to_string(), None));
        }
        let port_str = after
            .strip_prefix(':')
            .ok_or_else(|| DomainError::Validation("expected ':port' after ']'".into()))?;
        let port = port_str
            .parse::<u16>()
            .map_err(|_| DomainError::Validation(format!("invalid port '{port_str}'")))?;
        return Ok((addr.to_string(), Some(port)));
    }

    // Bare IPv6 with multiple colons and no brackets: treat whole string as host.
    if input.matches(':').count() > 1 {
        return Ok((input.to_string(), None));
    }

    if let Some((host, port_str)) = input.rsplit_once(':') {
        if host.is_empty() {
            return Err(DomainError::Validation("missing hostname".into()));
        }
        let port = port_str
            .parse::<u16>()
            .map_err(|_| DomainError::Validation(format!("invalid port '{port_str}'")))?;
        return Ok((host.to_string(), Some(port)));
    }

    if input.is_empty() {
        return Err(DomainError::Validation("missing hostname".into()));
    }
    Ok((input.to_string(), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_destination_preserves_explicit_protocols_and_matches_exact_localhost() {
        let mut host = Host { hostname: "localhost".into(), port: Some(5222), ..Host::default() };
        assert_eq!(resolve_terminal_protocol(&host).as_str(), "local");

        host.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh));
        assert_eq!(resolve_terminal_protocol(&host).as_str(), "local");
        assert_eq!(preferred_transport(&host).as_str(), "ssh");
        assert!(supports_sftp(&host));

        for address in ["LOCALHOST", "localhost.", "127.0.0.1", "::1"] {
            host.hostname = address.into();
            assert_eq!(resolve_terminal_protocol(&host).as_str(), "ssh", "{address}");
        }
        host.hostname = "localhost".into();
        host.et_enabled = Some(true);
        assert_eq!(resolve_terminal_protocol(&host).as_str(), "et");
        host.mosh_enabled = Some(true);
        assert_eq!(resolve_terminal_protocol(&host).as_str(), "mosh");

        use BuiltInHostProtocol::{Et, Local, Mosh, Rdp, Serial, Telnet, Vnc};
        for protocol in [Et, Local, Mosh, Rdp, Serial, Telnet, Vnc] {
            host.protocol = Some(HostProtocol::BuiltIn(protocol));
            assert_eq!(resolve_terminal_protocol(&host), host.protocol.clone().unwrap());
        }
        host.protocol = Some(HostProtocol::Plugin("plugin:lab".into()));
        assert_eq!(resolve_terminal_protocol(&host), host.protocol.unwrap());
    }

    #[test]
    fn roaming_flags_clear_only_the_session_device_override() {
        use BuiltInHostProtocol::{Et, Mosh, Ssh};

        let saved = Host {
            hostname: "localhost".into(),
            device_type: Some("network".into()),
            distro: Some("ubuntu".into()),
            manual_distro: Some("cisco".into()),
            distro_mode: Some("manual".into()),
            ..Host::default()
        };
        for protocol in [Ssh, Mosh, Et] {
            let host = Host { protocol: Some(HostProtocol::BuiltIn(protocol)), ..saved.clone() };
            assert!(is_terminal_network_device(&suppress_device_type_for_shell_transport(host)));
        }
        for (mosh, et) in [(true, false), (false, true)] {
            let host = Host { mosh_enabled: Some(mosh), et_enabled: Some(et), ..saved.clone() };
            let effective = suppress_device_type_for_shell_transport(host.clone());
            assert_eq!(host.device_type.as_deref(), Some("network"));
            assert_eq!(effective.device_type, None);
            assert!(!is_terminal_network_device(&effective));
            let detected = Host { distro: Some("cisco".into()), ..effective };
            assert!(is_terminal_network_device(&detected));
        }
    }

    #[test]
    fn terminal_drop_routing_uses_the_host_declaration_and_roaming_flags() {
        use TerminalDropMode::{LocalPaths, RemoteFiles, Zmodem};

        assert_eq!(terminal_drop_policy(Some("local"), true, false).mode, LocalPaths);
        let ssh = terminal_drop_policy(Some("ssh"), false, false);
        assert_eq!((ssh.mode, ssh.zmodem_sftp_fallback, ssh.uses_source_ssh), (Zmodem, true, true));
        let implicit = terminal_drop_policy(None, false, false);
        assert_eq!((implicit.mode, implicit.uses_source_ssh), (RemoteFiles, true));
        for protocol in ["mosh", "et"] {
            let explicit = terminal_drop_policy(Some(protocol), false, false);
            assert_eq!((explicit.mode, explicit.zmodem_sftp_fallback), (RemoteFiles, false));
            let flagged = terminal_drop_policy(Some(protocol), true, false);
            assert_eq!((flagged.mode, flagged.zmodem_sftp_fallback, flagged.uses_source_ssh), (Zmodem, true, false));
            assert_eq!(terminal_drop_policy(Some(protocol), true, true).mode, RemoteFiles);
        }
        for protocol in ["serial", "telnet"] {
            let raw = terminal_drop_policy(Some(protocol), false, false);
            assert_eq!((raw.mode, raw.zmodem_sftp_fallback, raw.uses_source_ssh), (Zmodem, false, false));
        }
    }
}
