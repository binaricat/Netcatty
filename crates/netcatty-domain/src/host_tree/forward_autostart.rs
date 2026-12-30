//! Launch-time checks matching usePortForwardingAutoStart. The normal host
//! resolver discards dangling profile IDs. Check them before that can silently
//! turn an unattended tunnel into a direct connection.
use crate::{
    host_tree::resolve_effective_host,
    models::{Host, ProxySelection, SyncPayload},
};
use std::collections::HashSet;

const AUTH: &str = "Host authentication configuration is not ready";
const ROUTE: &str = "Proxy or jump host configuration is not ready";
const MISSING: &str = "Host not found";
const EMPTY: &str = "Rule host is not configured";

fn check_auth(host: &Host, payload: &SyncPayload) -> Result<(), &'static str> {
    let missing_key = |id: &str| !id.is_empty() && !payload.keys.iter().any(|key| key.id == id);
    if let Some(id) = host.identity_id.as_deref().filter(|s| !s.is_empty()) {
        let identity = payload.identities.iter().find(|i| i.id == id).ok_or(AUTH)?;
        if identity.key_id.as_deref().is_some_and(missing_key) {
            return Err(AUTH);
        }
    }
    if host.identity_file_id.as_deref().is_some_and(missing_key) {
        return Err(AUTH);
    }
    Ok(())
}

pub fn check(id: Option<&str>, payload: Option<&SyncPayload>) -> Result<(), &'static str> {
    let id = id.filter(|s| !s.is_empty()).ok_or(EMPTY)?;
    let payload = payload.ok_or(MISSING)?;
    let mut todo = vec![payload.hosts.iter().find(|h| h.id == id).ok_or(MISSING)?];
    let mut seen = HashSet::new();
    while let Some(raw) = todo.pop() {
        if !seen.insert(raw.id.as_str()) {
            continue;
        }
        if let Some(reason) = raw.desktop_execution_error() {
            return Err(reason);
        }
        check_auth(raw, payload)?;
        // Resolve inheritance without filtering unavailable profiles or
        // fetching passwords. Direct and empty overrides stay authoritative.
        let effective = resolve_effective_host(raw, &payload.group_configs, None);
        check_auth(&effective.host, payload)?;
        if let Some(ProxySelection::Profile(profile)) = effective.effective_proxy {
            if !payload.proxy_profiles.iter().any(|p| p.id == profile) {
                return Err(ROUTE);
            }
        }
        if let Some(chain) = effective.host.host_chain {
            for hop in chain.host_ids {
                let target = payload.hosts.iter().find(|h| h.id == hop).ok_or(ROUTE)?;
                todo.push(target);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn host(id: &str) -> Host {
        Host {
            id: id.into(),
            label: id.into(),
            hostname: "127.0.0.1".into(),
            username: "fixture".into(),
            ..Default::default()
        }
    }

    #[test]
    fn blocked_hosts_and_inherited_hops_report_the_original_reason_before_auth() {
        let mut data = SyncPayload::default();
        data.hosts = vec![host("db"), host("jump"), host("direct")];
        data.hosts[0].group = Some("prod".into());
        data.group_configs = serde_json::from_value(json!([
            {"path":"prod","hostChain":{"hostIds":["jump"]}}
        ])).unwrap();
        data.hosts[1].extras.insert("gpuiInvalidPort".into(), json!(70000));
        data.hosts[1].identity_id = Some("unavailable".into());
        let reason = data.hosts[1].desktop_execution_error().unwrap();
        assert_eq!(check(Some("jump"), Some(&data)), Err(reason));
        assert_eq!(check(Some("db"), Some(&data)), Err(reason));
        assert_eq!(check(Some("direct"), Some(&data)), Ok(()));
    }

    #[test]
    fn unresolved_proxy_profiles_never_fall_back_to_direct_or_ancestors() {
        let mut data = SyncPayload::default();
        data.hosts = vec![host("bad"), host("good")];
        data.hosts[0].group = Some("prod/db".into());
        data.hosts[0].proxy_profile_id = Some("missing".into());
        data.proxy_profiles = serde_json::from_value(json!([
        {"id":"ok","label":"Proxy","config":{"type":"http","host":"127.0.0.1","port":3128},"createdAt":1}
    ])).unwrap();
        data.group_configs = serde_json::from_value(json!([
            {"path":"prod","proxyProfileId":"ok"}
        ]))
        .unwrap();
        let ready = |data: &SyncPayload| check(Some("bad"), Some(data));
        assert_eq!(ready(&data), Err(ROUTE));
        assert_eq!(check(Some("good"), Some(&data)), Ok(()));
        assert_eq!(check(None, Some(&data)), Err(EMPTY));
        assert_eq!(check(Some("gone"), Some(&data)), Err(MISSING));
        data.hosts[0].proxy_profile_id = None;
        assert_eq!(ready(&data), Ok(()));
        data.group_configs[0].proxy_profile_id = Some("missing".into());
        assert_eq!(ready(&data), Err(ROUTE));
        data.hosts[0].direct_proxy = Some(true);
        assert_eq!(ready(&data), Ok(()));
        data.hosts[0].direct_proxy = None;
        data.hosts[0].proxy_profile_id = Some("ok".into());
        assert_eq!(ready(&data), Ok(()));
    }

    #[test]
    fn inherited_jumps_check_missing_identity_and_linked_key_before_starting() {
        let mut data = SyncPayload::default();
        data.hosts = vec![host("db"), host("jump")];
        data.hosts[0].group = Some("prod".into());
        data.group_configs = serde_json::from_value(json!([
            {"path":"prod","hostChain":{"hostIds":["jump"]}}
        ]))
        .unwrap();
        let ready = |data: &SyncPayload| check(Some("db"), Some(data));
        data.hosts[1].proxy_profile_id = Some("absent".into());
        assert_eq!(ready(&data), Err(ROUTE));
        data.hosts[1].proxy_profile_id = None;
        data.hosts[1].identity_id = Some("user".into());
        assert_eq!(ready(&data), Err(AUTH));
        data.identities = serde_json::from_value(json!([
        {"id":"user","label":"SSH","username":"fixture","authMethod":"key","keyId":"missing","created":1}
    ])).unwrap();
        assert_eq!(ready(&data), Err(AUTH));
        data.identities[0].key_id = None;
        data.identities[0].auth_method = crate::models::IdentityAuthMethod::Password;
        assert_eq!(ready(&data), Ok(()));
        data.hosts[0].identity_file_id = Some("bad-key".into());
        assert_eq!(ready(&data), Err(AUTH));
        data.hosts[0].identity_file_id = Some(String::new());
        data.hosts.pop();
        assert_eq!(ready(&data), Err(ROUTE));
        data.hosts[0].host_chain = Some(serde_json::from_value(json!({"hostIds":[]})).unwrap());
        assert_eq!(ready(&data), Ok(()));
    }
}
