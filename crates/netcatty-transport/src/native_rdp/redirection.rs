//! Redirect state is private to this connection. Never change the dial address,
//! persist handover credentials or add a one-time certificate to trusted hosts.
use super::*;
use ironrdp_pdu::rdp::server_redirection::{ServerRedirectionFlags, ServerRedirectionPdu};

#[derive(Default)]
pub(super) struct Handover {
    hops: u8,
    session: u32,
    cookie: Option<Vec<u8>>,
    certificate: Option<Vec<u8>>,
}

fn normalize(value: &str) -> String {
    let value = value.trim();
    let host = if let Some(rest) = value.strip_prefix('[') {
        rest.split_once(']').map(|(h, _)| h).unwrap_or(value)
    } else if let Some((h, port)) = value.split_once(':') {
        if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            value
        }
    } else {
        value
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn allowed(pdu: &ServerRedirectionPdu, original: &str, ssh: Option<&str>) -> bool {
    let target = normalize(original);
    let alias = if matches!(target.as_str(), "127.0.0.1" | "localhost" | "::1") {
        ssh.map(normalize)
    } else {
        None
    };
    let mut named = false;
    for candidate in pdu
        .target_net_address
        .iter()
        .chain(&pdu.target_fqdn)
        .chain(&pdu.target_netbios_name)
        .chain(pdu.target_net_addresses.iter().flatten())
        .filter(|s| !s.trim().is_empty())
    {
        named = true;
        let host = normalize(candidate);
        if host.is_empty() {
            continue;
        }
        if std::iter::once(&target)
            .chain(alias.iter())
            .any(|expected| {
                expected == &host
                    || (!host.contains('.') && expected.starts_with(&format!("{host}.")))
            })
        {
            return true;
        }
    }
    !named
}

fn password_text(raw: &[u8]) -> Option<String> {
    if raw.len() < 4 || raw.len() % 2 != 0 || !raw.ends_with(&[0, 0]) {
        return None;
    }
    let words = raw[..raw.len() - 2]
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect::<Vec<_>>();
    if words.contains(&0) {
        return None;
    }
    String::from_utf16(&words).ok()
}

impl Handover {
    pub(super) fn configure(&self, connector: ClientConnector) -> ClientConnector {
        let mut flags = gcc::RedirectionFlags::REDIRECTION_SUPPORTED;
        if self.session != 0 {
            flags |= gcc::RedirectionFlags::REDIRECTED_SESSION_FIELD_VALID;
        }
        let connector = connector.with_cluster_data(gcc::ClientClusterData {
            flags,
            redirection_version: gcc::RedirectionVersion::V6,
            redirected_session_id: self.session,
        });
        if let Some(cookie) = &self.cookie {
            connector.with_redirection_password_cookie(cookie.clone())
        } else {
            connector
        }
    }

    pub(super) fn trusts(&self, der: &[u8]) -> bool {
        self.certificate.as_deref() == Some(der)
    }

    pub(super) fn follow(
        &mut self,
        cfg: &mut RdpConfig,
        route: &DesktopRoute,
        pdu: ServerRedirectionPdu,
        selected: u32,
    ) -> Result<(), TransportError> {
        if self.hops >= 3 {
            return Err(session_error(
                "RDP server exceeded the maximum redirection limit (3)",
            ));
        }
        let ssh = match route {
            DesktopRoute::Ssh(c) => Some(c.peer_endpoint().0),
            _ => None,
        };
        if !allowed(&pdu, &cfg.hostname, ssh) {
            return Err(session_error(
                "RDP redirection to another host is not allowed",
            ));
        }
        let user = pdu.username.filter(|s| !s.trim().is_empty());
        let domain = pdu.domain.filter(|s| !s.trim().is_empty());
        let info = pdu
            .load_balance_info
            .map(String::from_utf8)
            .transpose()
            .map_err(|_| session_error("Invalid RDP routing token"))?
            .filter(|s| !s.trim().is_empty());
        let cookie = pdu.password.filter(|bytes| !bytes.is_empty());
        if pdu.session_id == 0 && user.is_none() && info.is_none() && cookie.is_none() {
            return Err(session_error(
                "RDP server sent an empty redirection request",
            ));
        }
        // GNOME Remote Desktop 50.2 sets LB_PASSWORD_IS_PK_ENCRYPTED even
        // for its UTF-16 one-time credentials (grd_session_rdp_send_server_redirection).
        // Only recognize that handover on NLA. Other PK cookies stay opaque.
        let one_time = |s: &str| s.len() == 16 && s.bytes().all(|b| b.is_ascii_graphic());
        let grd_handover = (selected == RDP_PROTO_HYBRID_NLA
            || selected == ironrdp_pdu::nego::SecurityProtocol::HYBRID_EX.bits())
            && info.is_some()
            && pdu.redirection_guid.is_some()
            && pdu.target_certificate.is_some()
            && user.as_deref().is_some_and(one_time);
        if let Some(user) = user {
            cfg.username = user;
            cfg.domain = domain;
        } else if domain.is_some() {
            cfg.domain = domain;
        }
        let encrypted = pdu
            .flags
            .contains(ServerRedirectionFlags::PASSWORD_IS_PK_ENCRYPTED);
        if !encrypted || grd_handover {
            if let Some(text) = cookie
                .as_deref()
                .and_then(password_text)
                .filter(|s| !encrypted || one_time(s))
            {
                cfg.password = Some(text);
            }
        }
        cfg.load_balance_info = info;
        self.hops += 1;
        self.session = pdu.session_id;
        self.cookie = cookie;
        // A server reached without TLS cannot authorize another certificate.
        self.certificate = pdu
            .target_certificate
            .filter(|_| selected != RDP_PROTO_STANDARD)
            .and_then(|cert| cert.certificate_der().map(<[u8]>::to_vec));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_target_only_including_tunneled_loopback() {
        let pdu = ServerRedirectionPdu {
            target_netbios_name: Some("SERVER".into()),
            ..Default::default()
        };
        assert!(allowed(&pdu, "server.test.", None));
        assert!(!allowed(&pdu, "target.test", Some("server.test")));
        assert!(allowed(&pdu, "[::1]:3389", Some("server.test")));
        assert!(allowed(&Default::default(), "target.test", None));
    }

    #[test]
    fn gnome_nla_handover_uses_the_one_time_pair_without_reinterpreting_other_pk_cookies() {
        let pdu = ServerRedirectionPdu {
            flags: ServerRedirectionFlags::PASSWORD_IS_PK_ENCRYPTED,
            username: Some("temporary-user01".into()),
            password: Some(
                "temporary-pass01\0"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect(),
            ),
            load_balance_info: Some(b"12345".to_vec()),
            redirection_guid: Some(vec![1; 50]),
            target_certificate: Some(Default::default()),
            ..Default::default()
        };
        let follow = |pdu, protocol| {
            let mut cfg = RdpConfig {
                password: Some("initial".into()),
                ..Default::default()
            };
            Handover::default()
                .follow(&mut cfg, &DesktopRoute::Direct, pdu, protocol)
                .unwrap();
            cfg.password.unwrap()
        };
        assert_eq!(
            follow(pdu.clone(), RDP_PROTO_HYBRID_NLA),
            "temporary-pass01"
        );
        assert_eq!(follow(pdu.clone(), RDP_PROTO_STANDARD), "initial");
        let mut opaque = pdu.clone();
        opaque.password = Some(vec![0xff; 128]);
        assert_eq!(follow(opaque, RDP_PROTO_HYBRID_NLA), "initial");
        let other = ServerRedirectionPdu {
            redirection_guid: None,
            ..pdu
        };
        assert_eq!(follow(other, RDP_PROTO_HYBRID_NLA), "initial");
    }

    #[test]
    fn handover_credentials_are_ephemeral_and_redirects_are_bounded() {
        let mut cfg = RdpConfig {
            hostname: "example.test".into(),
            domain: Some("domain".into()),
            ..Default::default()
        };
        let mut state = Handover::default();
        let follow = |state: &mut Handover, cfg: &mut RdpConfig, pdu| {
            state.follow(cfg, &DesktopRoute::Direct, pdu, 1)
        };
        assert!(follow(&mut state, &mut cfg, Default::default()).is_err());
        follow(
            &mut state,
            &mut cfg,
            ServerRedirectionPdu {
                session_id: 2,
                username: Some("handover".into()),
                password: Some(vec![65, 0, 0, 0]),
                ..Default::default()
            },
        )
        .unwrap();
        let next = ServerRedirectionPdu {
            session_id: 5,
            ..Default::default()
        };
        follow(&mut state, &mut cfg, next.clone()).unwrap();
        follow(&mut state, &mut cfg, next.clone()).unwrap();
        assert!(follow(&mut state, &mut cfg, next).is_err());
        assert_eq!(cfg.domain, None);
        assert_eq!(cfg.username, "handover");
        assert_eq!(cfg.password.as_deref(), Some("A"));
        assert_eq!(cfg.hostname, "example.test");
    }
}
