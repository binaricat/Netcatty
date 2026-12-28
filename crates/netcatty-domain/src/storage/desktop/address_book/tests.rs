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

fn saved_local(id: &str, fields: Value) -> Value {
    let mut row = json!({"id":id,"label":"QA Saved Local CMD","protocol":"local",
        "hostname":"localhost","username":"","tags":["local"],"os":"windows",
        "group":"QA Local Group","createdAt":1,"authPolicyVersion":1,
        "osOverride":"windows","distro":"","order":3000});
    row.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    row
}

#[test]
fn saved_local_shell_is_same_profile_only_and_preserves_interactive_target() {
    let default = saved_local("local-default", json!({}));
    let cmd = saved_local(
        "local-cmd",
        json!({
            "localShell":"cmd","localShellName":"CMD","localShellIcon":"cmd",
            "localStartDir":"C:\\QA Folder","localShellArgs":[]
        }),
    );
    let powershell = saved_local(
        "local-ps",
        json!({
            "localShell":"powershell","localShellName":"Windows PowerShell",
            "localShellIcon":"powershell","localShellArgs":["-NoLogo"]
        }),
    );
    let mut data = SyncPayload::default();
    assert_eq!(
        transfer(
            &mut data,
            vec![default.clone(), cmd.clone(), powershell.clone()],
            vec![],
            vec![],
            vec![],
            None
        )
        .skipped_hosts,
        3
    );
    assert!(local_shell(&cmd, "windows"));
    assert!(local_shell(&powershell, "windows"));
    assert!(!local_shell(&cmd, "linux"));
    let mut rows = vec![host("ssh-control", json!({"protocol":"ssh"})), default];
    if cfg!(windows) {
        rows.extend([cmd, powershell]);
    }
    let report = transfer_same_profile(
        &mut data,
        rows,
        vec![],
        vec!["QA Local Group".into()],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, if cfg!(windows) { 4 } else { 2 });
    assert_eq!(report.skipped_hosts, 0);
    assert_eq!(data.custom_groups, ["QA Local Group"]);
    assert_eq!(data.hosts[1].protocol.as_ref().unwrap().as_str(), "local");
    assert_eq!(data.hosts[1].group.as_deref(), Some("QA Local Group"));
    assert!(data.hosts[1].local_shell.is_none());
    assert!(data.hosts[1].startup_command.is_none());
    if cfg!(windows) {
        assert_eq!(data.hosts[2].local_shell.as_deref(), Some("cmd"));
        assert_eq!(data.hosts[2].local_shell_name.as_deref(), Some("CMD"));
        assert_eq!(data.hosts[2].local_shell_icon.as_deref(), Some("cmd"));
        assert_eq!(
            data.hosts[2].local_start_dir.as_deref(),
            Some("C:\\QA Folder")
        );
        assert_eq!(
            data.hosts[3].local_shell_args.as_ref().unwrap(),
            &["-NoLogo"]
        );
    }
}

#[test]
fn local_shell_rejects_nonlocal_targets_commands_routes_and_unsafe_paths() {
    let fields = [
        json!({"hostname":"other.example.invalid"}),
        json!({"username":"other"}),
        json!({"localShell":"C:\\QA\\program.exe"}),
        json!({"localShell":"cmd","localShellArgs":["/C","qa"]}),
        json!({"localShell":"powershell","localShellArgs":["-Command","qa"]}),
        json!({"localShellArgs":["-c","qa"]}),
        json!({"startupCommand":"qa"}),
        json!({"localStartDir":"\\\\server\\share"}),
        json!({"localStartDir":"C:\\QA\\..\\other"}),
        json!({"localStartDir":"C:relative"}),
        json!({"localStartDir":"C:\\QA\\.. \\other"}),
        json!({"localStartDir":"C:\\test:stream"}),
        json!({"authPolicyVersion":2}),
        json!({"osOverride":"linux"}),
        json!({"distro":"unreviewed"}),
        json!({"identityId":"ssh-key"}),
        json!({"hostChain":{"hostIds":["ssh"]}}),
    ];
    let mut rows: Vec<_> = fields
        .into_iter()
        .enumerate()
        .map(|(i, fields)| saved_local(&format!("invalid-{i}"), fields))
        .collect();
    rows.push(host(
        "foreign",
        json!({"protocol":"ssh","localShell":"cmd"}),
    ));
    let expected = rows.len();
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(
        &mut data,
        rows,
        vec![json!({"path":"InvalidLocal","protocol":"local"})],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.skipped_hosts, expected);
    assert_eq!(report.skipped_group_configs, 1);
}

