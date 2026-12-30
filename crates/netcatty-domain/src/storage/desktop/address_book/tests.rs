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
fn decimal_port_strings_remain_usable_and_round_trip_until_edited() {
    let mut data = SyncPayload::default();
    let proxy = json!({"type":"http","host":"gateway","port":"3128"});
    let report = transfer_same_profile(&mut data, vec![
        host("a", json!({"port":"02222", "proxyConfig":proxy})),
        host("b", json!({"group":"Fleet", "proxyProfileId":"proxy"})),
    ], vec![json!({"path":"Fleet","port":"2223"})], vec![],
    vec![json!({"id":"proxy","label":"Gateway","createdAt":1,"config":proxy})], None);
    assert_eq!(report.skipped_hosts, 0);
    let rule = json!({"id":"f","label":"DB","type":"local","hostId":"a","createdAt":1,
        "localPort":"1234","bindAddress":"localhost","remoteHost":"db","remotePort":"5432"});
    assert_eq!(forwards::transfer_same_profile(&mut data, vec![rule], |_| panic!()), 0);
    let wire = serde_json::to_value(&data).unwrap();
    assert_eq!(wire["hosts"][0]["port"], "02222");
    assert_eq!(wire["hosts"][0]["proxyConfig"], proxy);
    assert_eq!(wire["proxyProfiles"][0]["config"], proxy);
    assert_eq!(wire["groupConfigs"][0]["port"], "2223");
    assert_eq!(wire["portForwardingRules"][0]["localPort"], "1234");
    assert_eq!(wire["portForwardingRules"][0]["remotePort"], "5432");
    let mut loaded: SyncPayload = serde_json::from_value(wire).unwrap();
    assert!(loaded.hosts.iter().all(|h| h.desktop_execution_error().is_none()));
    assert_eq!(loaded.hosts[0].port, Some(2222));
    assert_eq!(loaded.proxy_profiles[0].config.port, 3128);
    loaded.hosts[0].port = Some(2224);
    assert_eq!(serde_json::to_value(loaded).unwrap()["hosts"][0]["port"], 2224);
}

