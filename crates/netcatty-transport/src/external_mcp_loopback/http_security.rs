//! Security guards for External MCP Streamable HTTP loopback server
//! (1:1 port of `electron/bridges/externalMcp/httpSecurity.cjs`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;

use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const DEFAULT_EXTERNAL_MCP_HTTP_HOST: &str = "127.0.0.1";
pub const DEFAULT_EXTERNAL_MCP_HTTP_PORT: u16 = 47391;
pub const EXTERNAL_MCP_HTTP_PATH: &str = "/mcp";
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const EXTERNAL_MCP_CHAT_SESSION_ID: &str = "__external_mcp__";

/// Generate a 256-bit OS CSPRNG Bearer token (64 lowercase hex chars).
pub fn generate_bearer_token() -> String {
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let mut out = String::with_capacity(64);
    for byte in a.as_bytes().iter().chain(b.as_bytes().iter()) {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Extract Bearer token from an `Authorization` header (case-insensitive `Bearer ` prefix).
pub fn read_bearer_token(auth_header: Option<&str>) -> Option<&str> {
    let raw = auth_header?.trim();
    let (scheme, rest) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    (!token.is_empty()).then_some(token)
}

/// Constant-time token comparison via SHA-256 + 32-byte XOR fold.
/// Returns `false` if `expected` or `presented` is empty.
pub fn tokens_equal(presented: &str, expected: &str) -> bool {
    if presented.is_empty() || expected.is_empty() {
        return false;
    }
    let a = Sha256::digest(presented.as_bytes());
    let b = Sha256::digest(expected.as_bytes());
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Resolve the effective bind IP address.
/// When `allow_custom_bind == false`, ALWAYS forces `127.0.0.1`.
/// When `allow_custom_bind == true`, parses `listen_address` as an IP literal (defaulting to `127.0.0.1` if empty).
pub fn resolve_effective_listen_address(
    allow_custom_bind: bool,
    listen_address: &str,
) -> Result<IpAddr, String> {
    if !allow_custom_bind {
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    let trimmed = listen_address.trim();
    if trimmed.is_empty() {
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    IpAddr::from_str(trimmed).map_err(|_| {
        format!(
            "invalid_address: External MCP listen address must be a valid IP literal: '{trimmed}'"
        )
    })
}

fn is_loopback_hostname(host: &str) -> bool {
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    lower == "localhost" || lower == "127.0.0.1" || lower == "::1"
}

fn is_allowed_hostname(host: &str, listener: SocketAddr) -> bool {
    let bare = host.trim_matches(['[', ']']);
    if is_loopback_hostname(bare) {
        return true;
    }
    let Some(value) = netcatty_domain::external_mcp_http::literal(bare) else {
        return false;
    };
    if listener.ip().is_unspecified() {
        return true;
    }
    if value.ip != listener.ip() {
        return false;
    }
    match (value.zone, listener) {
        (Some(zone), SocketAddr::V6(v6)) => {
            v6.scope_id() != 0 && super::public_http::scope_index(zone) == Some(v6.scope_id())
        }
        (Some(_), _) => false,
        (None, _) => true,
    }
}

fn split_host_port(host_header: &str) -> Option<(&str, u16)> {
    let trimmed = host_header.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (ip, after) = rest.split_once(']')?;
        let port_str = after.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok()?;
        Some((ip, port))
    } else {
        let (host, port_str) = trimmed.rsplit_once(':')?;
        let port = port_str.parse::<u16>().ok()?;
        Some((host, port))
    }
}

/// Validate HTTP `Host` header against listening IP and port.
/// Returns `Err("Invalid Host header")` on mismatch (caller responds with HTTP 421).
pub fn validate_host_header(
    host_header: Option<&str>,
    listen_addr: IpAddr,
    listen_port: u16,
) -> Result<(), &'static str> {
    validate_listener_host(host_header, SocketAddr::new(listen_addr, listen_port))
}

pub(super) fn validate_listener_host(
    host_header: Option<&str>,
    listener: SocketAddr,
) -> Result<(), &'static str> {
    let Some(raw) = host_header.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("Invalid Host header");
    };
    let Some((host, port)) = split_host_port(raw) else {
        return Err("Invalid Host header");
    };
    if port != listener.port() || !is_allowed_hostname(host, listener) {
        return Err("Invalid Host header");
    }
    Ok(())
}

/// Validate optional HTTP `Origin` header (prevents cross-origin DNS rebinding / CSRF).
/// Returns `Err("Invalid Origin header")` on mismatch (caller responds with HTTP 403).
pub fn validate_origin_header(
    origin_header: Option<&str>,
    listen_addr: IpAddr,
) -> Result<(), &'static str> {
    validate_listener_origin(origin_header, SocketAddr::new(listen_addr, 0))
}

pub(super) fn validate_listener_origin(
    origin_header: Option<&str>,
    listener: SocketAddr,
) -> Result<(), &'static str> {
    let Some(raw) = origin_header.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let rest = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("https://"))
        .ok_or("Invalid Origin header")?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("Invalid Origin header");
    }
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() || !is_allowed_hostname(host, listener) {
        return Err("Invalid Origin header");
    }
    Ok(())
}
