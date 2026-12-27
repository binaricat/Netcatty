use super::*;
use crate::models::{GroupConfig, KeySource, KeyType};

fn key() -> SshKey {
    serde_json::from_value(serde_json::json!({"id":"one","label":"Test key","type":"ED25519","privateKey":"","publicKey":"ssh-ed25519 fixture","category":"key","source":"imported","created":0})).unwrap()
}

#[test]
fn old_passwords_new_automatic_hosts_and_inferred_certificates_have_distinct_rules() {
    let mut host = Host::default();
    host.auth_policy_version = None;
    host.auth_method = None;
    host.password = Some("example".into());
    assert_eq!(visible_method(&host), Method::Password);
    assert_eq!(resolve(&host, &[], &[], true).method, Method::Password);
    host.save_password = Some(false);
    assert_eq!(
        method_for_persistence(&host, &[], &[], &[]),
        Some(Method::Password)
    );
    host.auth_policy_version = Some(1);
    assert_eq!(visible_method(&host), Method::Auto);
    assert_eq!(resolve(&host, &[], &[], true).method, Method::Auto);
    assert_eq!(method_for_persistence(&host, &[], &[], &[]), None);
    let mut stored = key();
    host.identity_file_id = Some(stored.id.clone());
    stored.certificate = Some("test certificate".into());
    let keys = [stored];
    assert_eq!(resolve(&host, &keys, &[], true).method, Method::Certificate);
    host.auth_method = Some(Method::Password);
    assert!(resolve(&host, &keys, &[], true).key.is_none());
    host.auth_method = None;
    host.identity_file_paths = Some(vec!["path".into()]);
    assert_eq!(resolve(&host, &keys, &[], true).method, Method::Key);
    host.use_ssh_agent = Some(true);
    assert_eq!(resolve(&host, &keys, &[], true).method, Method::Auto);
}

#[test]
fn host_keeps_following_group_unless_explicitly_detached() {
    let group = GroupConfig {
        path: "a".into(),
        identity_id: Some("profile".into()),
        ..Default::default()
    };
    let identity:Identity=serde_json::from_value(serde_json::json!({"id":"profile","label":"Test","username":"  member ","authMethod":"key","keyId":"one","created":0})).unwrap();
    let keys = [key()];
    let identities = [identity];
    let groups = [group];
    let mut host = Host {
        group: Some("a/b".into()),
        username: String::new(),
        auth_method: None,
        ..Default::default()
    };
    let effective = crate::host_tree::resolve_effective_host(&host, &groups, None).host;
    let login = resolve(&effective, &keys, &identities, false);
    assert_eq!(
        (login.method, login.username, login.key_id),
        (Method::Key, "member", Some("one"))
    );
    assert_eq!(
        method_for_persistence(&host, &keys, &identities, &groups),
        None
    );
    select_method(&mut host, Method::Key, Method::Password);
    let effective = crate::host_tree::resolve_effective_host(&host, &groups, None).host;
    let detached = resolve(&effective, &keys, &identities, false);
    assert_eq!(detached.method, Method::Password);
    assert!(detached.identity.is_none() && detached.key.is_none());
    host.auth_method = Some(Method::Key);
    assert!(!has_required_credential(&host, &keys, &identities));
    host.identity_file_paths = Some(vec![" /path/key ".into()]);
    assert!(has_required_credential(&host, &keys, &identities));
    host.auth_method = Some(Method::Certificate);
    assert!(!has_required_credential(&host, &keys, &identities));
    host.identity_id = Some("removed".into());
    host.auth_method = Some(Method::Auto);
    assert!(!has_required_credential(&host, &keys, &identities));
}

#[test]
fn switches_reset_only_incompatible_configuration_and_keep_automatic_agent_optional() {
    let mut host = Host {
        identity_file_id: Some("one".into()),
        identity_id: Some("profile".into()),
        identity_file_paths: Some(vec!["path".into()]),
        ..Default::default()
    };
    select_method(&mut host, Method::Key, Method::Key);
    assert_eq!(host.identity_file_id.as_deref(), Some("one"));
    host.identity_agent = Some(" 'NoNe' ".into());
    host.identities_only = Some(true);
    select_method(&mut host, Method::Key, Method::Auto);
    assert_eq!(
        (
            host.identity_id.as_deref(),
            host.identity_file_id.as_deref(),
            host.identity_file_paths.as_deref()
        ),
        (Some(""), None, None)
    );
    assert!(
        host.identity_agent.is_none()
            && host.identities_only.is_none()
            && host.use_ssh_agent.is_none()
    );
    host.identity_agent = Some("/example/agent".into());
    set_agent_enabled(&mut host, Method::Auto, true);
    assert_eq!(host.use_ssh_agent, Some(true));
    set_agent_enabled(&mut host, Method::Auto, false);
    assert_eq!(host.use_ssh_agent, Some(false));
    host.identity_agent = None;
    host.extras.insert("addKeysToAgent".into(), "no".into());
    set_agent_enabled(&mut host, Method::Auto, true);
    assert_eq!(host.use_ssh_agent, None);
}

