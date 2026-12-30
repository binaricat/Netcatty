use netcatty_domain::{
    importers::{export_csv_with_stats, export_vault_ssh_config},
    models::{Host, SyncPayload},
};
use serde_json::{json, Value};

fn host(id: &str, fields: Value) -> Host {
    let mut h = serde_json::to_value(Host::default()).unwrap();
    h["id"] = id.into();
    h["label"] = id.into();
    h["hostname"] = format!("{id}.test").into();
    h["username"] = "".into();
    h.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    serde_json::from_value(h).unwrap()
}

#[test]
fn ssh_export_preserves_aliases_group_login_and_key_reference_without_secrets() {
    let payload = SyncPayload {
        hosts: vec![
            host("a", json!({"label":"Edge","password":"SECRET"})),
            host("b", json!({"label":"E dge"})),
            host("c", json!({"label":"Edge-2"})),
            host("app",json!({"group":"Work","hostChain":{"hostIds":["b"]},"useKeychain":true})),
        ],
        group_configs: serde_json::from_value(json!([{"path":"Work","identityId":"admin","port":2202}])).unwrap(),
        identities: serde_json::from_value(json!([{"id":"admin","label":"Admin","username":"deploy","keyId":"k","authMethod":"key","created":0}])).unwrap(),
        keys: serde_json::from_value(json!([{"id":"k","label":"Key","type":"ED25519","category":"key","source":"reference","filePath":"/keys/dev key","privateKey":"SECRET","passphrase":"SECRET","created":0}])).unwrap(),
        ..Default::default()
    };
    let report = export_vault_ssh_config(&payload).unwrap();
    assert_eq!((report.exported, report.skipped), (4, 0));
    assert!(report.text.starts_with("IgnoreUnknown UseKeychain\n\n"));
    for needle in [
        "Host Edge-3\n",
        "ProxyJump Edge-3",
        "User deploy",
        "Port 2202",
        "IdentityFile \"/keys/dev key\"",
    ] {
        assert!(report.text.contains(needle), "missing {needle}");
    }
    assert!(!report.text.contains("SECRET"));
}

#[test]
fn ssh_export_omits_bad_routes_and_their_dependants_and_keeps_dual_protocol_port() {
    let chain = |id, hop: &str| host(id, json!({"hostChain":{"hostIds":[hop]}}));
    let mut payload = SyncPayload {
        hosts: vec![
            host("serial", json!({"protocol":"serial"})),
            host(
                "proxy",
                json!({"proxyConfig":{"type":"http","host":"proxy.test","port":8080}}),
            ),
            chain("via", "proxy"),
            chain("nested", "via"),
            chain("loop", "loop"),
            chain("missing", "gone"),
            host(
                "dual",
                json!({"protocol":"telnet","port":23,"protocols":[{"protocol":"ssh","enabled":true,"port":2266}]}),
            ),
        ],
        ..Default::default()
    };
    let report = export_vault_ssh_config(&payload).unwrap();
    assert_eq!(report.skipped, 6);
    assert_eq!(
        report.text,
        "Host dual\n    HostName dual.test\n    Port 2266\n"
    );
    payload.hosts.pop();
    assert!(export_vault_ssh_config(&payload).unwrap().text.is_empty());
}

#[test]
fn csv_export_counts_unreadable_proxy_passwords_and_skipped_hosts() {
    let hosts = [
        host("serial", json!({"protocol":"serial"})),
        host(
            "proxy",
            json!({"proxyConfig":{"type":"http","host":"proxy.test","port":8080,"username":"user","password":"enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA=="}}),
        ),
    ];
    let report = export_csv_with_stats(&hosts, &[], &[], &[], &[], &Default::default());
    assert_eq!(
        (
            report.exported,
            report.skipped,
            report.unreadable_proxy_credentials
        ),
        (1, 1, 1)
    );
    assert!(!report.text.contains("enc:v1:"));
}

#[test]
fn ssh_export_keeps_only_explicit_direct_hosts_under_a_global_proxy() {
    let mut payload = SyncPayload {
        hosts: vec![host("routed", json!({})),host("direct", json!({"directProxy":true}))],
        proxy_profiles: serde_json::from_value(json!([{"id":"default","label":"Default","config":{"type":"http","host":"proxy.test","port":8000},"createdAt":0}])).unwrap(),
        ..Default::default()
    };
    payload
        .settings
        .get_or_insert_with(Default::default)
        .default_proxy_profile_id = Some("default".into());
    let report = export_vault_ssh_config(&payload).unwrap();
    assert_eq!(report.skipped, 1);
    assert!(report.text.starts_with("Host direct\n"));
    assert!(!report.text.contains("routed"));
}

