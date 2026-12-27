//! Pure Quick Port Forwarding helpers for System Manager Ports tab.
//!
//! 1:1 Rust port of official `domain/systemManager/portForwardQuick.ts`.

use netcatty_domain::models::{PortForwardRule, PortForwardType};
use netcatty_transport::types::{PortForwardRuntimeState, PortForwardStatus};

use super::super::state::PortEndpoint;

pub const DEFAULT_QUICK_FORWARD_BIND_ADDRESS: &str = "127.0.0.1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickForwardPortTarget {
    pub protocol: String,
    pub address: String,
    pub port: u16,
    pub process_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickForwardRuleStatus {
    Active,
    Connecting,
    Inactive,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickForwardRuleSnapshot {
    pub id: String,
    pub label: String,
    pub host_id: Option<String>,
    pub kind: PortForwardType,
    pub bind_address: String,
    pub local_port: u16,
    pub remote_host: Option<String>,
    pub remote_port: Option<u16>,
    pub status: QuickForwardRuleStatus,
}

impl QuickForwardRuleSnapshot {
    pub fn from_domain_rule(rule: &PortForwardRule, status: QuickForwardRuleStatus) -> Self {
        Self {
            id: rule.id.clone(),
            label: rule.label.clone(),
            host_id: rule.host_id.clone(),
            kind: rule.kind,
            bind_address: rule.bind_address.clone(),
            local_port: rule.local_port,
            remote_host: rule.remote_host.clone(),
            remote_port: rule.remote_port,
            status,
        }
    }

    pub fn is_active_or_connecting(&self) -> bool {
        matches!(
            self.status,
            QuickForwardRuleStatus::Active | QuickForwardRuleStatus::Connecting
        )
    }
}

fn strip_address_decoration(address: &str) -> String {
    let mut normalized = address.trim();
    if normalized.starts_with('[') && normalized.ends_with(']') && normalized.len() >= 2 {
        normalized = &normalized[1..normalized.len() - 1];
    }
    if let Some(zone_idx) = normalized.find('%') {
        normalized = &normalized[..zone_idx];
    }
    normalized.trim().to_string()
}

pub fn normalize_endpoint_host(address: Option<&str>) -> String {
    strip_address_decoration(address.unwrap_or("")).to_ascii_lowercase()
}

pub fn is_wildcard_address(address: Option<&str>) -> bool {
    matches!(
        normalize_endpoint_host(address).as_str(),
        "" | "*" | "0.0.0.0" | "::"
    )
}

pub fn format_host_port(host: &str, port: u16) -> String {
    let cleaned = strip_address_decoration(host);
    let display = if cleaned.is_empty() { "*" } else { cleaned.as_str() };
    if display.contains(':') {
        format!("[{display}]:{port}")
    } else {
        format!("{display}:{port}")
    }
}

pub fn format_copyable_local_endpoint(bind_address: &str, local_port: u16) -> String {
    let normalized = normalize_endpoint_host(Some(bind_address));
    if normalized == "::" {
        return format!("[::1]:{local_port}");
    }
    if is_wildcard_address(Some(&normalized)) {
        return format!("127.0.0.1:{local_port}");
    }
    format_host_port(bind_address, local_port)
}

/// Only connected remote SSH/Mosh sessions with a non-empty hostname support
/// quick SSH `-L` port forwarding (`canQuickForwardSession`).
pub fn can_quick_forward_session(
    host_protocol: Option<&str>,
    session_protocol: Option<&str>,
    hostname: Option<&str>,
    connected: bool,
) -> bool {
    if !connected {
        return false;
    }
    let proto = host_protocol
        .filter(|s| !s.trim().is_empty())
        .or(session_protocol)
        .unwrap_or("ssh")
        .to_ascii_lowercase();
    if proto != "ssh" && proto != "mosh" {
        return false;
    }
    hostname.is_some_and(|h| !h.trim().is_empty())
}

/// SSH direct-tcpip forwarding supports TCP listening sockets with port `1..=65535`.
pub fn is_forwardable_listening_port(protocol: &str, port: u16) -> bool {
    let proto = protocol.trim().to_ascii_lowercase();
    (proto == "tcp" || proto == "tcp6") && port >= 1
}

/// Resolve the remote target host passed to SSH `forwardOut` for a listening port.
/// Preserves address family for wildcard listeners (`tcp6` / `::` -> `::1`,
/// IPv4 wildcard `0.0.0.0` / `*` -> `127.0.0.1`).
pub fn resolve_forward_remote_host(protocol: &str, address: &str) -> String {
    let cleaned = strip_address_decoration(address);
    if is_wildcard_address(Some(&cleaned)) {
        let is_ipv6 = protocol.eq_ignore_ascii_case("tcp6")
            || normalize_endpoint_host(Some(&cleaned)) == "::";
        if is_ipv6 {
            "::1".to_string()
        } else {
            DEFAULT_QUICK_FORWARD_BIND_ADDRESS.to_string()
        }
    } else {
        cleaned
    }
}

pub fn normalize_quick_forward_bind_address(value: &str) -> String {
    let trimmed = strip_address_decoration(value);
    if trimmed.is_empty() {
        DEFAULT_QUICK_FORWARD_BIND_ADDRESS.to_string()
    } else {
        trimmed
    }
}

pub fn is_valid_quick_forward_bind_address(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    if trimmed
        .chars()
        .any(|c| matches!(c, '/' | '?' | '#' | '@' | '\\'))
    {
        return false;
    }
    true
}

fn bind_addresses_overlap(a: &str, b: &str) -> bool {
    let norm_a = normalize_endpoint_host(Some(if a.trim().is_empty() {
        DEFAULT_QUICK_FORWARD_BIND_ADDRESS
    } else {
        a
    }));
    let norm_b = normalize_endpoint_host(Some(if b.trim().is_empty() {
        DEFAULT_QUICK_FORWARD_BIND_ADDRESS
    } else {
        b
    }));
    if is_wildcard_address(Some(&norm_a)) || is_wildcard_address(Some(&norm_b)) {
        return true;
    }
    if norm_a == norm_b {
        return true;
    }
    (norm_a == "localhost" && norm_b == "127.0.0.1")
        || (norm_a == "127.0.0.1" && norm_b == "localhost")
}

pub fn find_local_port_conflict<'a>(
    rules: &'a [QuickForwardRuleSnapshot],
    bind_address: &str,
    local_port: u16,
    exclude_rule_id: Option<&str>,
) -> Option<&'a QuickForwardRuleSnapshot> {
    rules.iter().find(|rule| {
        if exclude_rule_id.is_some_and(|ex| rule.id == ex) {
            return false;
        }
        if !rule.is_active_or_connecting() {
            return false;
        }
        if !matches!(
            rule.kind,
            PortForwardType::Local | PortForwardType::Dynamic
        ) {
            return false;
        }
        if rule.local_port != local_port {
            return false;
        }
        bind_addresses_overlap(&rule.bind_address, bind_address)
    })
}

