use super::*;

fn encode_jms(value: &Value) -> String {
    format!(
        "jms://{}",
        BASE64.encode(serde_json::to_vec(value).unwrap())
    )
}

fn host(id: &str, hostname: &str, username: &str, port: Option<u16>) -> Host {
    Host {
        id: id.into(),
        label: id.into(),
        hostname: hostname.into(),
        username: username.into(),
        port,
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
        ..Host::default()
    }
}

#[test]
fn ssh_deep_link_parses_user_host_port_ipv6_and_percent_encoded_password() {
    let target = parse_ssh_deep_link("  ssh://alice@example.com:2200 ").unwrap();
    assert_eq!(target.username.as_deref(), Some("alice"));
    assert_eq!(target.hostname, "example.com");
    assert_eq!(target.port, Some(2200));
    assert!(target.password.is_none());

    let v6 = parse_ssh_deep_link("ssh://bob@[2001:db8::10]:2222").unwrap();
    assert_eq!(v6.hostname, "2001:db8::10");
    assert_eq!(v6.port, Some(2222));

    let secret = parse_ssh_deep_link("ssh://alice:p%40ss@Example.COM:2200").unwrap();
    assert_eq!(secret.password.as_deref(), Some("p@ss"));
    assert_eq!(secret.hostname, "example.com");
    assert_eq!(
        parse_ssh_deep_link("ssh://a%20b@host")
            .unwrap()
            .username
            .as_deref(),
        Some("a b")
    );

    assert!(parse_ssh_deep_link("https://example.com").is_none());
    assert!(parse_ssh_deep_link("ssh://").is_none());
    assert!(parse_ssh_deep_link("ssh://example.com:99999").is_none());
    assert!(parse_ssh_deep_link("ssh://example.com:0").is_none());
    assert!(should_handle_ssh_deep_link("ssh://alice@example.com", true));
    assert!(!should_handle_ssh_deep_link(
        "ssh://alice@example.com",
        false
    ));
    assert!(!should_handle_ssh_deep_link("https://example.com", true));
}