#[test]
fn local_shell_cannot_be_used_as_a_network_jump_or_forward_target() {
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(
        &mut data,
        vec![
            saved_local("local", json!({})),
            host("jump", json!({"hostChain":{"hostIds":["local"]}})),
            host("control", json!({"protocol":"ssh"})),
        ],
        vec![json!({"path":"BadRoute","hostChain":{"hostIds":["local"]}})],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, 2);
    assert_eq!(report.skipped_hosts, 1);
    assert_eq!(report.skipped_group_configs, 1);
    let skipped = forwards::transfer(
        &mut data,
        vec![
            json!({"id":"local-forward","label":"local","type":"dynamic","bindAddress":"127.0.0.1","localPort":8888,
            "hostId":"local","createdAt":1,"autoStart":true}),
        ],
        |_| panic!("unrepresentable local forwarding target must not request startup"),
    );
    assert_eq!(skipped, 1);
    assert!(data.port_forwarding_rules.is_empty());
}

#[test]
fn linux_factory_auto_os_and_stock_login_shell_are_valid_without_cross_os_relaxation() {
    let linux = saved_local("linux-default", json!({
        "os":"linux","osOverride":"auto"
    }));
    let shell = saved_local("linux-sh", json!({
        "os":"linux","osOverride":"auto","localShell":"sh",
        "localShellArgs":["-l"],"localShellName":"sh","localShellIcon":"terminal"
    }));
    assert!(local_shell(&linux, "linux"));
    assert!(local_shell(&shell, "linux"));
    assert!(!local_shell(&shell, "windows"));
    for os in ["windows", "macos"] {
        assert!(!local_shell(&saved_local("bad", json!({"os":os,"osOverride":"auto"})), os));
    }

    let mut data = SyncPayload::default();
    let rows = if cfg!(target_os = "linux") { vec![linux, shell] } else { vec![linux] };
    let expected = rows.len();
    let report = transfer_same_profile(&mut data, rows, vec![], vec![], vec![], None);
    assert_eq!(report.imported_hosts, expected);
    assert_eq!(report.skipped_hosts, 0);
    assert_eq!(data.hosts[0].os_override.as_deref(), Some("auto"));
    if cfg!(target_os = "linux") {
        assert_eq!(data.hosts[1].local_shell.as_deref(), Some("sh"));
        assert_eq!(data.hosts[1].local_shell_args.as_ref().unwrap(), &["-l"]);
    }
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

#[test]
fn same_profile_business_settings_are_not_external_backup_permissions() {
    let fields = json!({
        "protocol":"ssh", "group":"Fleet", "sftpSudo":true,
        "protocols":[{"protocol":"telnet","enabled":true,"port":2323,"theme":"night"}],
        "startupCommand":"echo fixture","startupCommandRunMode":"paste",
        "loginScriptId":"login","connectScriptIds":["login","after"],
        "environmentVariables":[{"name":"LANG","value":"C"}],
        "agentForwarding":true,"x11Forwarding":true,
        "outputTriggers":[{"id":"trigger","pattern":"ready","scriptId":"after"}]
    });
    let group = json!({"path":"Fleet","startupCommand":"echo group","loginScriptId":"login",
        "legacyAlgorithms":true,"agentForwarding":true,"theme":"dark"});
    let mut row = host("app", fields.clone());
    row["autoOpenSftpPanel"] = json!(true);
    row["ephemeral"] = json!(false);
    row["backedBySavedHost"] = json!(true);
    row["singleChannelSsh"] = json!(true);
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(
        &mut data,
        vec![row],
        vec![group.clone()],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, 1);
    let saved = serde_json::to_value(&data.hosts[0]).unwrap();
    for (name, expected) in fields.as_object().unwrap() {
        assert_eq!(&saved[name], expected, "{name}");
    }
    for name in [
        "ephemeral",
        "autoOpenSftpPanel",
        "backedBySavedHost",
        "singleChannelSsh",
    ] {
        assert!(saved.get(name).is_none());
    }
    assert_eq!(serde_json::to_value(&data.group_configs[0]).unwrap(), group);
    let report = transfer(
        &mut data,
        vec![
            host("sudo", json!({"sftpSudo":true})),
            host("command", json!({"startupCommand":"echo fixture"})),
        ],
        vec![group],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.skipped_hosts, 2);
    assert_eq!(report.skipped_group_configs, 1);
}

#[test]
fn same_profile_does_not_admit_opaque_execution_or_redirect_routes() {
    let mut data = SyncPayload::default();
    let rows = [
        json!({"futureCommand":"unknown"}),
        json!({"protocol":"plugin:other"}),
        json!({"protocols":[{"protocol":"telnet","port":23,"enabled":true,"command":"unknown"}]}),
        json!({"proxyConfig":{"type":"http","host":"proxy","port":80,"command":"unknown"}}),
        json!({"proxyProfileId":"missing"}),
        json!({"hostChain":{"hostIds":["missing"]}}),
        json!({"rdpConfig":{"password":"plain"}}),
    ];
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(i, v)| host(&i.to_string(), v))
        .collect();
    let report = transfer_same_profile(&mut data, rows, vec![], vec![], vec![], None);
    assert_eq!(report.imported_hosts, 0);
}