fn remote_host_matches_port(rule_remote_host: Option<&str>, protocol: &str, address: &str) -> bool {
    let norm_rule_host = normalize_endpoint_host(rule_remote_host);
    if norm_rule_host.is_empty() {
        return false;
    }
    let target_host = normalize_endpoint_host(Some(&resolve_forward_remote_host(protocol, address)));
    if norm_rule_host == target_host {
        return true;
    }
    (target_host == "127.0.0.1" && norm_rule_host == "localhost")
        || (target_host == "localhost" && norm_rule_host == "127.0.0.1")
}

#[derive(Debug, Clone, Default)]
pub struct ListeningPortForwardMatches {
    pub active_rules: Vec<QuickForwardRuleSnapshot>,
    pub primary_active_rule: Option<QuickForwardRuleSnapshot>,
    pub reusable_inactive_rule: Option<QuickForwardRuleSnapshot>,
}

pub fn match_listening_port_forward_rules(
    port: &QuickForwardPortTarget,
    host_id: Option<&str>,
    rules: &[QuickForwardRuleSnapshot],
) -> ListeningPortForwardMatches {
    let Some(host_id) = host_id.filter(|id| !id.is_empty()) else {
        return ListeningPortForwardMatches::default();
    };
    if !is_forwardable_listening_port(&port.protocol, port.port) {
        return ListeningPortForwardMatches::default();
    }

    let matching: Vec<&QuickForwardRuleSnapshot> = rules
        .iter()
        .filter(|rule| {
            rule.kind == PortForwardType::Local
                && rule.host_id.as_deref() == Some(host_id)
                && rule.remote_port == Some(port.port)
                && remote_host_matches_port(
                    rule.remote_host.as_deref(),
                    &port.protocol,
                    &port.address,
                )
        })
        .collect();

    let mut active_rules: Vec<QuickForwardRuleSnapshot> = matching
        .iter()
        .filter(|rule| rule.is_active_or_connecting())
        .map(|rule| (*rule).clone())
        .collect();
    active_rules.sort_by(|a, b| {
        let rank = |s: QuickForwardRuleStatus| match s {
            QuickForwardRuleStatus::Active => 0u8,
            QuickForwardRuleStatus::Connecting => 1u8,
            _ => 2u8,
        };
        rank(a.status)
            .cmp(&rank(b.status))
            .then_with(|| a.local_port.cmp(&b.local_port))
    });

    let primary_active_rule = active_rules.first().cloned();
    let reusable_inactive_rule = matching
        .into_iter()
        .find(|rule| !rule.is_active_or_connecting())
        .cloned();

    ListeningPortForwardMatches {
        active_rules,
        primary_active_rule,
        reusable_inactive_rule,
    }
}