#[test]
fn ssh_deep_link_matches_uniquely_and_builds_saved_ephemeral_and_draft_hosts() {
    let mut telnet = host("telnet", "example.com", "alice", Some(2200));
    telnet.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet));
    let hosts = vec![
        host("wrong-port", "example.com", "alice", Some(22)),
        host("match", "Example.COM", "alice", Some(2200)),
        telnet,
    ];
    let target = parse_ssh_deep_link("ssh://alice@example.com:2200").unwrap();
    assert_eq!(
        find_ssh_deep_link_host(&hosts, &target).unwrap().id,
        "match"
    );

    let ambiguous = vec![
        host("one", "example.com", "alice", Some(2200)),
        host("two", "example.com", "alice", Some(2222)),
    ];
    assert!(find_ssh_deep_link_host(
        &ambiguous,
        &parse_ssh_deep_link("ssh://alice@example.com").unwrap()
    )
    .is_none());
    let defaults = vec![
        host("custom", "example.com", "alice", Some(2200)),
        host("default-port", "example.com", "alice", None),
    ];
    assert_eq!(
        find_ssh_deep_link_host(
            &defaults,
            &parse_ssh_deep_link("ssh://alice@example.com").unwrap()
        )
        .unwrap()
        .id,
        "default-port"
    );

    let mut saved = host("saved", "example.com", "alice", Some(22));
    saved.mosh_enabled = Some(true);
    saved.et_enabled = Some(true);
    saved.ssh_input_compatibility = Some(true);
    let connection = build_ssh_deep_link_connection_host(&saved);
    assert_eq!(
        connection.protocol,
        Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh))
    );
    assert_eq!(connection.mosh_enabled, Some(false));
    assert_eq!(connection.et_enabled, Some(false));
    assert_eq!(connection.ssh_input_compatibility, Some(true));
    assert_eq!(saved.mosh_enabled, Some(true));

    let draft = build_ssh_deep_link_host_draft(
        &parse_ssh_deep_link("ssh://alice:secret@example.com:2200").unwrap(),
        "draft-id",
        123,
    );
    assert_eq!(draft.label, "alice@example.com");
    assert_eq!(draft.port, Some(2200));
    assert!(draft.password.is_none());
    assert!(draft.auth_method.is_none());
    assert_eq!(draft.ssh_input_compatibility, Some(false));
    assert_eq!(draft.group.as_deref(), Some(""));

    let ephemeral = build_ssh_deep_link_ephemeral_host(
        &parse_ssh_deep_link("ssh://alice:secret@example.com:2200").unwrap(),
        "ephemeral-id",
        789,
    );
    assert_eq!(ephemeral.password.as_deref(), Some("secret"));
    assert_eq!(ephemeral.auth_method, Some(HostAuthMethod::Password));
    assert_eq!(ephemeral.save_password, Some(false));
    assert!(host_is_ephemeral(&ephemeral));
    assert_eq!(ephemeral.mosh_enabled, Some(false));
    assert_eq!(ephemeral.et_enabled, Some(false));

    let mut effective = host("saved-id", "example.com", "vault-user", Some(2200));
    effective.group = Some("prod".into());
    effective.identity_id = Some("group-identity-1".into());
    effective.identity_file_id = Some("group-key-1".into());
    effective.identity_file_paths = Some(vec!["/home/user/.ssh/id_ed25519".into()]);
    effective.password = Some("vault-password".into());
    effective.auth_method = Some(HostAuthMethod::Key);
    effective.proxy_profile_id = Some("proxy-1".into());
    effective.host_chain = Some(crate::models::HostChainConfig {
        host_ids: vec!["jump-1".into()],
        ..crate::models::HostChainConfig::default()
    });
    effective.charset = Some("utf8".into());
    effective.legacy_algorithms = Some(true);
    effective.mosh_enabled = Some(true);
    let from_saved = build_ssh_deep_link_ephemeral_host_from_saved(
        &effective,
        &parse_ssh_deep_link("ssh://alice:otp@example.com:2200").unwrap(),
        "ephemeral-id",
        789,
    );
    assert_eq!(from_saved.username, "alice");
    assert_eq!(from_saved.password.as_deref(), Some("otp"));
    assert_eq!(from_saved.auth_method, Some(HostAuthMethod::Password));
    assert!(from_saved.identity_id.is_none());
    assert!(from_saved.identity_file_id.is_none());
    assert!(from_saved.identity_file_paths.is_none());
    assert_eq!(from_saved.group.as_deref(), Some(""));
    assert_eq!(from_saved.backed_by_saved_host, Some(true));
    assert!(from_saved.is_backed_by_saved_host());
    assert_eq!(from_saved.legacy_algorithms, Some(true));
    assert_eq!(from_saved.proxy_profile_id.as_deref(), Some("proxy-1"));
    assert_eq!(
        from_saved.host_chain.unwrap().host_ids,
        vec!["jump-1".to_string()]
    );
    assert_eq!(from_saved.charset.as_deref(), Some("utf8"));
    assert_eq!(from_saved.mosh_enabled, Some(false));

    let open = build_ssh_deep_link_open_host(
        &[],
        &parse_ssh_deep_link("ssh://root@missing.example.com:2200").unwrap(),
        "draft-id",
        456,
    );
    assert_eq!(open.id, "draft-id");
    assert!(open.password.is_none());
    match plan_ssh_deep_link(
        &parse_ssh_deep_link("ssh://alice@example.com:2200").unwrap(),
        Some(&hosts[1]),
        Some(&hosts[1]),
        "new",
        1,
    ) {
        SshDeepLinkPlan::ConnectSaved(host) => assert_eq!(host.id, "match"),
        other => panic!("expected saved connect, got {other:?}"),
    }
}

