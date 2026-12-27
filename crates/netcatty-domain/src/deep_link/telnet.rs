//! Resolve a Telnet launch against group-expanded hosts before selecting secrets.
use super::{
    mark_ephemeral, normalize_hostname, BuiltInHostProtocol, Host, HostProtocol,
    TelnetDeepLinkTarget, DEFAULT_TELNET_PORT,
};
use crate::models::Identity;

pub fn unique_match(
    hosts: impl IntoIterator<Item = Host>,
    identities: &[Identity],
    target: &TelnetDeepLinkTarget,
) -> Option<Host> {
    let mut candidates = hosts.into_iter().filter_map(|mut host| {
        let primary = host.protocol == Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet));
        if !primary && host.telnet_enabled != Some(true) {
            return None;
        }
        let port = host
            .telnet_port
            .or(if primary { host.port } else { None })
            .unwrap_or(DEFAULT_TELNET_PORT);
        if port != target.port || normalize_hostname(&host.hostname) != target.hostname {
            return None;
        }
        if let Some(user) = host
            .telnet_identity_id
            .as_ref()
            .and_then(|id| identities.iter().find(|identity| &identity.id == id))
            .map(|identity| identity.username.trim())
            .filter(|user| !user.is_empty())
        {
            host.telnet_username = Some(user.into());
        }
        let username = host
            .telnet_username
            .as_deref()
            .unwrap_or(&host.username)
            .trim();
        if target.password.is_none()
            && target
                .username
                .as_deref()
                .is_some_and(|user| user != username)
        {
            return None;
        }
        Some(host)
    });
    let host = candidates.next()?;
    candidates.next().is_none().then_some(host)
}

pub fn connection(mut host: Host, target: &TelnetDeepLinkTarget, id: &str, now: i64) -> Host {
    host.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet));
    host.port = Some(target.port);
    host.telnet_enabled = Some(true);
    host.telnet_port = Some(target.port);
    host.mosh_enabled = Some(false);
    host.et_enabled = Some(false);
    if let Some(password) = &target.password {
        host.id = id.into();
        host.created_at = Some(now);
        host.group = Some(String::new());
        host.save_password = Some(false);
        host.identity_id = None;
        host.password = None;
        host.telnet_identity_id = None;
        host.extras.remove("gpuiTelnetPassword");
        host.extras.remove("gpuiHostPassword");
        if let Some(user) = &target.username {
            host.username = user.clone();
            host.telnet_username = Some(user.clone());
        }
        host.telnet_password = Some(password.clone());
        mark_ephemeral(&mut host);
    }
    host
}

#[cfg(test)]
mod tests {
    use super::super::{host_is_ephemeral, parse_telnet_deep_link};
    use super::*;

    fn fixture() -> Host {
        let mut host = Host {
            id: "saved".into(),
            hostname: "Router.test".into(),
            port: Some(22),
            telnet_enabled: Some(true),
            telnet_identity_id: Some("id".into()),
            username: "stored".into(),
            group: Some("group".into()),
            charset: Some("GBK".into()),
            ..Default::default()
        };
        host.extras.insert("gpuiTelnetPassword".into(), true.into());
        host
    }

    #[test]
    fn telnet_deep_link_resolves_identity_and_rejects_ambiguous_matches() {
        let identity: Identity = serde_json::from_value(serde_json::json!({
            "id":"id","label":"Fixture","username":" operator ","authMethod":"password","created":1
        }))
        .unwrap();
        let target = parse_telnet_deep_link("telnet://operator@router.test").unwrap();
        assert!(unique_match([fixture()], &[], &target).is_none());
        let identities = [identity];
        assert!(unique_match([fixture(), fixture()], &identities, &target).is_none());
        let host = unique_match([fixture()], &identities, &target).unwrap();
        let result = connection(host, &target, "ignored", 0);
        assert_eq!(result.id, "saved");
        assert_eq!(result.port, Some(23));
        assert_eq!(result.telnet_username.as_deref(), Some("operator"));
        assert!(!host_is_ephemeral(&result));
    }

    #[test]
    fn telnet_deep_link_password_keeps_charset_without_reusing_vault_credentials() {
        let target = parse_telnet_deep_link("telnet://guest:temporary@router.test").unwrap();
        let host = unique_match([fixture()], &[], &target).unwrap();
        let result = connection(host, &target, "temporary-id", 10);
        assert!(host_is_ephemeral(&result));
        assert_eq!(result.charset.as_deref(), Some("GBK"));
        assert_eq!(result.telnet_username.as_deref(), Some("guest"));
        assert_eq!(result.telnet_password.as_deref(), Some("temporary"));
        assert_eq!(result.telnet_identity_id, None);
        assert_eq!(result.group.as_deref(), Some(""));
        assert!(!result.extras.contains_key("gpuiTelnetPassword"));
        assert_eq!(result.save_password, Some(false));
    }
}
