use super::*;
use serde_json::json;

fn host(id: &str, fields: Value) -> Value {
    let mut row = json!({"id":id,"hostname":"example.invalid","label":id});
    row.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    row
}

#[test]
fn missing_global_accepts_explicit_direct_and_inherited_inline_only() {
    let mut data = SyncPayload::default();
    let report = transfer(
        &mut data,
        vec![
            host("blocked", json!({})),
            host("direct", json!({"directProxy":true})),
            host("child", json!({"group":"Fleet/Sub"})),
            host(
                "bad",
                json!({"proxyConfig":{"type":"http","host":"proxy","port":0}}),
            ),
            host(
                "secret",
                json!({"proxyConfig":{"type":"http","host":"proxy","port":8080,"password":"excluded"}}),
            ),
        ],
        vec![json!({"path":"Fleet","proxyConfig":{"type":"http","host":"proxy","port":8080}})],
        vec![],
        vec![],
        Some("missing"),
    );
    assert_eq!(report.skipped_hosts, 3);
    assert_eq!(data.hosts[0].id, "direct");
    assert_eq!(data.hosts[1].id, "child");
    let resolved =
        crate::host_tree::resolve_effective_host(&data.hosts[1], &data.group_configs, None);
    assert!(
        matches!(resolved.effective_proxy,Some(crate::models::ProxySelection::Inline(p)) if p.port==8080)
    );
}

#[test]
fn cyclic_group_jump_and_ambiguous_ids_remove_dependents_only() {
    let mut data = SyncPayload::default();
    let report = transfer(
        &mut data,
        vec![
            host("a", json!({"group":"A/B/C"})),
            host("b", json!({"hostChain":{"hostIds":["a"]}})),
            host("repeated", json!({})),
            host("repeated", json!({"identityId":"secret"})),
            host("dependent", json!({"hostChain":{"hostIds":["repeated"]}})),
            host("duplicate-group", json!({"group":"X/child"})),
            host("sibling", json!({"group":"AB"})),
        ],
        vec![
            json!({"path":"A","hostChain":{"hostIds":["b"]}}),
            json!({"path":"A/B"}),
            json!({"path":"X"}),
            json!({"path":"X","username":"other"}),
        ],
        vec!["AB".into(), "A/B".into(), "X".into()],
        vec![],
        None,
    );
    assert_eq!(report.skipped_hosts, 6);
    assert_eq!(report.skipped_group_configs, 4);
    assert_eq!(data.custom_groups, ["AB"]);
    assert_eq!(data.hosts[0].id, "sibling");
}

#[test]
fn duplicate_or_opaque_proxy_never_supplies_a_route() {
    let mut data = SyncPayload::default();
    let row = json!({"id":"p","createdAt":1,"label":"P","config":{"type":"http","host":"proxy","port":80}});
    let mut extra = row.clone();
    extra["id"] = json!("q");
    extra["credential"] = json!("excluded");
    let mut command = row.clone();
    command["id"] = json!("r");
    command["config"]["command"] = json!("excluded");
    let report = transfer(
        &mut data,
        vec![
            host("a", json!({"proxyProfileId":"p"})),
            host("b", json!({"group":"via"})),
        ],
        vec![json!({"path":"via","proxyProfileId":"q"})],
        vec![],
        vec![row.clone(), row, extra, command],
        None,
    );
    assert_eq!(report.skipped_proxies, 4);
    assert_eq!(report.skipped_hosts, 2);
    assert!(data.hosts.is_empty());
    assert!(data.group_configs.is_empty());
}

#[test]
fn serial_baud_uses_sync_reader_and_never_supplies_an_ssh_hop() {
    let mut data = SyncPayload::default();
    let report = transfer(
        &mut data,
        vec![
            host(
                "legacy",
                json!({"protocol":"serial","hostname":"/dev/ttyS0","port":9600}),
            ),
            host(
                "pipe",
                json!({"protocol":"serial","hostname":r"\\.\pipe\VM console","port":230400}),
            ),
            host(
                "mismatch",
                json!({"protocol":"serial","hostname":"COM1","serialConfig":{"path":"COM2","baudRate":9600}}),
            ),
            host(
                "extra",
                json!({"protocol":"serial","hostname":"COM2","serialConfig":{"path":"COM2","baudRate":9600,"token":"secret"}}),
            ),
            host(
                "zero",
                json!({"protocol":"serial","hostname":"COM3","port":0}),
            ),
            host(
                "hop",
                json!({"directProxy":true,"hostChain":{"hostIds":["legacy"]}}),
            ),
        ],
        vec![],
        vec![],
        vec![],
        Some("unavailable"),
    );
    assert_eq!(report.imported_hosts, 2);
    assert_eq!(
        data.hosts[0].serial_config.as_ref().unwrap().baud_rate,
        9600
    );
    assert_eq!(
        data.hosts[1].serial_config.as_ref().unwrap().baud_rate,
        230400
    );
    assert_eq!(
        data.hosts[1].serial_config.as_ref().unwrap().path,
        r"\\.\pipe\VM console"
    );
}