pub fn quick_listener_id(host_id: &str, port: &QuickForwardPortTarget) -> String {
    format!("quick-pf-{}:{host_id}:{}:{}:{}", host_id.len(), port.protocol, port.address, port.port)
}

pub fn listening_port_endpoint(
    port: &QuickForwardPortTarget,
    host_id: Option<&str>,
    rules: &[QuickForwardRuleSnapshot],
    quick_forwards: &[PortForwardRuntimeState],
) -> Option<PortEndpoint> {
    if !is_forwardable_listening_port(&port.protocol, port.port) {
        return None;
    }
    let matches = match_listening_port_forward_rules(port, host_id, rules);
    if let Some(rule) = matches.primary_active_rule {
        return Some(PortEndpoint {
            saved_rule: Some(rule.id),
            local: rule.local_port,
            address: format_copyable_local_endpoint(&rule.bind_address, rule.local_port),
            connecting: rule.status == QuickForwardRuleStatus::Connecting,
            rule_ids: matches.active_rules.into_iter().map(|r| r.id).collect(),
        });
    }
    let id = quick_listener_id(host_id?, port);
    let runtime = quick_forwards.iter().find(|r| {
        r.rule_id == id
            && matches!(r.status, PortForwardStatus::Active | PortForwardStatus::Connecting)
    })?;
    let local = runtime.bound_port.unwrap_or(port.port);
    Some(PortEndpoint {
        saved_rule: None,
        local,
        address: format_copyable_local_endpoint(DEFAULT_QUICK_FORWARD_BIND_ADDRESS, local),
        connecting: runtime.status == PortForwardStatus::Connecting,
        rule_ids: vec![id],
    })
}

pub fn find_exact_reusable_forward_rule<'a>(
    rules: &'a [QuickForwardRuleSnapshot],
    host_id: &str,
    remote_host: &str,
    remote_port: u16,
    local_port: u16,
    bind_address: &str,
) -> Option<&'a QuickForwardRuleSnapshot> {
    let norm_remote = normalize_endpoint_host(Some(remote_host));
    let norm_bind = normalize_endpoint_host(Some(bind_address));
    rules.iter().find(|rule| {
        rule.kind == PortForwardType::Local
            && !rule.is_active_or_connecting()
            && rule.host_id.as_deref() == Some(host_id)
            && rule.remote_port == Some(remote_port)
            && rule.local_port == local_port
            && normalize_endpoint_host(rule.remote_host.as_deref()) == norm_remote
            && normalize_endpoint_host(Some(&rule.bind_address)) == norm_bind
    })
}

pub fn suggest_quick_forward_local_port(
    remote_port: u16,
    existing_rules: &[QuickForwardRuleSnapshot],
) -> u16 {
    let mut used = std::collections::HashSet::new();
    for rule in existing_rules {
        if matches!(
            rule.kind,
            PortForwardType::Local | PortForwardType::Dynamic
        ) {
            used.insert(rule.local_port);
        }
    }

    let mut candidate: u16 = match remote_port {
        80 => {
            if used.contains(&8080) {
                10080
            } else {
                8080
            }
        }
        443 => {
            if used.contains(&8443) {
                10443
            } else {
                8443
            }
        }
        1..=1023 => remote_port + 10000,
        _ => remote_port,
    };

    let start = candidate;
    while used.contains(&candidate) {
        candidate = if candidate >= 65535 { 1024 } else { candidate + 1 };
        if candidate == start {
            break;
        }
    }
    candidate
}

