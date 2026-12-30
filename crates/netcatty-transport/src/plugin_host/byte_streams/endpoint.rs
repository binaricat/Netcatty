//! Strict endpoint canonicalization and SSRF/control-port guards for plugin byte streams.
//! Mirrors Electron `electron/plugins/byteStreamEndpoint.cjs`.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamTransport {
    Tcp,
    Tls,
}

impl StreamTransport {
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Tls => "tls",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamEndpoint {
    pub endpoint: String,
    pub transport: StreamTransport,
    pub host: String,
    pub port: u16,
}

/// Strictly parse and canonicalize `tcp://host:port` or `tls://host:port`.
/// Rejects userinfo, paths, queries, leading-zero ports/IPv4 octets, and invalid hostnames.
pub fn canonicalize_stream_endpoint(value: &str) -> Result<StreamEndpoint, &'static str> {
    if value.len() < 9 || value.len() > 512 {
        return Err("Byte stream endpoint is invalid");
    }
    let (transport, rest) = if let Some(rest) = value.strip_prefix("tcp://") {
        (StreamTransport::Tcp, rest)
    } else if let Some(rest) = value.strip_prefix("tls://") {
        (StreamTransport::Tls, rest)
    } else {
        return Err("Byte streams require an exact TCP or TLS host and port");
    };

    let (raw_host, raw_port) = if let Some(bracket_rest) = rest.strip_prefix('[') {
        let Some((ipv6, after)) = bracket_rest.split_once("]:") else {
            return Err("Byte stream IPv6 address is invalid");
        };
        (format!("[{ipv6}]"), after)
    } else {
        let Some((host, port)) = rest.rsplit_once(':') else {
            return Err("Byte streams require an exact TCP or TLS host and port");
        };
        (host.to_string(), port)
    };

    if raw_port.is_empty()
        || raw_port.len() > 5
        || !raw_port.bytes().all(|b| b.is_ascii_digit())
        || raw_port.starts_with('0')
    {
        return Err("Byte stream port is invalid");
    }
    let port: u16 = raw_port.parse().map_err(|_| "Byte stream port is invalid")?;
    if port == 0 {
        return Err("Byte stream port is invalid");
    }

    let lowered = raw_host.to_ascii_lowercase();
    let (host, display_host) = if let Some(inner) = lowered
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
    {
        let ip = Ipv6Addr::from_str(inner).map_err(|_| "Byte stream IPv6 address is invalid")?;
        let canonical = ip.to_string();
        (canonical.clone(), format!("[{canonical}]"))
    } else if is_strict_ipv4(&lowered) {
        let ip = Ipv4Addr::from_str(&lowered).map_err(|_| "Byte stream hostname is invalid")?;
        let canonical = ip.to_string();
        (canonical.clone(), canonical)
    } else {
        if lowered.is_empty()
            || lowered.len() > 253
            || lowered.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            || !lowered.split('.').all(is_valid_dns_label)
        {
            return Err("Byte stream hostname is invalid");
        }
        (lowered.clone(), lowered)
    };

    Ok(StreamEndpoint {
        endpoint: format!("{}://{display_host}:{port}", transport.scheme()),
        transport,
        host,
        port,
    })
}

fn is_strict_ipv4(host: &str) -> bool {
    let mut parts = host.split('.');
    let mut count = 0usize;
    for part in &mut parts {
        count += 1;
        if count > 4
            || part.is_empty()
            || part.len() > 3
            || !part.bytes().all(|b| b.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return false;
        }
        if part.parse::<u8>().is_err() {
            return false;
        }
    }
    count == 4
}

fn is_valid_dns_label(label: &str) -> bool {
    if label.is_empty() || label.len() > 63 {
        return false;
    }
    let bytes = label.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// Normalize IPv4-mapped IPv6 (`::ffff:a.b.c.d`) to `IpAddr::V4`.
pub fn normalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                IpAddr::V6(v6)
            }
        }
    }
}

pub fn is_loopback_ip(ip: IpAddr) -> bool {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// Addresses that plugins may NEVER connect to directly (unspecified, multicast,
/// link-local/cloud metadata 169.254.0.0/16, fe80::/10, 6to4, Teredo).
pub fn is_unconditionally_blocked_ip(ip: IpAddr) -> bool {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            a == 0 || a >= 224 || (a == 169 && b == 254)
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return false;
            }
            let segs = v6.segments();
            v6.is_unspecified()
                || (segs[0] & 0xff00) == 0xff00 // multicast ff00::/8
                || (segs[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
                || segs[0] == 0x2002 // 6to4
                || (segs[0] == 0x2001 && segs[1] == 0x0000) // Teredo
        }
    }
}

pub fn is_local_control_ip(ip: IpAddr) -> bool {
    is_loopback_ip(ip) || is_unconditionally_blocked_ip(ip)
}

pub fn is_local_host_literal(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return true;
    }
    IpAddr::from_str(&lower).is_ok_and(is_local_control_ip)
}

/// Ports belonging to Netcatty's own local control bridges (CLI/MCP/dev server).
pub fn internal_control_ports() -> HashSet<u16> {
    let mut ports = HashSet::new();
    if let Ok(path) = std::env::var("NETCATTY_TOOL_CLI_DISCOVERY_FILE") {
        if !path.is_empty() {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(p) = json["port"].as_u64().and_then(|v| u16::try_from(v).ok()) {
                        if p > 0 {
                            ports.insert(p);
                        }
                    }
                }
            }
        }
    }
    if let Ok(url_str) = std::env::var("VITE_DEV_SERVER_URL") {
        if let Ok(parsed) = url::Url::parse(&url_str) {
            if let Some(p) = parsed.port_or_known_default() {
                ports.insert(p);
            }
        }
    }
    ports
}

/// Resolve DNS (or parse literal IP), validate EVERY returned address against SSRF
/// & control-port guards, and return one pinned `SocketAddr`.
pub async fn resolve_and_validate_dns(
    target: &StreamEndpoint,
    allow_local: bool,
    cancel: &CancellationToken,
) -> Result<SocketAddr, &'static str> {
    let addresses: Vec<SocketAddr> = if let Ok(ip) = IpAddr::from_str(&target.host) {
        vec![SocketAddr::new(ip, target.port)]
    } else {
        let host = target.host.clone();
        let port = target.port;
        let resolved = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err("Byte stream connection cancelled"),
            res = tokio::net::lookup_host((host.as_str(), port)) => res,
        }
        .map_err(|_| "Byte stream hostname could not be resolved")?;
        resolved.collect()
    };

    if addresses.is_empty() || addresses.len() > 64 {
        return Err("Byte stream hostname could not be resolved");
    }

    let blocked_ports = internal_control_ports();
    for addr in &addresses {
        let ip = normalize_ip(addr.ip());
        if is_unconditionally_blocked_ip(ip) {
            return Err("Byte streams cannot reach local or application control endpoints");
        }
        if is_loopback_ip(ip) && blocked_ports.contains(&target.port) {
            return Err("Byte streams cannot reach local or application control endpoints");
        }
        if !allow_local && is_local_control_ip(ip) {
            return Err("Byte streams cannot reach local or application control endpoints");
        }
    }

    Ok(addresses[0])
}