#[test]
fn ssh_export_skips_unavailable_host_and_group_proxy_routes_but_not_missing_global() {
    let chain = |id, hop: &str| host(id, json!({"hostChain":{"hostIds":[hop]}}));
    let mut payload = SyncPayload {
        hosts: vec![
            host("stale", json!({"proxyProfileId":"absent"})),
            chain("via", "stale"),
            chain("nested", "via"),
            host("grouped", json!({"group":"Lab/Child"})),
            chain("viaGroup", "grouped"),
            host("direct", json!({"directProxy":true,"group":"Lab/Child"})),
            host("free", json!({})),
        ],
        group_configs: serde_json::from_value(json!([
            {"path":"Lab","proxyProfileId":"deleted"}
        ])).unwrap(),
        proxy_profiles: serde_json::from_value(json!([
            {"id":"valid","label":"Available","config":{"type":"http","host":"proxy.test","port":8000},"createdAt":0}
        ])).unwrap(),
        ..Default::default()
    };
    payload.settings.get_or_insert_with(Default::default).default_proxy_profile_id =
        Some("deleted-default".into());
    let report = export_vault_ssh_config(&payload).unwrap();
    assert_eq!((report.exported, report.skipped), (2, 5));
    assert_eq!(
        report.text,
        "Host direct\n    HostName direct.test\n\nHost free\n    HostName free.test\n"
    );

    payload.settings.as_mut().unwrap().default_proxy_profile_id = Some("  valid  ".into());
    let report = export_vault_ssh_config(&payload).unwrap();
    assert_eq!((report.exported, report.skipped), (1, 6));
    assert_eq!(report.text, "Host direct\n    HostName direct.test\n");
    payload.hosts.remove(5);
    assert!(export_vault_ssh_config(&payload).unwrap().text.is_empty());
}

#[test]
fn ssh_export_matches_electron_unicode_alias_collisions_and_jump_references() {
    // Electron's exportVaultSshConfig allows Unicode letters and numbers, but
    // combining marks are replaced even when they have the Alphabetic property.
    let payload = SyncPayload {
        hosts: vec![
            host("h0", json!({"label":"दिल्ली"})),
            host("h1", json!({"label":"द_ल_ल_"})),
            host("h2", json!({"label":"द_ल_ल_-2"})),
            host("h3", json!({"label":"東京①"})),
            host(
                "h4",
                json!({"label":"prod","hostChain":{"hostIds":["h0","h1","h3"]}}),
            ),
        ],
        ..Default::default()
    };
    assert_eq!(
        export_vault_ssh_config(&payload).unwrap().text,
        concat!(
            "Host द_ल_ल_\n    HostName h0.test\n\n",
            "Host द_ल_ल_-3\n    HostName h1.test\n\n",
            "Host द_ल_ल_-2\n    HostName h2.test\n\n",
            "Host 東京①\n    HostName h3.test\n\n",
            "Host prod\n    HostName h4.test\n",
            "    ProxyJump द_ल_ल_,द_ल_ल_-3,東京①\n",
        )
    );
}

#[test]
fn csv_proxy_export_only_writes_direct_for_effective_direct_connections() {
    let hosts = [
        host("direct", json!({"group":"Lab"})),
        host("off", json!({"group":"Lab","directProxy":false})),
        host("stale", json!({"group":"Lab/Child"})),
        host("empty", json!({"group":"Lab","proxyProfileId":""})),
    ];
    let groups: Vec<_> = serde_json::from_value(json!([
        {"path":"Lab","directProxy":true},
        {"path":"Lab/Child","proxyProfileId":"absent"}
    ]))
    .unwrap();
    let report = export_csv_with_stats(&hosts, &groups, &[], &[], &[], &Default::default());
    let values: Vec<_> = report
        .text
        .lines()
        .skip(1)
        .map(|line| line.split(',').nth(11).unwrap())
        .collect();
    assert_eq!(values, ["direct", "", "", "direct"]);
}

#[test]
fn csv_proxy_export_counts_only_used_secrets_and_preserves_whitespace_passwords() {
    use netcatty_domain::importers::{CsvImporter, VaultImporter};

    let encrypted = "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==";
    let with_proxy = |id, username: &str, password: &str| {
        host(id, json!({"proxyConfig":{
            "type":"http","host":"p.test","port":80,"username":username,"password":password
        }}))
    };
    let hosts = [
        with_proxy("ws", "u", "  "),
        with_proxy("anon", "   ", encrypted),
        with_proxy("enc", "u", encrypted),
    ];
    let report = export_csv_with_stats(&hosts, &[], &[], &[], &[], &Default::default());
    assert_eq!(report.unreadable_proxy_credentials, 1);
    assert!(!report.text.contains(encrypted));
    assert!(report.text.contains("http://u:%20%20@p.test:80"));
    let imported = CsvImporter.import_str(&report.text).unwrap();
    assert!(imported.warnings.is_empty());
    let proxy = imported.hosts[0].proxy_config.as_ref().unwrap();
    assert_eq!(proxy.password.as_deref(), Some("  "));
}