#[test]
fn disabled_orphan_exception_requires_same_profile_and_both_flags_off() {
    let mut data = SyncPayload::default();
    transfer_same_profile(
        &mut data,
        vec![saved_local("shell", json!({}))],
        vec![],
        vec![],
        vec![],
        None,
    );
    assert_eq!(data.hosts.len(), 1);
    let rule = json!({
        "id":"db","label":"db","type":"local","localPort":15432,"bindAddress":"127.0.0.1",
        "remoteHost":"db.invalid","remotePort":5432,"hostId":"deleted","createdAt":1,
        "autoStart":false,"autoReconnect":false
    });
    let never = |_: usize| -> bool { panic!("missing host must not prompt for startup") };
    assert_eq!(forwards::transfer(&mut data, vec![rule.clone()], never), 1);
    for id in ["", "shell"] {
        let mut row = rule.clone();
        row["hostId"] = json!(id);
        assert_eq!(forwards::transfer_same_profile(&mut data, vec![row], never), 1);
    }
    for field in ["autoStart", "autoReconnect"] {
        for value in [json!(true), Value::Null] {
            let mut row = rule.clone();
            row[field] = value;
            assert_eq!(forwards::transfer_same_profile(&mut data, vec![row], never), 1);
            assert!(data.port_forwarding_rules.is_empty());
        }
    }
}

#[test]
fn electron_dynamic_sentinels_are_not_fixed_destinations_or_host_fallbacks() {
    let mut data = SyncPayload::default();
    transfer_same_profile(
        &mut data,
        vec![host("ssh", json!({}))],
        vec![],
        vec![],
        vec![],
        None,
    );
    let rule = |kind: &str, id: &str| {
        json!({
            "id":kind,"label":kind,"type":kind,"localPort":18181,"bindAddress":"127.0.0.1",
            "remoteHost":"","hostId":id,"createdAt":1,"autoStart":true,"autoReconnect":true,
            "status":"active","error":"old"
        })
    };
    let dynamic = rule("dynamic", "ssh");
    assert_eq!(
        forwards::transfer(&mut data, vec![dynamic.clone()], |_| panic!()),
        1
    );
    let skipped = forwards::transfer_same_profile(
        &mut data,
        vec![dynamic, rule("local", "ssh"), rule("remote", "ssh")],
        |_| panic!(),
    );
    assert_eq!(skipped, 2);
    let saved = &data.port_forwarding_rules[0];
    assert_eq!(saved.remote_host, None);
    assert_eq!(saved.auto_start, Some(false));
    assert_eq!(saved.auto_reconnect, Some(true));
    assert_eq!(saved.status, crate::models::PortForwardStatus::Inactive);
    assert!(saved.error.is_none());
    let dangling = rule("dynamic", "missing");
    assert_eq!(
        forwards::transfer_same_profile(&mut data, vec![dangling], |_| panic!()),
        1
    );
    assert!(data.port_forwarding_rules.is_empty());
}

