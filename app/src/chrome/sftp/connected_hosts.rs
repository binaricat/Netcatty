//! 1:1 port of `domain/sftpConnectedHosts.ts` for SFTP host picker "Connected"
//! section and live terminal SSH session reuse resolution (`sftp-847..852`).

use std::collections::HashMap;

use crate::model::{HostEntry, HostProtocol};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpPickerSessionFields {
    pub id: String,
    pub host_id: String,
    pub protocol: Option<String>,
    pub connected: bool,
    pub mosh_enabled: bool,
    pub et_enabled: bool,
    pub hostname: String,
    pub username: String,
    pub port: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct SftpConnectedHostEntry {
    pub host: HostEntry,
    pub session_id: String,
}

impl PartialEq for SftpConnectedHostEntry {
    fn eq(&self, other: &Self) -> bool {
        self.session_id == other.session_id
            && self.host.id == other.host.id
            && self.host.label == other.host.label
            && self.host.hostname == other.host.hostname
            && self.host.username == other.host.username
            && self.host.port == other.host.port
            && self.host.protocol == other.host.protocol
    }
}

impl Eq for SftpConnectedHostEntry {}

fn is_plugin_protocol(protocol: &str) -> bool {
    protocol.trim().to_ascii_lowercase().starts_with("plugin:")
}

/// Sessions that can actually reuse a live terminal SSH connection for SFTP.
/// Connecting sessions and Mosh/ET transports have no reusable ssh shell conn.
pub fn is_reusable_sftp_source_session(session: &SftpPickerSessionFields) -> bool {
    if session.id.starts_with("sftp-") {
        return false;
    }
    if !session.connected {
        return false;
    }
    if session.mosh_enabled || session.et_enabled {
        return false;
    }
    if let Some(protocol) = session.protocol.as_deref() {
        let lower = protocol.trim().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "serial" | "local" | "telnet" | "vnc" | "rdp"
        ) || is_plugin_protocol(&lower)
        {
            return false;
        }
    }
    true
}

/// Overlay the live session endpoint onto the host entry so SFTP connect +
/// `source_session_id` reuse matches live socket endpoint checks (`hostForLiveSession`).
pub fn host_for_live_session(host: &HostEntry, session: &SftpPickerSessionFields) -> HostEntry {
    let mut updated = host.clone();
    updated.hostname = session.hostname.clone();
    updated.username = session.username.clone();
    updated.port = session.port.unwrap_or(22);
    updated
}

/// True when two hosts target the same SSH endpoint (`hostname`, `username`, `port`).
pub fn sftp_host_endpoints_equal(a: &HostEntry, b: &HostEntry) -> bool {
    let port_a = if a.port == 0 { 22 } else { a.port };
    let port_b = if b.port == 0 { 22 } else { b.port };
    a.hostname == b.hostname && a.username == b.username && port_a == port_b
}

/// Compare only picker-relevant session fields positionally.
pub fn sftp_picker_sessions_equal(
    prev: &[SftpPickerSessionFields],
    next: &[SftpPickerSessionFields],
) -> bool {
    if prev.len() != next.len() {
        return false;
    }
    prev.iter().zip(next.iter()).all(|(a, b)| {
        a.id == b.id
            && a.host_id == b.host_id
            && a.protocol == b.protocol
            && a.connected == b.connected
            && a.mosh_enabled == b.mosh_enabled
            && a.et_enabled == b.et_enabled
            && a.hostname == b.hostname
            && a.username == b.username
            && a.port.unwrap_or(22) == b.port.unwrap_or(22)
    })
}

/// Build the "Connected" host list for the SFTP host picker (`listSftpConnectedHosts`).
/// One entry per `host_id` - keeps the most recently listed SSH terminal session.
pub fn list_sftp_connected_hosts(
    sessions: &[SftpPickerSessionFields],
    hosts_by_id: &HashMap<String, HostEntry>,
) -> Vec<SftpConnectedHostEntry> {
    let mut best_by_host_id: HashMap<String, SftpConnectedHostEntry> = HashMap::new();

    for session in sessions {
        if !is_reusable_sftp_source_session(session) {
            continue;
        }
        let Some(host) = hosts_by_id.get(&session.host_id) else {
            continue;
        };
        if matches!(
            host.protocol,
            HostProtocol::Serial | HostProtocol::Vnc | HostProtocol::Rdp | HostProtocol::Local
        ) {
            continue;
        }
        best_by_host_id.insert(
            host.id.clone(),
            SftpConnectedHostEntry {
                host: host_for_live_session(host, session),
                session_id: session.id.clone(),
            },
        );
    }

    let mut out: Vec<SftpConnectedHostEntry> = best_by_host_id.into_values().collect();
    out.sort_by(|a, b| {
        a.host
            .label
            .to_lowercase()
            .cmp(&b.host.label.to_lowercase())
            .then_with(|| a.host.label.cmp(&b.host.label))
    });
    out
}

/// Return the live terminal session id that SFTP should try before fresh auth.
pub fn sftp_source_session_id_for_host(source_session_id: Option<&str>) -> Option<&str> {
    source_session_id.filter(|id| !id.is_empty())
}