#[test]
fn unknown_proxy_never_becomes_a_working_http_or_direct_route() {
    let unknown = json!({"type":"future","host":"gateway","port":"8080"});
    let rows = vec![
        host("inline", json!({"proxyConfig":unknown})),
        host("via", json!({"proxyProfileId":"bad"})),
        host("group", json!({"group":"Fleet/Sub"})),
        host("chain", json!({"hostChain":{"hostIds":["group"]}})),
        host("default", json!({})),
        host("direct", json!({"directProxy":true})),
    ];
    let mut data = SyncPayload::default();
    transfer_same_profile(&mut data, rows.clone(), vec![json!({"path":"Fleet","proxyProfileId":"bad"})],
        vec![], vec![json!({"id":"bad","label":"Bad","createdAt":1,"config":unknown})], Some("bad"));
    project_unresolved(&mut data, &rows);
    let wire = serde_json::to_value(&data).unwrap();
    assert_eq!(wire["hosts"][0]["proxyConfig"], unknown);
    assert_eq!(wire["proxyProfiles"][0]["config"], unknown);
    let loaded: SyncPayload = serde_json::from_value(wire).unwrap();
    assert_eq!(loaded.proxy_profiles[0].config.port, 0);
    assert_eq!(loaded.hosts.len(), rows.len());
    for h in &loaded.hosts {
        assert_eq!(h.desktop_execution_error().is_none(), h.id == "direct", "{}", h.id);
    }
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
        assert_eq!(report.imported_hosts, if same_profile { 3 } else { 1 });
        // The legacy switch survives intact. Only the unreadable rule list is lost.
        assert_eq!(report.skipped_hosts, if same_profile { 1 } else { 2 });
        if same_profile {
            assert_eq!(data.hosts[1].extras["keywordHighlightEnabled"], "true");
            assert!(!data.hosts[2].extras.contains_key("keywordHighlightRules"));
        }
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
fn csv_local_shell_reopens_only_in_the_mounted_profile_with_interactive_arguments() {
    let os = std::env::consts::OS;
    let (shell, arg) = if cfg!(windows) { ("pwsh", "-NoLogo") } else { ("bin-bash", "-l") };
    let spec = json!({"os":os,"shell":shell,"shellArgs":[arg],"startupCommand":"echo denied"})
        .to_string().replace('"', "\"\"");
    let csv = format!("Label,Hostname,Protocol,LocalShell,StartupCommand\nLab,localhost,local,\"{spec}\",echo denied\n");
    let parsed = crate::importers::import_csv_with_existing(&csv, &[]).unwrap();
    let mut row = json!(parsed.hosts[0]);
    assert_eq!(row["port"], 22);
    assert_eq!(row["sshInputCompatibility"], false);
    assert!(row["startupCommand"].is_null());
    row["startupCommand"] = json!("echo saved");
    let mut data = SyncPayload::default();
    assert_eq!(transfer(&mut data, vec![row.clone()], vec![], vec![], vec![], None).skipped_hosts, 1);
    let report = transfer_same_profile(&mut data, vec![row.clone()], vec![], vec![], vec![], None);
    assert_eq!(report.imported_hosts, 1);
    assert_eq!(data.hosts[0].local_shell.as_deref(), Some(shell));
    assert_eq!(data.hosts[0].startup_command.as_deref(), Some("echo saved"));
    assert!(!local_shell(&row, if os == "linux" { "windows" } else { "linux" }));
    for (key, value) in [
        ("port", json!(2222)), ("sshInputCompatibility", json!(true)),
        ("startupCommand", json!("echo\0denied")), ("localShellArgs", json!(["-c", "echo denied"])),
        ("localShell", json!("untrusted-bin-bash")), ("password", json!("denied")),
    ] {
        let mut invalid = row.clone();
        invalid[key] = value;
        assert!(!local_shell(&invalid, os), "{key}");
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
        json!({"startupCommand":["not a command string"]}),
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
    row["singleChannelSsh"] = json!(false);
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
    ] {
        assert!(saved.get(name).is_none());
    }
    assert_eq!(saved["singleChannelSsh"], false);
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

fn command_proxy(command: &str) -> Value {
    json!({"type":"command","host":"","port":0,"command":command})
}

#[test]
fn same_profile_imports_command_proxy_hosts_groups_and_profiles() {
    let command = "C:/cloudflared/cloudflared.exe access ssh --hostname %h";
    let leftover = json!({
        "type":"command","host":"","port":0,"command":command,
        "username":"","password":null,"identityId":""
    });
    let profile = json!({
        "id":"cf","createdAt":1,"label":"Cloudflare",
        "config": command_proxy("/opt/homebrew/bin/cloudflared access ssh --hostname %h")
    });
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(
        &mut data,
        vec![
            host("inline", json!({"proxyConfig": command_proxy(command)})),
            host("leftover", json!({"proxyConfig": leftover})),
            host("saved", json!({"proxyProfileId":"cf"})),
        ],
        vec![json!({"path":"Fleet","proxyConfig": command_proxy(command)})],
        vec!["Fleet".into()],
        vec![profile],
        None,
    );
    assert_eq!(report.imported_hosts, 3);
    assert_eq!(report.skipped_hosts, 0);
    assert_eq!(report.skipped_group_configs, 0);
    assert_eq!(report.skipped_proxies, 0);
    assert_eq!(
        data.hosts[0].proxy_config.as_ref().unwrap().command.as_deref(),
        Some(command)
    );
    assert!(data.hosts[0].proxy_config.as_ref().unwrap().extras.is_empty());
    assert_eq!(
        data.hosts[1].proxy_config.as_ref().unwrap().command.as_deref(),
        Some(command)
    );
    assert_eq!(data.hosts[2].proxy_profile_id.as_deref(), Some("cf"));
    assert_eq!(
        data.group_configs[0]
            .proxy_config
            .as_ref()
            .unwrap()
            .command
            .as_deref(),
        Some(command)
    );
    assert_eq!(data.proxy_profiles.len(), 1);
    assert_eq!(
        data.proxy_profiles[0].config.command.as_deref(),
        Some("/opt/homebrew/bin/cloudflared access ssh --hostname %h")
    );
    assert!(data.proxy_profiles[0].config.extras.is_empty());
}

#[test]
fn issue_5063_inline_commands_survive_vault_roundtrip_and_connection_resolution() {
    let commands = [
        "C:/cloudflared/cloudflared.exe access ssh --hostname %h",
        "/opt/homebrew/bin/cloudflared access ssh --hostname %h",
    ];
    let mut data = SyncPayload::default();
    let rows = (0..14).map(|i| {
        let options = match i {
            0..5 => json!({"proxyConfig":command_proxy(commands[i % 2])}),
            5 => json!({"keywordHighlightEnabled":false}),
            _ => json!({}),
        };
        host(&i.to_string(), options)
    }).collect();
    let report = transfer_same_profile(&mut data, rows, vec![], vec![], vec![], None);
    assert_eq!((report.imported_hosts, report.skipped_hosts), (14, 0));
    let mut data: SyncPayload = serde_json::from_value(serde_json::to_value(data).unwrap()).unwrap();
    retain_resolved(&mut data, None);
    assert_eq!(data.hosts.len(), 14);
    for (i, h) in data.hosts[..5].iter().enumerate() {
        let resolved = crate::host_tree::resolve_connection_host(h, &data.group_configs, None, &data.proxy_profiles);
        let config = resolved.proxy_config.unwrap();
        assert_ne!(resolved.direct_proxy, Some(true));
        assert_eq!(config.kind, crate::models::ProxyType::Command);
        assert_eq!((config.host.as_str(), config.port), ("", 0));
        assert_eq!(config.command.as_deref(), Some(commands[i % 2]));
        assert!(!crate::credentials::is_empty_proxy_config_draft(Some(&config)));
    }
}

#[test]
fn repairs_only_metadata_and_keeps_inert_extensions_and_proxy_identity() {
    let mut data = SyncPayload::default();
    let proxy = json!({"type":"http","host":"proxy","port":3128,"identityId":"id","futureColor":"red"});
    let report = transfer_same_profile(&mut data, vec![
        host("good", json!({"group":"A","tags":[1,"keep"],"fontWeight":"bad","futureUi":{"color":"blue"},
            "sftpBookmarks":[false,{"id":"a","label":"a","path":"/tmp"}]})),
        host("jump", json!({"hostChain":{"hostIds":["good"]}})),
        host("bad", json!({"port":0})),
    ], vec![json!({"path":"A","proxyProfileId":"p","fontSize":{},"futureUi":true})], vec![],
    vec![json!({"id":"p","label":"Proxy","createdAt":1,"order":"bad","futureUi":true,"config":proxy})], None);
    assert_eq!((report.imported_hosts, report.skipped_hosts), (2, 2));
    assert_eq!((report.skipped_group_configs, report.skipped_proxies), (0, 0));
    assert_eq!(data.hosts[0].tags, ["keep"]);
    assert_eq!(data.hosts[0].sftp_bookmarks.as_ref().unwrap().len(), 1);
    assert_eq!(data.hosts[0].extras["futureUi"]["color"], "blue");
    assert_eq!(data.group_configs[0].extras["futureUi"], true);
    assert_eq!(data.proxy_profiles[0].extras["futureUi"], true);
    assert_eq!(serde_json::to_value(&data.proxy_profiles[0].config).unwrap(), proxy);
    retain_resolved(&mut data, None);
    assert!(data.proxy_profiles.is_empty() && data.hosts.is_empty() && data.group_configs.is_empty());
}

#[test]
fn absent_after_recovery_prunes_only_dependent_routes() {
    let mut data = SyncPayload::default();
    transfer_same_profile(&mut data, vec![
        host("default", json!({})),
        host("blocked", json!({"group":"Jump/Sub"})),
        host("override", json!({"group":"Direct"})),
        host("not-direct", json!({"group":"Direct","directProxy":false})),
        host("inline", json!({"proxyConfig":command_proxy("fixture %h")})),
        host("explicit", json!({"directProxy":true})),
    ], vec![json!({"path":"Jump","hostChain":{"hostIds":["default"]}}),
        json!({"path":"Jump/Sub","directProxy":true}),json!({"path":"Direct","directProxy":true})],
    vec!["Jump/Sub".into()], vec![json!({"id":"p","label":"Proxy","createdAt":1,"config":command_proxy("other %h")})], Some("p"));
    assert_eq!(data.hosts.len(), 6);
    data.proxy_profiles.clear();
    retain_resolved(&mut data, Some("p"));
    assert_eq!(data.hosts.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["override","inline","explicit"]);
    assert_eq!(data.group_configs.len(), 1);
    assert!(data.custom_groups.is_empty());
}

#[test]
fn unreadable_collection_and_default_never_silently_mean_direct() {
    let mut data = SyncPayload::default();
    let report = transfer_same_profile(&mut data, vec![
        host("grouped", json!({"group":"A","directProxy":true})),
        host("default", json!({})),
        host("direct", json!({"directProxy":true})),
    ], vec![Value::Null], vec![], vec![], Some(""));
    assert_eq!(report.skipped_group_configs, 1);
    assert_eq!(report.skipped_proxies, 1);
    assert_eq!(report.skipped_hosts, 2);
    assert_eq!(data.hosts[0].id, "direct");
}

#[test]
fn a_bad_reconnect_flag_only_affects_its_own_rule() {
    let mut data = SyncPayload::default();
    transfer_same_profile(&mut data, vec![host("ssh", json!({}))], vec![], vec![], vec![], None);
    let rule = json!({"id":"a","label":"A","type":"dynamic","hostId":"ssh","createdAt":1,
        "localPort":1080,"bindAddress":"127.0.0.1","autoStart":true,"futureUi":true});
    let mut bad = rule.clone();
    bad["id"] = json!("b");
    bad["lastUsedAt"] = json!(false);
    bad["autoReconnect"] = json!("yes");
    assert_eq!(forwards::transfer_same_profile(&mut data, vec![rule,bad], |n| n == 2), 0);
    assert_eq!(data.port_forwarding_rules.len(), 2);
    assert!(data.port_forwarding_rules.iter().all(|rule| rule.auto_start == Some(true) && rule.extras["futureUi"] == true));
    assert_eq!(data.port_forwarding_rules[1].auto_reconnect, Some(false));
}

#[test]
fn command_proxy_stays_same_profile_only_and_rejects_malformed_records() {
    let command = "cloudflared access ssh --hostname %h";
    let valid = command_proxy(command);
    let mut data = SyncPayload::default();
    let report = transfer(
        &mut data,
        vec![
            host("inline", json!({"proxyConfig": valid.clone()})),
            host("saved", json!({"proxyProfileId":"cf"})),
        ],
        vec![json!({"path":"Fleet","proxyConfig": valid.clone()})],
        vec![],
        vec![json!({"id":"cf","createdAt":1,"label":"Cloudflare","config": valid.clone()})],
        None,
    );
    assert_eq!(report.skipped_hosts, 2);
    assert_eq!(report.skipped_group_configs, 1);
    assert_eq!(report.skipped_proxies, 1);
    assert!(data.hosts.is_empty());
    assert!(data.group_configs.is_empty());
    assert!(data.proxy_profiles.is_empty());

    let malformed = [
        json!({"type":"command","host":"","port":0}),
        json!({"type":"command","host":"","port":0,"command":"   "}),
        json!({"type":"command","host":"","port":0,"command":"ok\nnext"}),
        json!({"type":"command","host":"","port":0,"command":"ok\0cmd"}),
        json!({"type":"command","host":"proxy\nhost","port":0,"command":command}),
        json!({"type":"command","host":"","port":65536,"command":command}),
        json!({"type":"command","host":"","port":0,"command":command,"token":"opaque"}),
        json!({"type":"command","host":"","port":0,"command":command,"username":"ops"}),
        json!({"type":"http","host":"proxy","port":80,"command":command}),
    ];
    let rows = malformed
        .iter()
        .enumerate()
        .map(|(i, proxy)| host(&i.to_string(), json!({"proxyConfig": proxy})))
        .collect::<Vec<_>>();
    let expected = rows.len();
    let report = transfer_same_profile(
        &mut data,
        rows,
        vec![json!({"path":"Bad","proxyConfig": malformed[0].clone()})],
        vec![],
        vec![json!({"id":"bad","createdAt":1,"label":"Bad","config": malformed[6].clone()})],
        None,
    );
    assert_eq!(report.imported_hosts, 0);
    assert_eq!(report.skipped_hosts, expected);
    assert_eq!(report.skipped_group_configs, 1);
    assert_eq!(report.skipped_proxies, 1);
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
fn same_profile_disables_orphans_without_relaxing_cross_profile_or_target_checks() {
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
            assert_eq!(forwards::transfer_same_profile(&mut data, vec![row], never), 0);
            let saved = &data.port_forwarding_rules[0];
            assert_eq!(saved.auto_start, Some(false));
            assert_eq!(saved.auto_reconnect, Some(false));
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
        |n| n == 1,
    );
    assert_eq!(skipped, 2);
    let saved = &data.port_forwarding_rules[0];
    assert_eq!(saved.remote_host, None);
    assert_eq!(saved.auto_start, Some(true));
    assert_eq!(saved.auto_reconnect, Some(true));
    assert_eq!(saved.status, crate::models::PortForwardStatus::Inactive);
    assert!(saved.error.is_none());
    let dangling = rule("dynamic", "missing");
    assert_eq!(
        forwards::transfer_same_profile(&mut data, vec![dangling], |_| panic!()),
        0
    );
    let saved = &data.port_forwarding_rules[0];
    assert_eq!(saved.host_id.as_deref(), Some("missing"));
    assert_eq!(saved.auto_start, Some(false));
    assert_eq!(saved.auto_reconnect, Some(false));
}