#[test]
fn external_backup_still_rejects_enabled_sftp_sudo_and_shell_integration() {
    let mut data = SyncPayload::default();
    let report = transfer(
        &mut data,
        vec![
            host("sudo", json!({"sftpSudo": true})),
            host("sudo-off", json!({"sftpSudo": false})),
            host("editor", json!({"externalEditorShellIntegration": true})),
            host("editor-off", json!({"externalEditorShellIntegration": false})),
            host("bad", json!({"sftpSudo": "true"})),
        ],
        vec![],
        vec![],
        vec![],
        None,
    );
    assert_eq!(report.imported_hosts, 2);
    assert_eq!(report.skipped_hosts, 3);
    assert_eq!(report.skipped_group_configs, 0);
    assert_eq!(data.hosts[0].id, "sudo-off");
    assert_eq!(data.hosts[0].sftp_sudo, Some(false));
    assert_eq!(data.hosts[1].id, "editor-off");
    assert_eq!(data.hosts[1].external_editor_shell_integration, Some(false));
}

#[test]
fn keyword_highlight_fields_require_boolean_and_array_types() {
    let rules = json!([
        {"id":"r1","label":"Error","patterns":["ERROR"],"color":"#ff5555","enabled":true}
    ]);
    for same_profile in [false, true] {
        let mut data = SyncPayload::default();
        let rows = vec![
            host(
                "valid",
                json!({"keywordHighlightEnabled": true, "keywordHighlightRules": rules}),
            ),
            host("bad-enabled", json!({"keywordHighlightEnabled": "true"})),
            host("bad-rules", json!({"keywordHighlightRules": {"id": "r1"}})),
        ];
        let report = if same_profile {
            transfer_same_profile(&mut data, rows, vec![], vec![], vec![], None)
        } else {
            transfer(&mut data, rows, vec![], vec![], vec![], None)
        };
        assert_eq!(report.imported_hosts, 1);
        assert_eq!(report.skipped_hosts, 2);
        assert_eq!(data.hosts[0].id, "valid");
        assert_eq!(
            data.hosts[0].extras.get("keywordHighlightEnabled"),
            Some(&json!(true))
        );
        assert_eq!(
            data.hosts[0].extras.get("keywordHighlightRules"),
            Some(&rules)
        );
    }
}