#[test]
fn jms_deep_link_decodes_gateway_embedded_rdp_and_dispatch_hosts() {
    let payload = serde_json::json!({
        "version": 2,
        "id": "legacy-id",
        "value": "legacy-secret",
        "name": "account@asset",
        "protocol": "ssh",
        "token": { "id": "token-id", "value": "token-secret" },
        "asset": { "name": "Production Server" },
        "endpoint": { "host": "gw.example.com", "port": 2222 }
    });
    let target = parse_jms_deep_link(&encode_jms(&payload)).unwrap();
    assert_eq!(target.protocol, "ssh");
    assert_eq!(target.hostname, "gw.example.com");
    assert_eq!(target.port, 2222);
    assert_eq!(target.username, "JMS-token-id");
    assert_eq!(target.password, "token-secret");
    assert_eq!(target.label, "Production Server");

    let encoded = BASE64
        .encode(serde_json::to_vec(&payload).unwrap())
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_string();
    assert_eq!(
        parse_jms_deep_link(&format!("jms://{encoded}/"))
            .unwrap()
            .hostname,
        "gw.example.com"
    );

    let legacy = parse_jms_deep_link(&encode_jms(&serde_json::json!({
        "protocol": "sftp",
        "id": "legacy-id",
        "value": "legacy-secret",
        "endpoint": { "host": "gw.example.com", "port": "2222" }
    })))
    .unwrap();
    assert_eq!(legacy.username, "JMS-legacy-id");
    assert_eq!(legacy.protocol, "sftp");
    assert!(parse_jms_deep_link(&encode_jms(&serde_json::json!({
        "protocol": "ssh",
        "token": { "id": "token-id", "value": "token-secret" }
    })))
    .is_none());
    assert!(parse_jms_deep_link("jms://%%%").is_none());
    assert_eq!(
        parse_jms_deep_link(&encode_jms(&serde_json::json!({
            "protocol": "mysql",
            "token": { "id": "token-id", "value": "token-secret" },
            "endpoint": { "host": "gw.example.com", "port": 2222 }
        })))
        .unwrap()
        .protocol,
        "mysql"
    );
    assert!(matches!(
        parse_jms_deep_link_result(&encode_jms(&serde_json::json!({"protocol": "mysql"}))),
        JmsDeepLinkParse::UnsupportedProtocol { protocol } if protocol == "mysql"
    ));
    assert!(matches!(
        parse_jms_deep_link_result("jms://"),
        JmsDeepLinkParse::Invalid
    ));
    assert!(matches!(
        parse_jms_deep_link_result(&encode_jms(&serde_json::json!({"protocol": "  RDP  "}))),
        JmsDeepLinkParse::Invalid
    ));
    for protocol in ["ssh", "sftp", "telnet"] {
        assert!(matches!(
            parse_jms_deep_link_result(&encode_jms(&serde_json::json!({
                "protocol": protocol,
                "token": { "id": "token-id", "value": "token-secret" },
                "asset": { "name": "Production Server" },
                "endpoint": { "host": "gw.example.com", "port": 2222 }
            }))),
            JmsDeepLinkParse::Target(_)
        ));
    }
    assert!(is_supported_jms_protocol("SFTP"));
    assert!(!is_supported_jms_protocol("mysql"));

    let ssh_host = build_jms_deep_link_ephemeral_host(&target, "ephemeral-id", 456);
    assert_eq!(
        ssh_host.protocol,
        Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh))
    );
    assert_eq!(ssh_host.auth_method, Some(HostAuthMethod::Password));
    assert_eq!(ssh_host.save_password, Some(false));
    assert!(host_is_ephemeral(&ssh_host));
    assert!(!host_opens_sftp_panel(&ssh_host));
    assert_eq!(ssh_host.mosh_enabled, Some(false));
    assert_eq!(ssh_host.et_enabled, Some(false));

    let sftp = build_jms_deep_link_ephemeral_host(&legacy, "ephemeral-id", 456);
    assert!(host_opens_sftp_panel(&sftp));
    assert_eq!(
        sftp.protocol,
        Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh))
    );

    let rdp = parse_jms_deep_link_result(&encode_jms(&serde_json::json!({
        "protocol": "rdp",
        "token": { "id": "rdp-tok", "value": "rdp-secret" },
        "endpoint": { "host": "gw.example.com", "rdp_port": 33890 },
        "asset": { "name": "Win Asset" }
    })));
    let JmsDeepLinkParse::Target(rdp_target) = rdp else {
        panic!("rdp endpoint");
    };
    assert_eq!(rdp_target.port, 33890);
    let rdp_host = build_jms_deep_link_ephemeral_host(&rdp_target, "ep-rdp", 2);
    assert_eq!(
        rdp_host.protocol,
        Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp))
    );
    assert_eq!(rdp_host.os, "windows");
    assert_eq!(rdp_host.port, Some(33890));
    assert!(rdp_host
        .rdp_config
        .as_ref()
        .unwrap()
        .extras
        .get("password")
        .is_none());

    let raw = "full address:s:razor.example.com:33890\r\nusername:s:alice|550e8400-e29b-41d4-a716-446655440000\r\nloadbalanceinfo:s:tsv://MS Terminal Services Plugin.1.Desktop\r\ndesktopwidth:i:1920\r\ndesktopheight:i:1080\r\nredirectclipboard:i:1\r\naudiomode:i:0\r\n";
    let embedded = parse_jms_deep_link_result(&encode_jms(&serde_json::json!({
        "protocol": "rdp",
        "name": "admin@windows-host",
        "token": { "id": "tok-1", "value": "one-time-secret" },
        "file": { "name": "admin@windows-host.rdp", "content": raw }
    })));
    let JmsDeepLinkParse::Target(embedded_target) = embedded else {
        panic!("embedded rdp");
    };
    assert_eq!(embedded_target.hostname, "razor.example.com");
    assert_eq!(embedded_target.port, 33890);
    assert_eq!(
        embedded_target.username,
        "alice|550e8400-e29b-41d4-a716-446655440000"
    );
    assert_eq!(embedded_target.raw_rdp_file_content.as_deref(), Some(raw));
    assert_eq!(
        embedded_target.raw_rdp_file_name.as_deref(),
        Some("admin@windows-host.rdp")
    );
    assert_eq!(
        embedded_target
            .rdp_config
            .as_ref()
            .unwrap()
            .load_balance_info
            .as_deref(),
        Some("tsv://MS Terminal Services Plugin.1.Desktop")
    );
    assert_eq!(
        embedded_target.rdp_config.as_ref().unwrap().audio_enabled,
        Some(true)
    );
    let embedded_host = build_jms_deep_link_ephemeral_host(&embedded_target, "ephemeral-rdp", 789);
    assert_eq!(embedded_host.password.as_deref(), Some("one-time-secret"));
    assert!(embedded_host
        .rdp_config
        .unwrap()
        .extras
        .get("password")
        .is_none());

    let prompt = parse_jms_deep_link_result(&encode_jms(&serde_json::json!({
        "protocol": "rdp",
        "name": "win-prompt",
        "file": { "name": "win-prompt.rdp", "content": "full address:s:10.0.0.10:3389\r\nusername:s:alice|uuid" }
    })));
    let JmsDeepLinkParse::Target(prompt_target) = prompt else {
        panic!("tokenless rdp");
    };
    assert_eq!(prompt_target.password, "");
    let prompt_host = build_jms_deep_link_ephemeral_host(&prompt_target, "ephemeral-rdp-2", 1);
    assert!(prompt_host.password.is_none());
    assert!(prompt_host.auth_method.is_none());

    let links = collect_scheme_deep_links([
        "netcatty",
        "ssh://alice@example.com",
        "--flag",
        "telnet://example.com",
        "JMS://AAAA",
    ]);
    assert_eq!(
        links,
        vec![
            "ssh://alice@example.com".to_string(),
            "telnet://example.com".to_string(),
            "JMS://AAAA".to_string(),
        ]
    );
}