pub fn build_quick_forward_rule_label(
    host_label: Option<&str>,
    port: &QuickForwardPortTarget,
    local_port: u16,
    remote_host: &str,
) -> String {
    let host_prefix = host_label.map(str::trim).filter(|s| !s.is_empty());
    let process_name = port
        .process_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (host_prefix, process_name) {
        (Some(host), Some(proc_name)) => format!("{host} \u{00b7} {proc_name} (:{})", port.port),
        (Some(host), None) => format!("{host} :{}", port.port),
        (None, Some(proc_name)) => format!("{proc_name} (:{})", port.port),
        (None, None) => format!(
            "Local:{local_port} -> {}",
            format_host_port(remote_host, port.port)
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickForwardValidationError {
    InvalidPort,
    InvalidBindAddress,
    LocalPortInUse { conflict_label: String },
}

pub fn validate_quick_forward_input(
    local_port_text: &str,
    bind_address_text: &str,
    rules: &[QuickForwardRuleSnapshot],
    exclude_rule_id: Option<&str>,
) -> Result<(u16, String), QuickForwardValidationError> {
    let trimmed_port = local_port_text.trim();
    if trimmed_port.is_empty() || !trimmed_port.chars().all(|c| c.is_ascii_digit()) {
        return Err(QuickForwardValidationError::InvalidPort);
    }
    let local_port: u16 = trimmed_port
        .parse()
        .ok()
        .filter(|&p| p >= 1)
        .ok_or(QuickForwardValidationError::InvalidPort)?;
    if !is_valid_quick_forward_bind_address(bind_address_text) {
        return Err(QuickForwardValidationError::InvalidBindAddress);
    }
    let bind_address = normalize_quick_forward_bind_address(bind_address_text);
    if let Some(conflict) = find_local_port_conflict(rules, &bind_address, local_port, exclude_rule_id) {
        return Err(QuickForwardValidationError::LocalPortInUse {
            conflict_label: conflict.label.clone(),
        });
    }
    Ok((local_port, bind_address))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(
        id: &str,
        kind: PortForwardType,
        bind: &str,
        local_port: u16,
        remote_host: Option<&str>,
        remote_port: Option<u16>,
        status: QuickForwardRuleStatus,
    ) -> QuickForwardRuleSnapshot {
        QuickForwardRuleSnapshot {
            id: id.to_string(),
            label: format!("Rule {id}"),
            host_id: Some("h1".to_string()),
            kind,
            bind_address: bind.to_string(),
            local_port,
            remote_host: remote_host.map(ToString::to_string),
            remote_port,
            status,
        }
    }

    #[test]
    fn listener_badge_uses_only_matching_saved_rules_and_prefers_active_to_connecting() {
        let port = QuickForwardPortTarget {
            protocol: "tcp".into(),
            address: "0.0.0.0".into(),
            port: 80,
            process_name: None,
        };
        let rules = [
            rule("starting", PortForwardType::Local, "127.0.0.1", 8000, Some("localhost"),
                Some(80), QuickForwardRuleStatus::Connecting),
            rule("active", PortForwardType::Local, "0.0.0.0", 8888, Some("127.0.0.1"),
                Some(80), QuickForwardRuleStatus::Active),
            rule("different", PortForwardType::Local, "127.0.0.1", 7000, Some("::1"),
                Some(80), QuickForwardRuleStatus::Active),
        ];
        let endpoint = listening_port_endpoint(&port, Some("h1"), &rules, &[]).unwrap();
        assert_eq!(endpoint.address, "127.0.0.1:8888");
        assert_eq!(endpoint.saved_rule.as_deref(), Some("active"));
        assert_eq!(endpoint.rule_ids, ["active", "starting"]);
        assert_ne!(quick_listener_id("h1", &port), quick_listener_id("h2", &port));
        assert!(!endpoint.connecting);
        assert!(listening_port_endpoint(&port, Some("h2"), &rules, &[]).is_none());
        let udp = QuickForwardPortTarget { protocol: "udp".into(), ..port };
        assert!(listening_port_endpoint(&udp, Some("h1"), &rules, &[]).is_none());
    }

    #[test]
    fn quick_forward_resolves_ipv6_and_zone_ids_and_formats_endpoints() {
        assert_eq!(resolve_forward_remote_host("tcp", "*"), "127.0.0.1");
        assert_eq!(resolve_forward_remote_host("tcp", "0.0.0.0"), "127.0.0.1");
        assert_eq!(resolve_forward_remote_host("tcp6", "*"), "::1");
        assert_eq!(resolve_forward_remote_host("tcp6", "::"), "::1");
        assert_eq!(resolve_forward_remote_host("tcp", "::"), "::1");
        assert_eq!(resolve_forward_remote_host("tcp6", "[::1]"), "::1");
        assert_eq!(resolve_forward_remote_host("tcp6", "fe80::1%eth0"), "fe80::1");

        assert_eq!(format_host_port("::1", 5432), "[::1]:5432");
        assert_eq!(format_host_port("127.0.0.1", 8080), "127.0.0.1:8080");
        assert_eq!(format_copyable_local_endpoint("::", 8080), "[::1]:8080");
        assert_eq!(format_copyable_local_endpoint("0.0.0.0", 8080), "127.0.0.1:8080");
    }

    #[test]
    fn quick_forward_gates_session_protocol_and_tcp_only_ports() {
        assert!(can_quick_forward_session(Some("ssh"), None, Some("10.0.0.1"), true));
        assert!(can_quick_forward_session(Some("mosh"), None, Some("10.0.0.1"), true));
        assert!(!can_quick_forward_session(Some("local"), None, Some("localhost"), true));
        assert!(!can_quick_forward_session(Some("telnet"), None, Some("10.0.0.1"), true));
        assert!(!can_quick_forward_session(Some("et"), None, Some("10.0.0.1"), true));
        assert!(!can_quick_forward_session(Some("ssh"), None, Some("10.0.0.1"), false));
        assert!(!can_quick_forward_session(Some("ssh"), None, Some("   "), true));

        assert!(is_forwardable_listening_port("tcp", 5432));
        assert!(is_forwardable_listening_port("tcp6", 443));
        assert!(!is_forwardable_listening_port("udp", 53));
        assert!(!is_forwardable_listening_port("udp6", 5353));
        assert!(!is_forwardable_listening_port("tcp", 0));
    }

    #[test]
    fn quick_forward_suggests_ports_detects_conflicts_and_matches_family_safely() {
        let existing = vec![
            rule(
                "r1",
                PortForwardType::Local,
                "0.0.0.0",
                8080,
                Some("127.0.0.1"),
                Some(80),
                QuickForwardRuleStatus::Active,
            ),
            rule(
                "r2",
                PortForwardType::Remote,
                "127.0.0.1",
                5432,
                Some("127.0.0.1"),
                Some(5432),
                QuickForwardRuleStatus::Active,
            ),
            rule(
                "r3",
                PortForwardType::Local,
                "127.0.0.1",
                15432,
                Some("::1"),
                Some(5432),
                QuickForwardRuleStatus::Inactive,
            ),
        ];

        assert_eq!(suggest_quick_forward_local_port(80, &existing), 10080);
        assert_eq!(suggest_quick_forward_local_port(443, &existing), 8443);
        assert_eq!(suggest_quick_forward_local_port(22, &existing), 10022);
        // Remote rule port 5432 is ignored for local suggestion
        assert_eq!(suggest_quick_forward_local_port(5432, &existing), 5432);

        // 0.0.0.0:8080 conflicts with 127.0.0.1:8080 and localhost:8080
        assert!(matches!(
            validate_quick_forward_input("8080", "127.0.0.1", &existing, None),
            Err(QuickForwardValidationError::LocalPortInUse { .. })
        ));
        assert!(matches!(
            validate_quick_forward_input("8080", "localhost", &existing, None),
            Err(QuickForwardValidationError::LocalPortInUse { .. })
        ));
        assert_eq!(
            validate_quick_forward_input("8080", "127.0.0.1", &existing, Some("r1")),
            Ok((8080, "127.0.0.1".to_string()))
        );

        // IPv4 target does not cross-match IPv6 rule r3
        let pg_v4 = QuickForwardPortTarget {
            protocol: "tcp".into(),
            address: "0.0.0.0".into(),
            port: 5432,
            process_name: Some("postgres".into()),
        };
        let v4_matches = match_listening_port_forward_rules(&pg_v4, Some("h1"), &existing);
        assert!(v4_matches.active_rules.is_empty());
        assert!(v4_matches.reusable_inactive_rule.is_none());

        let pg_v6 = QuickForwardPortTarget {
            protocol: "tcp6".into(),
            address: "::".into(),
            port: 5432,
            process_name: Some("postgres".into()),
        };
        let v6_matches = match_listening_port_forward_rules(&pg_v6, Some("h1"), &existing);
        assert_eq!(
            v6_matches.reusable_inactive_rule.as_ref().map(|r| r.id.as_str()),
            Some("r3")
        );
        assert_eq!(
            build_quick_forward_rule_label(Some("prod-db"), &pg_v6, 5432, "::1"),
            "prod-db \u{00b7} postgres (:5432)"
        );
    }
}