#[test]
fn electron_1_2_4_full_host_record_imports_on_same_profile() {
    let rules = json!([
        {"id":"rule-1","label":"Error","patterns":["ERROR"],"color":"#ff5555","enabled":true}
    ]);
    let full = serde_json::from_str::<Value>(r##"{
        "id":"full","label":"Full Host","hostname":"full.invalid","port":2222,"username":"ops",
        "identityId":"identity-1","group":"Prod","connectProtocolBehavior":"ask",
        "tags":["linux","prod"],"os":"linux","osOverride":"auto","deviceType":"general",
        "identityFileId":"key-ref","identityFilePaths":["~/.ssh/id_fixture"],
        "protocol":"ssh","sshInputCompatibility":true,
        "password":"enc:v1:YWJj","savePassword":true,"authMethod":"key","authPolicyVersion":1,
        "requiresMfa":true,"totp":{"uri":"enc:v1:YWJj","autoSubmit":true,"promptPattern":"OTP"},
        "useSshAgent":true,"identityAgent":"SSH_AUTH_SOCK","identitiesOnly":true,
        "addKeysToAgent":"yes","useKeychain":true,
        "agentForwarding":true,"x11Forwarding":true,"x11Display":":10",
        "createdAt":1700000000000,"startupCommand":"echo ready","startupCommandRunMode":"paste",
        "loginScriptId":"login","connectScriptIds":["login","after"],
        "outputTriggers":[{"id":"trigger","pattern":"ready","scriptId":"after"}],
        "proxyProfileId":"gw",
        "proxyConfig":{"type":"http","host":"proxy.invalid","port":8080,"username":"proxy-user","password":"enc:v1:YWJj"},
        "directProxy":true,"hostChain":{"hostIds":["jump"]},
        "environmentVariables":[{"name":"LANG","value":"C"}],
        "charset":"UTF-8","moshEnabled":true,"moshServerPath":"/usr/bin/mosh-server","moshPorts":"60000:61000",
        "etEnabled":false,"etPort":2022,
        "theme":"midnight","themeOverride":true,"fontFamily":"JetBrains Mono","fontFamilyOverride":true,
        "fontSize":14.0,"fontSizeOverride":true,"fontWeight":500,"fontWeightOverride":true,
        "distro":"ubuntu","distroMode":"manual","manualDistro":"ubuntu",
        "iconMode":"custom","iconId":"server","iconColorMode":"manual","iconColor":"blue","iconColorCustom":"#336699",
        "protocols":[{"protocol":"telnet","enabled":true,"port":2323,"theme":"night"}],
        "telnetPort":23,"telnetEnabled":false,"telnetIdentityId":"identity-1",
        "telnetUsername":"telnet-ops","telnetPassword":"enc:v1:YWJj",
        "rdpConfig":{"enabled":true,"defaultConnect":false,"port":3398,"domain":"LAB","username":"demo","useHostCredentials":false},
        "vncConfig":{"enabled":true,"defaultConnect":false,"port":5902,"username":"demo","viewOnly":true},
        "sftpSudo":true,"sftpFileProtocol":"auto","sftpEncoding":"utf-8",
        "sftpBookmarks":[{"id":"bm-1","path":"/var/log","label":"Logs"}],
        "sftpFollowTerminalCwd":true,"managedSourceId":"source-1",
        "keywordHighlightRules":[{"id":"rule-1","label":"Error","patterns":["ERROR"],"color":"#ff5555","enabled":true}],
        "keywordHighlightEnabled":true,
        "legacyAlgorithms":true,"skipEcdsaHostKey":true,
        "algorithms":{"kex":["diffie-hellman-group14-sha256"]},
        "keepaliveInterval":30,"keepaliveCountMax":3,"keepaliveOverride":true,
        "sshTcpConnectTimeoutSeconds":10,"sshAuthReadyTimeoutSeconds":20,
        "showLineTimestamps":true,"externalEditorShellIntegration":true,
        "backspaceBehavior":"ctrl-h","disableDynamicTabTitle":true,
        "pinned":true,"lastConnectedAt":1700000001000,
        "notes":"Production host","order":42
    }"##).unwrap();
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(
        &mut data,
        vec![host("jump", json!({})), full],
        vec![],
        vec![],
        vec![json!({
            "id":"gw","label":"Gateway","createdAt":1,
            "config":{"type":"socks5","host":"proxy.invalid","port":1080}
        })],
        None,
    );
    assert_eq!(report.imported_hosts, 2);
    assert_eq!(report.skipped_hosts, 0);
    assert_eq!(report.skipped_group_configs, 0);
    assert_eq!(report.skipped_proxies, 0);
    let imported = &data.hosts[1];
    assert_eq!(imported.id, "full");
    assert_eq!(imported.sftp_sudo, Some(true));
    assert_eq!(imported.external_editor_shell_integration, Some(true));
    assert_eq!(imported.startup_command.as_deref(), Some("echo ready"));
    assert_eq!(imported.environment_variables.as_ref().unwrap().len(), 1);
    assert_eq!(imported.identity_file_paths.as_ref().unwrap(), &["~/.ssh/id_fixture"]);
    assert_eq!(imported.identity_agent.as_deref(), Some("SSH_AUTH_SOCK"));
    assert_eq!(imported.sftp_bookmarks.as_ref().unwrap().len(), 1);
    assert_eq!(
        imported.extras.get("protocols"),
        Some(&json!([
            {"protocol":"telnet","enabled":true,"port":2323,"theme":"night"}
        ]))
    );
    assert_eq!(
        imported.extras.get("keywordHighlightEnabled"),
        Some(&json!(true))
    );
    assert_eq!(
        imported.extras.get("keywordHighlightRules"),
        Some(&rules)
    );
}