#[test]
fn agent_policy_respects_explicit_choices_and_handles_hardware_certificates() {
    let mut host = Host {
        auth_method: Some(Method::Key),
        identity_file_id: Some("one".into()),
        ..Default::default()
    };
    let mut keys = [key()];
    let policy = |h: &Host, keys: &[SshKey]| agent_selection(h, &resolve(h, keys, &[], false));
    assert!(!policy(&host, &keys).enabled);
    host.use_ssh_agent = Some(true);
    assert!(policy(&host, &keys).restricted);
    keys[0].public_key = None;
    assert!(!policy(&host, &keys).enabled);
    keys[0].source = KeySource::Reference;
    keys[0].file_path = Some("test".into());
    assert!(policy(&host, &keys).restricted);
    keys[0].certificate = Some("certificate".into());
    assert!(!policy(&host, &keys).enabled);
    keys[0].key_type = KeyType::Ed25519Sk;
    host.use_ssh_agent = Some(false);
    host.identity_agent = Some("none".into());
    host.agent_forwarding = Some(true);
    let hardware = policy(&host, &keys);
    assert!(hardware.enabled && hardware.restricted);
    // The SK signer is required, but an ambient agent must not be selected.
    assert_eq!(hardware.identity_agent.as_deref(), Some("none"));
    keys[0].public_key = Some("sk-ssh-ed25519-cert-v01@openssh.com fixture".into());
    keys[0].key_type = KeyType::Ed25519;
    assert!(is_hardware_key(&keys[0]));
    assert_eq!(policy(&host, &keys).public_keys.len(), 2);
    host.auth_method = Some(Method::Password);
    assert!(!policy(&host, &keys).enabled);
}

#[test]
fn old_host_placeholder_and_password_only_group_migrate_before_inheritance() {
    let mut old = Host {
        auth_method: Some(Method::Password),
        group: Some("group".into()),
        ..Default::default()
    };
    let group = GroupConfig {
        path: "group".into(),
        password: Some("example".into()),
        ..Default::default()
    };
    let effective = crate::host_tree::resolve_effective_host(&old, &[group], None).host;
    assert_eq!(effective.auth_method, Some(Method::Password));
    let untouched = crate::host_tree::resolve_effective_host(&old, &[], None).host;
    assert_eq!(untouched.auth_policy_version, Some(1));
    assert_eq!(untouched.auth_method, None);
    old.save_password = Some(false);
    migrate_saved_method(&mut old);
    assert_eq!(old.auth_method, Some(Method::Password));
    old.identity_file_id = Some("other".into());
    migrate_saved_method(&mut old);
    assert_eq!(old.auth_method, Some(Method::Password));
    old.auth_policy_version = None;
    migrate_saved_method(&mut old);
    assert_eq!(old.auth_method, None);
}

#[test]
fn identity_agent_none_disables_login_even_when_saved_toggle_is_missing_or_stale() {
    for method in [Method::Auto, Method::Key] {
        for toggle in [None, Some(true), Some(false)] {
            let host = Host {
                auth_method: Some(method),
                identity_agent: Some(" 'NoNe' ".into()),
                identity_file_paths: Some(vec!["~/.ssh/id_example".into()]),
                use_ssh_agent: toggle,
                agent_forwarding: Some(true),
                ..Default::default()
            };
            let login = resolve(&host, &[], &[], false);
            let agent = agent_selection(&host, &login);
            assert!(!agent.enabled, "method={method:?} toggle={toggle:?}");
            assert!(!agent.restricted);
            assert!(agent.identity_agent.is_none());
        }
    }
}

#[test]
fn imported_agent_socket_is_retained_for_automatic_login_or_explicit_forwarding() {
    use crate::importers::{OpenSshConfigImporter, VaultImporter};
    let mut imported = OpenSshConfigImporter::default()
        .import_str("Host custom\n IdentityAgent \"/tmp/agent socket\"\nHost off\n IdentityAgent none")
        .unwrap();
    for host in &mut imported.hosts {
        for toggle in [None, Some(true), Some(false)] {
            host.use_ssh_agent = toggle;
            host.auth_method = Some(Method::Auto);
            let agent = agent_selection(host, &resolve(host, &[], &[], false));
            let enabled = host.label == "custom" && toggle != Some(false);
            assert_eq!(agent.enabled, enabled);
            assert_eq!(agent.identity_agent.as_deref(), enabled.then_some("/tmp/agent socket"));
        }
        host.auth_method = Some(Method::Password);
        host.agent_forwarding = Some(true);
        let agent = agent_selection(host, &resolve(host, &[], &[], true));
        assert!(!agent.enabled);
        assert_eq!(agent.identity_agent.as_deref(), (host.label == "custom").then_some("/tmp/agent socket"));
    }
}