#[test]
fn vault01_telnet_deep_link_and_quick_connect_identity_compatibility() {
    let parsed = parse_telnet_deep_link("telnet://admin:secret@switch.local:2323").unwrap();
    assert_eq!(parsed.hostname, "switch.local");
    assert_eq!(parsed.port, 2323);
    assert_eq!(parsed.username.as_deref(), Some("admin"));
    assert_eq!(parsed.password.as_deref(), Some("secret"));

    let default_port = parse_telnet_deep_link("TELNET://router.lan").unwrap();
    assert_eq!(default_port.port, 23);
    assert_eq!(default_port.username, None);
    assert!(parse_telnet_deep_link("telnet://router.lan:0").is_none());
    assert!(parse_telnet_deep_link("ssh://router.lan").is_none());

    assert!(should_handle_telnet_deep_link("telnet://router.lan", true));
    assert!(!should_handle_telnet_deep_link(
        "telnet://router.lan",
        false
    ));

    let host = build_telnet_deep_link_ephemeral_host(&parsed, "ep-telnet-1", 42);
    assert_eq!(
        host.protocol,
        Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet))
    );
    assert_eq!(host.telnet_port, Some(2323));
    assert_eq!(host.telnet_username.as_deref(), Some("admin"));
    assert!(host_is_ephemeral(&host));

    // Quick Connect JumpServer identity compatibility
    assert!(is_quick_connect_identity_compatible("root", false, None));
    assert!(is_quick_connect_identity_compatible(
        "",
        true,
        Some("alice@asset@bastion")
    ));
    assert!(is_quick_connect_identity_compatible(
        "alice@asset@bastion",
        true,
        Some("alice@asset@bastion")
    ));
    assert!(!is_quick_connect_identity_compatible(
        "root",
        true,
        Some("alice@asset@bastion")
    ));
}

