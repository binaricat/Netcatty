use super::*;
use serde_json::json;

fn draft(kind: &str, value: Value) -> Value {
    json!({"type":"draft","draft":{"kind":kind,"value":value}})
}
fn plan(rows: &[Value], existing: &SyncPayload, target: Option<&str>) -> PluginImport {
    prepare_plugin_import(rows, existing, target, |i| Ok(i.password.clone())).unwrap()
}
fn host(name: &str, group: &str) -> Value {
    draft("host", json!({"hostname":name,"group":group}))
}
fn service(credential: &str, schema: &str) -> Value {
    draft(
        "host",
        json!({
            "protocol":"plugin:org.example.service",
            "pluginConnection":{"providerId":"org.example.service","credentialId":credential,
                "configuration":{"schema":schema},"unexpected":"discard"},
            "port":2222,"identityId":"foreign","password":"secret","agentForwarding":true
        }),
    )
}
fn identity(id: &str, key: &str) -> Value {
    draft(
        "identity",
        json!({"id":id,"label":"account","username":"worker","authMethod":"key","keyId":key}),
    )
}
fn key(id: &str) -> Value {
    draft(
        "key",
        json!({"id":id,"label":"key","type":"ED25519","privateKey":"test key"}),
    )
}

#[test]
fn whitelist_and_host_ownership() {
    let source = draft(
        "host",
        json!({
            "id":"mine","hostname":"node.invalid suffix","username":" worker ","port":2222,
            "notes":" memo ","tags":["A"," A ","B"],"sftpFileProtocol":"scp","pinned":true,
            "startupCommand":"intruder","password":"pw","telnetPassword":"pw","proxyConfig":{"password":"pw"},
            "gpuiHostPassword":true,"identityFilePaths":["mine"],"managedSourceId":"foreign","unknown":"x",
        }),
    );
    let p = plan(&[source], &SyncPayload::default(), None);
    assert_eq!(p.preview.validation_errors, 0);
    let h = &p.hosts[0];
    assert_ne!(h.id, "mine");
    assert_eq!(h.hostname, "node.invalid");
    assert_eq!(h.username, "worker");
    assert_eq!(h.port, Some(2222));
    assert_eq!(h.ssh_input_compatibility, Some(false));
    assert_eq!(h.tags, ["A", "B"]);
    assert_eq!(h.notes.as_deref(), Some("memo"));
    assert_eq!(h.pinned, Some(true));
    let v = serde_json::to_value(h).unwrap();
    assert_eq!(v["sftpFileProtocol"], "scp");
    for field in [
        "startupCommand",
        "password",
        "telnetPassword",
        "proxyConfig",
        "gpuiHostPassword",
        "identityFilePaths",
        "managedSourceId",
        "unknown",
    ] {
        assert!(v.get(field).is_none(), "{field}");
    }
}

#[test]
fn invalid_drafts_reject_entire_batch() {
    for bad in [
        json!({"protocol":"unrecognized"}),
        json!({"protocol":"plugin:org.example.service","pluginConnection":{"providerId":"org.example.other","configuration":{}}}),
        json!({"protocol":"plugin:org.example.service","pluginConnection":{"providerId":"org.example.service","configuration":{"__proto__":"intruder"}}}),
        json!({"port":0}),
        json!({"port":1.5}),
        json!({"deviceType":"other"}),
        json!({"sftpFileProtocol":"ftp"}),
        json!({"keepaliveInterval":3601}),
        json!({"sshInputCompatibility":"true"}),
        json!({"tags":"not a list"}),
        json!({"notes":false}),
        json!({"pinned":null}),
        json!({"identityId":"foreign"}),
    ] {
        let mut value = bad.clone();
        value["hostname"] = "test.invalid".into();
        let mut old = SyncPayload::default();
        let p = plan(&[key("x"), draft("host", value)], &old, None);
        assert_eq!(p.preview.validation_errors, 1, "{bad}");
        assert!(p.apply(&mut old).is_err());
        assert!(old.keys.is_empty());
    }
}

#[test]
fn unicode_and_bounded_preview_do_not_echo_sensitive_fields() {
    let rows = [
        draft(
            "identity",
            json!({"label":"😀".repeat(512),"username":"user","authMethod":"password","password":"🔑".repeat(65536)}),
        ),
        key("k"),
        draft(
            "snippet",
            json!({"label":"Snippet\n label","command":"secret body"}),
        ),
        draft("group", json!({"path":"east"})),
        draft("group", "east".into()),
    ];
    let mut data = rows.to_vec();
    data.extend((0..60).map(|i| host(&format!("host-{i}"), "east")));
    data.extend((0..25).map(|_| json!({"type":"warning","message":"Multi\nline\ttext"})));
    data.push(json!({"type":"error","message":"last error"}));
    let p = plan(&data, &SyncPayload::default(), None);
    assert_eq!(p.preview.items.len(), 50);
    assert_eq!(p.preview.counts.groups, 1);
    assert_eq!(p.preview.omitted_items, 14);
    assert_eq!(p.preview.warnings.len(), 20);
    assert_eq!(p.preview.warnings[0], "Multi line text");
    assert_eq!(p.preview.omitted_diagnostics, 6);
    assert_eq!(p.preview.validation_errors, 1);
    let p = plan(&rows, &SyncPayload::default(), None);
    assert_eq!(p.preview.items[0].1.chars().count(), 512);
    assert_eq!(p.preview.items[2].1, "Snippet label");
    assert_eq!(
        p.identities[0].password.as_ref().unwrap().chars().count(),
        65536
    );
    let summary = format!("{:?}", p.preview);
    for text in ["secret body", "test key", "🔑"] {
        assert!(!summary.contains(text))
    }
}