#[test]
fn invalid_or_ambiguous_forwards_cannot_trigger_start_confirmation() {
    let mut data = SyncPayload::default();
    transfer(
        &mut data,
        vec![
            host("ssh", json!({})),
            host(
                "serial",
                json!({"protocol":"serial","hostname":"COM2","port":9600}),
            ),
        ],
        vec![],
        vec![],
        vec![],
        None,
    );
    let rule = |id: &str, other: Value| {
        let mut row = json!({"id":id,"label":"forward","type":"dynamic","bindAddress":"127.0.0.1","localPort":8888,"hostId":"ssh","createdAt":1,"autoStart":true});
        row.as_object_mut()
            .unwrap()
            .extend(other.as_object().unwrap().clone());
        row
    };
    let skipped = forwards::transfer(
        &mut data,
        vec![
            rule("duplicate", json!({})),
            rule("duplicate", json!({"localPort":8889})),
            rule("no-target", json!({"type":"remote"})),
            rule("missing", json!({"hostId":"missing"})),
            rule("serial", json!({"hostId":"serial"})),
            rule("opaque", json!({"secret":"excluded"})),
            rule("zero", json!({"localPort":0})),
            rule("manual", json!({"autoStart":false})),
        ],
        |_| panic!("only the manual rule should remain"),
    );
    assert_eq!(skipped, 7);
    assert_eq!(data.port_forwarding_rules[0].id, "manual");
}

#[test]
fn invalid_icon_does_not_discard_an_otherwise_portable_address() {
    let mut data = SyncPayload::default();
    let report = transfer(
        &mut data,
        vec![
            host("other", json!({"iconMode":"custom","iconId":"other","iconColor":"red"})),
            host("legacy", json!({"iconColorCustom":"#DDeeFF","iconColor":"unknown"})),
            host("invalid-port", json!({"port":"broken","iconMode":[]})),
        ],
        vec![],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, 2);
    assert_eq!(report.skipped_hosts, 1);
    assert_eq!(data.hosts[0].id, "other");
    assert!(data.hosts[0].icon_mode.is_none() && data.hosts[0].icon_color.is_none());
    assert_eq!(data.hosts[1].icon_color_custom.as_deref(), Some("#DDeeFF"));
    assert_eq!(data.hosts[1].icon_color_mode, Some(crate::models::HostIconColorMode::Manual));
}

#[test]
fn totp_field_requires_encrypted_or_cleared_uri_and_host_scope() {
    let mut data = SyncPayload::default();
    let report = transfer(
        &mut data,
        vec![
            host("enc", json!({"totp":{"uri":"enc:v1:YWJj","autoSubmit":true}})),
            host("plain", json!({"totp":{"uri":"otpauth://totp/Lab:ops?secret=ABC"}})),
        ],
        vec![json!({"path":"Bad","totp":{"uri":"enc:v1:YWJj"}})],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, 1);
    assert_eq!(report.skipped_hosts, 1);
    assert_eq!(report.skipped_group_configs, 1);
    assert_eq!(data.hosts[0].id, "enc");
    assert_eq!(data.hosts[0].totp.as_ref().unwrap().uri, "enc:v1:YWJj");
}

#[test]
fn local_file_references_only_cross_same_profile_import() {
    let row = host("ref", json!({"authMethod":"key","identityFileId":"ref-key","identityFilePaths":["~/.ssh/fixture key"]}));
    let mut data = SyncPayload::default();
    assert_eq!(transfer(&mut data, vec![row.clone()], vec![], vec![], vec![], None).skipped_hosts, 1);
    assert_eq!(transfer_same_profile(&mut data, vec![row], vec![], vec![], vec![], None).imported_hosts, 1);
    assert_eq!(data.hosts[0].identity_file_paths.as_ref().unwrap(), &["~/.ssh/fixture key"]);
    let bad = host("bad", json!({"identityFilePaths":["fixture\ninvalid"]}));
    assert_eq!(transfer_same_profile(&mut data, vec![bad], vec![], vec![], vec![], None).skipped_hosts, 1);
}

#[test]
fn keyword_highlight_fields_import_for_hosts_only() {
    let rules = json!([
        {"id":"r1","label":"Error","patterns":["ERROR"],"color":"#ff5555","enabled":true}
    ]);
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(
        &mut data,
        vec![
            host("disabled", json!({"keywordHighlightEnabled": false})),
            host(
                "enabled",
                json!({
                    "keywordHighlightEnabled": true,
                    "keywordHighlightRules": rules
                }),
            ),
        ],
        vec![
            json!({"path": "GroupEnabled", "keywordHighlightEnabled": true}),
            json!({"path": "GroupRules", "keywordHighlightRules": rules}),
        ],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, 2);
    assert_eq!(report.skipped_hosts, 0);
    assert_eq!(report.skipped_group_configs, 2);
    assert!(data.group_configs.is_empty());
    assert_eq!(data.hosts[0].id, "disabled");
    assert_eq!(
        data.hosts[0].extras.get("keywordHighlightEnabled"),
        Some(&json!(false))
    );
    assert_eq!(data.hosts[1].id, "enabled");
    assert_eq!(
        data.hosts[1].extras.get("keywordHighlightEnabled"),
        Some(&json!(true))
    );
    assert_eq!(
        data.hosts[1].extras.get("keywordHighlightRules"),
        Some(&rules)
    );
}

#[test]
fn sftp_sudo_imports_boolean_values_for_hosts_only() {
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(
        &mut data,
        vec![
            host("enabled", json!({"sftpSudo": true})),
            host("disabled", json!({"sftpSudo": false})),
            host("invalid", json!({"sftpSudo": "true"})),
        ],
        vec![json!({"path": "GroupSudo", "sftpSudo": true})],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, 2);
    assert_eq!(report.skipped_hosts, 1);
    assert_eq!(report.skipped_group_configs, 1);
    assert!(data.group_configs.is_empty());
    assert_eq!(data.hosts[0].id, "enabled");
    assert_eq!(data.hosts[0].sftp_sudo, Some(true));
    assert_eq!(data.hosts[1].id, "disabled");
    assert_eq!(data.hosts[1].sftp_sudo, Some(false));
}