#[test]
fn deep_link_malformed_escapes_preserve_the_whole_login_component_for_both_protocols() {
    for (credentials, username, password) in [
        ("op%73%ZZ:pa%20%FF", "op%73%ZZ", "pa%20%FF"),
        ("op%73%:abc%40", "op%73%", "abc@"),
        ("op%73:p%40ss%2", "ops", "p%40ss%2"),
        ("%20%E7%8C%AB%20:a%2Fb%20c", "猫", "a/b c"),
    ] {
        let ssh = parse_ssh_deep_link(&format!("ssh://{credentials}@box")).unwrap();
        let telnet = parse_telnet_deep_link(&format!("telnet://{credentials}@box")).unwrap();
        assert_eq!(ssh.username.as_deref(), Some(username));
        assert_eq!(telnet.username.as_deref(), Some(username));
        let ssh = build_ssh_deep_link_ephemeral_host(&ssh, "ssh", 1);
        let telnet = build_telnet_deep_link_ephemeral_host(&telnet, "telnet", 1);
        assert_eq!(ssh.password.as_deref(), Some(password));
        assert_eq!(telnet.telnet_password.as_deref(), Some(password));
        assert_eq!(ssh.save_password, Some(false));
        assert_eq!(telnet.save_password, Some(false));
    }
}

#[test]
fn deep_link_malformed_username_does_not_select_a_partially_decoded_vault_login() {
    let ssh = parse_ssh_deep_link("ssh://op%73%ZZ@box").unwrap();
    let telnet = parse_telnet_deep_link("telnet://op%73%ZZ@box").unwrap();
    let saved = ["ops%ZZ", "op%73%ZZ"].map(|username| Host {
        hostname: "box".into(),
        username: username.into(),
        telnet_enabled: Some(true),
        ..Host::default()
    });
    assert_eq!(find_ssh_deep_link_host(&saved, &ssh), Some(&saved[1]));
    let matched = telnet::unique_match(saved, &[], &telnet).unwrap();
    assert_eq!(matched.username, "op%73%ZZ");
}

#[test]
fn deep_link_unmatched_connection_uses_protocol_specific_draft_defaults() {
    let ssh = parse_ssh_deep_link("ssh://admin@box:2222").unwrap();
    let open = build_ssh_deep_link_open_host(&[], &ssh, "ssh", 1);
    assert_eq!(open.mosh_enabled, Some(false));
    assert_eq!(open.et_enabled, Some(false));
    for (url, label) in [
        ("telnet://admin@box:2323", "admin@box"),
        ("telnet://box:2323", "box"),
        ("telnet://%20%E7%8C%AB%20@[::1]:2323", "猫@::1"),
    ] {
        let target = parse_telnet_deep_link(url).unwrap();
        let draft = build_telnet_deep_link_ephemeral_host(&target, "t", 1);
        assert_eq!(draft.label, label);
        assert_eq!(draft.group.as_deref(), Some(""));
        assert_eq!(draft.port, Some(2323));
        assert_eq!(draft.telnet_port, Some(2323));
        assert!(host_is_ephemeral(&draft));
    }
}

#[test]
fn ssh_loopback_deep_link_legacy_policy_is_scoped_and_respects_saved_choices() {
    for (hostname, expected) in [
        ("127.0.0.1", Some(true)),
        ("LOCALHOST", Some(true)),
        ("[::1]", Some(true)),
        ("example.com", None),
        ("127.0.0.1.example.com", None),
        ("127.0.0.2", None),
    ] {
        let target = parse_ssh_deep_link(&format!("ssh://root@{hostname}:60609")).unwrap();
        let password_target =
            parse_ssh_deep_link(&format!("ssh://root:once@{hostname}:60609")).unwrap();
        let draft = build_ssh_deep_link_host_draft(&target, "draft", 123);
        assert_eq!(draft.legacy_algorithms, expected, "{hostname}");
        for plan in [
            plan_ssh_deep_link(&target, None, None, "draft", 123),
            plan_ssh_deep_link(&password_target, None, None, "ephemeral", 123),
        ] {
            let host = match plan {
                SshDeepLinkPlan::OpenDraft(host) | SshDeepLinkPlan::ConnectEphemeral(host) => host,
                other => panic!("unexpected plan {other:?}"),
            };
            assert_eq!(host.legacy_algorithms, expected, "{hostname}");
        }
        for explicit in [None, Some(false), Some(true)] {
            let mut saved = host("saved", &target.hostname, "root", Some(60609));
            saved.legacy_algorithms = explicit;
            assert_eq!(
                build_ssh_deep_link_connection_host(&saved).legacy_algorithms,
                explicit.or(expected)
            );
            for plan in [
                plan_ssh_deep_link(&target, Some(&saved), Some(&saved), "new", 123),
                plan_ssh_deep_link(&password_target, Some(&saved), Some(&saved), "new", 123),
            ] {
                let h = match plan {
                    SshDeepLinkPlan::ConnectSaved(host)
                    | SshDeepLinkPlan::ConnectEphemeral(host) => host,
                    other => panic!("unexpected plan {other:?}"),
                };
                assert_eq!(h.legacy_algorithms, explicit.or(expected), "{hostname}");
            }
            assert_eq!(saved.legacy_algorithms, explicit);
        }
    }
}