#[test]
fn source_ids_are_local_unambiguous_and_order_independent() {
    let mut payload = SyncPayload::default();
    let mut rows = vec![service("i", "A"), identity("i", "k"), key("k")];
    let p = plan(&rows, &payload, None);
    assert_eq!(p.preview.validation_errors, 0);
    let h = &p.hosts[0];
    assert_eq!(h.hostname, "org.example.service");
    assert!(h.identity_id.is_none() && h.port.is_none() && h.agent_forwarding.is_none());
    let c = h.plugin_connection.as_ref().unwrap();
    assert!(c.extras.is_empty());
    assert_eq!(c.credential_id.as_ref(), Some(&p.identities[0].id));
    assert_eq!(p.identities[0].key_id.as_ref(), Some(&p.keys[0].id));
    p.apply(&mut payload).unwrap();
    assert!(
        plan(&[service(&payload.identities[0].id, "B")], &payload, None)
            .preview
            .validation_errors
            > 0
    );
    for bad in [
        identity("i", "k"),
        key("k"),
        key("i"),
        identity("bad", "outside"),
        service("outside", "A"),
    ] {
        rows.push(bad);
        assert!(plan(&rows, &payload, None).preview.validation_errors > 0);
        rows.pop();
    }
    rows[0] = service("i", "B");
    rows.push(service("k", "A"));
    let p = plan(&rows, &payload, Some("Target"));
    assert_eq!(p.preview.counts.duplicates, 2);
    assert_eq!(p.hosts.len(), 2);
    assert!(p.identities.is_empty() && p.keys.is_empty());
    assert_eq!(
        p.hosts[0]
            .plugin_connection
            .as_ref()
            .unwrap()
            .credential_id
            .as_ref(),
        Some(&payload.identities[0].id)
    );
    assert_eq!(
        p.hosts[1]
            .plugin_connection
            .as_ref()
            .unwrap()
            .credential_id
            .as_ref(),
        Some(&payload.keys[0].id)
    );
}

#[test]
fn destination_preserves_shared_credentials_and_drops_orphans() {
    let mut current = SyncPayload::default();
    let rows = [
        host("example.invalid", "west"),
        draft(
            "host",
            json!({"hostname":"example.invalid","group":"east","identityId":"account","tags":["other"]}),
        ),
        identity("account", "k"),
        key("k"),
    ];
    let p = plan(&rows, &current, Some("Target"));
    assert_eq!(p.hosts.len(), 1);
    assert_eq!(p.hosts[0].tags, ["other"]);
    assert_eq!(p.hosts[0].identity_id.as_ref(), Some(&p.identities[0].id));
    assert_eq!(p.preview.counts.duplicates, 1);
    let initial = plan(&[host("example.invalid", "Target")], &current, None);
    initial.apply(&mut current).unwrap();
    current.custom_groups.clear();
    let p = plan(&rows, &current, Some("Target"));
    assert_eq!(p.preview.counts.duplicates, 2);
    assert_eq!(p.preview.counts.added, 0);
    assert!(p.hosts.is_empty() && p.identities.is_empty() && p.keys.is_empty());
    let mut extra = rows.to_vec();
    extra.push(service("account", "schema"));
    let p = plan(&extra, &current, Some("Target"));
    assert_eq!(p.preview.counts.added, 3);
    assert_eq!(p.hosts.len(), 1);
    assert_eq!(p.identities.len(), 1);
    assert_eq!(p.keys.len(), 1);
}

#[test]
fn duplicate_snippets_and_drafts_are_not_added_twice() {
    let mut current = SyncPayload::default();
    let rows = [
        draft("snippet", json!({"label":"Command","command":"hello"})),
        draft("snippet", json!({"label":"command","command":"hello"})),
        draft(
            "snippet",
            json!({"label":"command","command":"hello","kind":"script"}),
        ),
        host("one.invalid", "group"),
        host("two.invalid", "group"),
    ];
    for i in 0..100 {
        let p = plan(&rows, &current, None);
        assert_eq!(p.preview.counts.duplicates, if i == 0 { 1 } else { 5 });
        p.apply(&mut current).unwrap();
    }
    assert_eq!(current.hosts.len(), 2);
    assert_eq!(current.snippets.len(), 2);
    assert_eq!(current.custom_groups, ["group"]);
    assert_eq!(current.group_configs.len(), 1);
    assert_eq!(current.hosts[1].order, Some(2000));
}