/// Resolve a reusable live terminal session id for transfer-pool / SFTP opens.
pub fn resolve_sftp_transfer_source_session_id(
    sessions: &[SftpPickerSessionFields],
    hosts_by_id: &HashMap<String, HostEntry>,
    host_id: &str,
    target_host: Option<&HostEntry>,
) -> Option<String> {
    let mut last_match = None;
    for session in sessions {
        if session.host_id != host_id {
            continue;
        }
        if !is_reusable_sftp_source_session(session) {
            continue;
        }
        let Some(vault_host) = hosts_by_id.get(&session.host_id) else {
            continue;
        };
        if matches!(
            vault_host.protocol,
            HostProtocol::Serial | HostProtocol::Vnc | HostProtocol::Rdp | HostProtocol::Local
        ) {
            continue;
        }
        let live_host = host_for_live_session(vault_host, session);
        if let Some(target) = target_host {
            if !sftp_host_endpoints_equal(&live_host, target) {
                continue;
            }
        }
        last_match = Some(session.id.clone());
    }
    last_match
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_host(id: &str, label: &str) -> HostEntry {
        HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: 0,
            notes: None,
            avatar: None,
            id: id.into(),
            label: label.into(),
            hostname: "10.0.0.1".into(),
            username: "ops".into(),
            port: 22,
            distro: String::new(),
            protocol: HostProtocol::Ssh,
            domain: None,
            local_shell_name: None,
            tags: Vec::new(),
            created_at: 0,
        }
    }

    fn sample_session(id: &str, host_id: &str) -> SftpPickerSessionFields {
        SftpPickerSessionFields {
            id: id.into(),
            host_id: host_id.into(),
            protocol: Some("ssh".into()),
            connected: true,
            mosh_enabled: false,
            et_enabled: false,
            hostname: "10.0.0.1".into(),
            username: "ops".into(),
            port: Some(22),
        }
    }

    #[test]
    fn filters_non_reusable_and_sftp_owned_sessions() {
        let mut s = sample_session("sftp-1", "h1");
        assert!(!is_reusable_sftp_source_session(&s));

        s = sample_session("sess-1", "h1");
        assert!(is_reusable_sftp_source_session(&s));

        for proto in ["serial", "local", "telnet", "vnc", "rdp", "plugin:custom"] {
            s.protocol = Some(proto.into());
            assert!(!is_reusable_sftp_source_session(&s), "{proto} must not be reusable");
        }
        s.protocol = None;
        assert!(is_reusable_sftp_source_session(&s));

        s.mosh_enabled = true;
        assert!(!is_reusable_sftp_source_session(&s));
        s.mosh_enabled = false;
        s.et_enabled = true;
        assert!(!is_reusable_sftp_source_session(&s));
        s.et_enabled = false;
        s.connected = false;
        assert!(!is_reusable_sftp_source_session(&s));
    }

    #[test]
    fn list_sftp_connected_hosts_overlays_live_endpoint_and_keeps_latest_session() {
        let mut h1 = sample_host("h1", "Beta");
        h1.hostname = "edited.example.com".into();
        h1.port = 2222;
        let h2 = sample_host("h2", "Alpha");
        let mut h3 = sample_host("h3", "Serial Box");
        h3.protocol = HostProtocol::Serial;

        let hosts_by_id = HashMap::from([
            ("h1".into(), h1),
            ("h2".into(), h2),
            ("h3".into(), h3),
        ]);

        let mut s1 = sample_session("sess-1", "h1");
        s1.hostname = "live.example.com".into();
        s1.port = None;
        let mut s1_new = sample_session("sess-2", "h1");
        s1_new.hostname = "live2.example.com".into();
        s1_new.port = Some(2200);
        let s2 = sample_session("sess-3", "h2");
        let s3 = sample_session("sess-4", "h3");

        let connected = list_sftp_connected_hosts(&[s1, s2, s1_new, s3], &hosts_by_id);
        assert_eq!(connected.len(), 2);
        assert_eq!(connected[0].host.label, "Alpha");
        assert_eq!(connected[0].session_id, "sess-3");
        assert_eq!(connected[1].host.label, "Beta");
        assert_eq!(connected[1].session_id, "sess-2");
        assert_eq!(connected[1].host.hostname, "live2.example.com");
        assert_eq!(connected[1].host.port, 2200);
    }

    #[test]
    fn resolve_transfer_source_matches_live_endpoint_when_vault_edited() {
        let mut h1 = sample_host("h1", "Prod");
        h1.port = 2222; // edited after connect
        let hosts_by_id = HashMap::from([("h1".into(), h1.clone())]);

        let mut old = sample_session("sess-a", "h1");
        old.port = Some(22);
        let mut edited = sample_session("sess-b", "h1");
        edited.port = Some(2222);

        let sessions = vec![old, edited];
        assert_eq!(
            resolve_sftp_transfer_source_session_id(&sessions, &hosts_by_id, "h1", Some(&h1)),
            Some("sess-b".into())
        );
    }

    #[test]
    fn picker_sessions_equal_ignores_reorder_false_positives() {
        let s1 = sample_session("a", "h1");
        let s2 = sample_session("b", "h2");
        assert!(sftp_picker_sessions_equal(&[s1.clone(), s2.clone()], &[s1.clone(), s2.clone()]));
        assert!(!sftp_picker_sessions_equal(&[s1.clone(), s2.clone()], &[s2, s1]));
    }
}