#[test]
fn ssh_loopback_deep_link_does_not_override_inherited_legacy_opt_out() {
    let target = parse_ssh_deep_link("ssh://root@localhost:60609").unwrap();
    let password_target = parse_ssh_deep_link("ssh://root:once@localhost:60609").unwrap();
    let mut saved = host("saved", "localhost", "root", Some(60609));
    saved.group = Some("bastion".into());
    let groups = [crate::models::GroupConfig {
        path: "bastion".into(),
        legacy_algorithms: Some(false),
        ..Default::default()
    }];
    let effective = crate::host_tree::resolve_effective_host(&saved, &groups, None).host;
    assert_eq!(effective.legacy_algorithms, Some(false));
    match plan_ssh_deep_link(&target, Some(&effective), Some(&saved), "new", 123) {
        SshDeepLinkPlan::ConnectSaved(host) => {
            assert_eq!(host.legacy_algorithms, None);
            assert_eq!(host.group, saved.group);
            let resolved = crate::host_tree::resolve_effective_host(&host, &groups, None).host;
            assert_eq!(resolved.legacy_algorithms, Some(false));
        }
        other => panic!("unexpected plan {other:?}"),
    }
    match plan_ssh_deep_link(&password_target, Some(&effective), Some(&saved), "new", 123) {
        SshDeepLinkPlan::ConnectEphemeral(host) => assert_eq!(host.legacy_algorithms, Some(false)),
        other => panic!("unexpected plan {other:?}"),
    }
}

#[test]
fn jms_deep_link_embedded_remote_app_rdp_preserves_remote_app_config_on_ephemeral_host() {
    let raw = concat!(
        "full address:s:razor.example.com:33890\r\n",
        "username:s:alice|550e8400-e29b-41d4-a716-446655440000\r\n",
        "remoteapplicationmode:i:1\r\n",
        "remoteapplicationprogram:s:||dbeaver\r\n",
        "remoteapplicationcmdline:s:eyJhcHAiOiJkYmVhdmVyIn0=\r\n",
        "remoteapplicationname:s:DBeaver\r\n",
        "remoteapplicationfile:s:C:\\Apps\\dbeaver.exe\r\n",
        "remoteapplicationicon:s:C:\\Apps\\dbeaver.ico\r\n",
        "remoteapplicationexpandcmdline:i:1\r\n",
        "remoteapplicationexpandworkingdir:i:0\r\n",
        "disableremoteappcapscheck:i:1\r\n",
    );
    let parsed = parse_jms_deep_link_result(&encode_jms(&serde_json::json!({
        "protocol": "rdp",
        "name": "dbeaver@app-host",
        "token": { "id": "tok-app", "value": "one-time-app-secret" },
        "file": { "name": "dbeaver.rdp", "content": raw }
    })));
    let JmsDeepLinkParse::Target(target) = parsed else {
        panic!("expected embedded RemoteApp RDP target");
    };
    let host = build_jms_deep_link_ephemeral_host(&target, "ephemeral-remoteapp", 999);
    let rdp = host.rdp_config.as_ref().expect("rdp_config");
    assert_eq!(rdp.remote_application_mode, Some(true));
    assert_eq!(rdp.remote_application_program.as_deref(), Some("||dbeaver"));
    assert_eq!(
        rdp.remote_application_cmdline.as_deref(),
        Some("eyJhcHAiOiJkYmVhdmVyIn0=")
    );
    assert_eq!(rdp.remote_application_name.as_deref(), Some("DBeaver"));
    assert_eq!(
        rdp.remote_application_file.as_deref(),
        Some(r"C:\Apps\dbeaver.exe")
    );
    assert_eq!(
        rdp.remote_application_icon.as_deref(),
        Some(r"C:\Apps\dbeaver.ico")
    );
    assert_eq!(rdp.remote_application_expand_cmdline, Some(true));
    assert_eq!(rdp.remote_application_expand_working_dir, Some(false));
    assert_eq!(rdp.disable_remote_app_caps_check, Some(true));
}