#[test]
fn targeting_an_implicit_group_makes_it_explicit_without_inflating_count() {
    let mut current = SyncPayload::default();
    let p = plan(&[host("one.invalid", "Target")], &current, None);
    p.apply(&mut current).unwrap();
    current.custom_groups.clear();
    let p = plan(&[host("two.invalid", "Source")], &current, Some("Target"));
    assert_eq!(p.preview.counts.added, 1);
    p.apply(&mut current).unwrap();
    assert_eq!(current.custom_groups, ["Target"]);
}

#[test]
fn explicit_v1_defaults_omit_legacy_protocol_migrations() {
    let rows = [
        draft(
            "host",
            json!({"hostname":"name","sftpEncoding":"UTF8","etEnabled":true,"moshEnabled":true}),
        ),
        draft(
            "host",
            json!({"hostname":"com 1","protocol":"serial","port":900,"os":"windows","sftpEncoding":"GB18030"}),
        ),
    ];
    let p = plan(&rows, &SyncPayload::default(), None);
    let first = &p.hosts[0];
    assert_eq!(first.os_override.as_deref(), Some("auto"));
    assert_eq!(first.distro.as_deref(), Some(""));
    assert_eq!(first.mosh_enabled, Some(true));
    assert_eq!(first.et_enabled, Some(true));
    assert_eq!(
        serde_json::to_value(first).unwrap()["sftpEncoding"],
        "utf-8"
    );
    let second = &p.hosts[1];
    assert_eq!(second.hostname, "com 1");
    assert_eq!(second.os_override.as_deref(), Some("windows"));
    assert!(second.serial_config.is_none());
    assert_eq!(
        serde_json::to_value(second).unwrap()["sftpEncoding"],
        "gb18030"
    );
    for bad_encoding in ["not-an-encoding", "utf-16le", "utf-16be", "iso-2022-jp", "replacement"] {
        let unknown = draft(
            "host",
            json!({"hostname":"n.invalid","sftpEncoding":bad_encoding}),
        );
        assert_eq!(
            plan(&[unknown], &SyncPayload::default(), None)
                .preview
                .validation_errors,
            1,
            "expected {bad_encoding} to be rejected"
        );
    }
}

#[test]
fn multi_encoding_sftp_filenames_import_and_round_trip() {
    use crate::models::SftpFilenameEncoding;

    let cases = [
        ("auto", "auto", SftpFilenameEncoding::Auto),
        ("AUTO", "auto", SftpFilenameEncoding::Auto),
        ("utf-8", "utf-8", SftpFilenameEncoding::Utf8),
        ("UTF8", "utf-8", SftpFilenameEncoding::Utf8),
        ("gb18030", "gb18030", SftpFilenameEncoding::Gb18030),
        ("gbk", "gbk", SftpFilenameEncoding::Named(encoding_rs::GBK)),
        ("shift_jis", "shift_jis", SftpFilenameEncoding::Named(encoding_rs::SHIFT_JIS)),
        ("Shift_JIS", "shift_jis", SftpFilenameEncoding::Named(encoding_rs::SHIFT_JIS)),
        ("cp932", "shift_jis", SftpFilenameEncoding::Named(encoding_rs::SHIFT_JIS)),
        ("big5", "big5", SftpFilenameEncoding::Named(encoding_rs::BIG5)),
        ("euc-jp", "euc-jp", SftpFilenameEncoding::Named(encoding_rs::EUC_JP)),
        ("euc_jp", "euc-jp", SftpFilenameEncoding::Named(encoding_rs::EUC_JP)),
        ("euc-kr", "euc-kr", SftpFilenameEncoding::Named(encoding_rs::EUC_KR)),
        ("euc_kr", "euc-kr", SftpFilenameEncoding::Named(encoding_rs::EUC_KR)),
        ("windows-1252", "windows-1252", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1252)),
        ("iso-8859-1", "windows-1252", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1252)),
        ("koi8-r", "koi8-r", SftpFilenameEncoding::Named(encoding_rs::KOI8_R)),
    ];

    let rows: Vec<Value> = cases
        .iter()
        .enumerate()
        .map(|(idx, (input, _, _))| {
            draft(
                "host",
                json!({
                    "hostname": format!("enc-{idx}.invalid"),
                    "sftpEncoding": input,
                }),
            )
        })
        .collect();

    let mut payload = SyncPayload::default();
    let import = plan(&rows, &payload, None);
    assert_eq!(import.preview.validation_errors, 0, "errors: {:?}", import.preview.errors);
    assert_eq!(import.hosts.len(), cases.len());
    import.apply(&mut payload).unwrap();

    // Serialize whole vault payload as Electron JSON and reload to verify exact round-trip.
    let serialized = serde_json::to_string(&payload).unwrap();
    let reopened: SyncPayload = serde_json::from_str(&serialized).unwrap();
    assert_eq!(reopened.hosts.len(), cases.len());

    for (idx, (_, expected_wire, expected_enum)) in cases.iter().enumerate() {
        let host = &reopened.hosts[idx];
        assert_eq!(host.sftp_encoding, Some(*expected_enum), "case {idx}");
        let json = serde_json::to_value(host).unwrap();
        assert_eq!(json["sftpEncoding"], *expected_wire, "case {idx}");
    }
}
