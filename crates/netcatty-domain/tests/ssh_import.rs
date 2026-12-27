use netcatty_domain::importers::{OpenSshConfigImporter, VaultImporter};
use serde_json::{Map, Value, json};

#[test]
fn original_ssh_imports_match_fields_linked_hosts_and_warnings() {
    for (index, line) in include_str!("fixtures/official-ssh-import-cases.jsonl")
        .lines()
        .enumerate()
    {
        let original: Value = serde_json::from_str(line).unwrap();
        let got = OpenSshConfigImporter::default()
            .import_str(original["text"].as_str().unwrap())
            .unwrap();
        let fields = [
            "label",
            "hostname",
            "port",
            "protocol",
            "username",
            "os",
            "identityFilePaths",
            "identityAgent",
            "identitiesOnly",
            "useSshAgent",
            "addKeysToAgent",
            "useKeychain",
            "x11Forwarding",
            "agentForwarding",
        ];
        let mut hosts = Vec::new();
        for h in &got.hosts {
            let value = serde_json::to_value(h).unwrap();
            let mut row: Map<_, _> = fields
                .iter()
                .filter_map(|f| value.get(*f).map(|v| ((*f).to_string(), v.clone())))
                .collect();
            if let Some(chain) = &h.host_chain {
                row.insert(
                    "hops".to_owned(),
                    json!(
                        chain
                            .host_ids
                            .iter()
                            .map(|id| &got.hosts.iter().find(|h| h.id == *id).unwrap().label)
                            .collect::<Vec<_>>()
                    ),
                );
            }
            hosts.push(row);
        }
        assert_eq!(
            json!(hosts),
            original["hosts"],
            "original case {}",
            index + 1
        );
        assert_eq!(
            json!(got.warnings),
            original["warnings"],
            "original warnings, case {}",
            index + 1
        );
    }
}

#[test]
fn duplicate_without_route_does_not_erase_a_jump_during_import() {
    let result = OpenSshConfigImporter::default()
        .import_str(
            "Host project\n  HostName app.test\n  ProxyJump ops@jump.test:2201\n\
             Host duplicate\n  HostName app.test\n  ProxyJump NoNe\n",
        )
        .unwrap();
    assert_eq!(result.stats.duplicates, 1);
    assert_eq!(result.hosts.len(), 2);
    let target = &result.hosts[0];
    let jump = &result.hosts[1];
    assert_eq!(target.label, "project");
    assert_eq!(
        target.host_chain.as_ref().unwrap().host_ids,
        [jump.id.clone()]
    );
    assert_eq!(jump.hostname, "jump.test");
    assert_eq!(jump.port, Some(2201));
    assert_eq!(jump.username, "ops");
    assert_eq!(result.stats.parsed, 2);
    assert_eq!(result.stats.imported, 2);
}

#[test]
fn count_source_patterns_separately_from_synthesized_jump_hosts() {
    let result = OpenSshConfigImporter::default()
        .import_str("Host project\n ProxyJump ops@jump.test:2201,bastion\n")
        .unwrap();
    assert_eq!(result.stats.parsed, 1);
    assert_eq!(result.stats.imported, 3);
    assert_eq!(result.hosts.len(), 3);
}

#[test]
fn invalid_ports_leave_room_for_later_valid_host_blocks() {
    let result = OpenSshConfigImporter::default()
        .import_str(
            "Host abc\n  Port 70000\nHost abc\n  Port 2222\n\
             Host bad\n  Port ++2222\nHost good\n  Port +2200\nHost good\n  Port 2201\n",
        )
        .unwrap();
    let ports: Vec<_> = result.hosts.iter().map(|h| h.port).collect();
    assert_eq!(ports, [Some(2222), Some(22), Some(2200)]);
}

#[test]
fn bom_in_pasted_config_preserves_the_first_jump_endpoint() {
    let result = OpenSshConfigImporter::default()
        .import_str("\u{feff}Host first\n  HostName edge.test\n  Port 2200\nHost second\n  ProxyJump first\n")
        .unwrap();
    assert_eq!(result.hosts[0].hostname, "edge.test");
    assert_eq!(result.hosts[0].port, Some(2200));
    assert_eq!(
        result.hosts[1].host_chain.as_ref().unwrap().host_ids,
        [result.hosts[0].id.clone()]
    );
    assert!(result.warnings.is_empty());
}

#[test]
fn ssh_import_validates_resolved_addresses_without_rejecting_jump_aliases() {
    let result = OpenSshConfigImporter::default()
        .import_str(concat!(
            "Host alias_one\n HostName vault.example\n User ops\n",
            "Host template\n HostName %h.corp\n",
            "Host masked\n HostName client_1\n",
            "Host badmac\n HostName 11:22:33:44:55:66\n",
            "Host url\n HostName ssh://admin@jump.example\n",
            "Host badport\n HostName server:0\n",
            "Host v6\n HostName 2001:db8::7\n ProxyJump alias_one\n",
            "Host dest\n HostName [2001:db8::9]\n",
        ))
        .unwrap();
    assert_eq!(result.stats.parsed, 8);
    assert_eq!(result.stats.skipped, 4);
    assert_eq!(result.stats.imported, 4);
    let labels: Vec<_> = result.hosts.iter().map(|host| host.label.as_str()).collect();
    assert_eq!(labels, ["alias_one", "url", "v6", "dest"]);
    assert_eq!(result.hosts[0].hostname, "vault.example");
    assert_eq!(
        result.hosts[2].host_chain.as_ref().unwrap().host_ids,
        [result.hosts[0].id.clone()]
    );
    assert_eq!(
        result.warnings,
        ["template", "masked", "badmac", "badport"].map(|alias| {
            format!("ssh_config: skipped host \"{alias}\" (invalid hostname).")
        })
    );
}

#[test]
fn ssh_import_hostname_tokens_follow_quick_connect_syntax() {
    for (token, valid) in [
        ("bad.example.", false), ("foo..net", false), ("foo-", false),
        ("host/endpoint", false), ("host,name", false), ("bad:22:43", false),
        ("[fe80::99%eth0]", false), ("ssh://server", false),
        ("192.0.2.1", true), ("box:2222", true), ("root@box", true),
        ("root@asset@gateway:22", true), ("[2001:db8::1]", true),
    ] {
        let result = OpenSshConfigImporter::default()
            .import_str(&format!("Host alias\n HostName {token}\n"))
            .unwrap();
        assert_eq!(!result.hosts.is_empty(), valid, "{token}");
    }
}

#[test]
fn hostless_jump_uri_fails_import_instead_of_silently_dropping_the_route() {
    for jumps in ["ssh:///jump", "edge,ssh:///jump"] {
        let result = OpenSshConfigImporter::default()
            .import_str(&format!("Host dest\n ProxyJump {jumps}\n"));
        assert_eq!(
            result.err().unwrap().to_string(),
            "parse/import error: hostname is required."
        );
    }
}

#[test]
fn incomplete_ipv6_jump_does_not_reinterpret_the_last_segment_as_a_port() {
    let result = OpenSshConfigImporter::default()
        .import_str("Host dest\n ProxyJump ops@[2001:db8::123,[2001:db8::123]:2222\n")
        .unwrap();
    let jumps = &result.hosts[1..];
    assert_eq!(jumps[0].hostname, "[2001:db8::123");
    assert_eq!(jumps[0].username, "ops");
    assert_eq!(jumps[0].port, Some(22));
    assert_eq!(jumps[1].hostname, "2001:db8::123");
    assert_eq!(jumps[1].port, Some(2222));
    assert_eq!(
        result.hosts[0].host_chain.as_ref().unwrap().host_ids,
        [jumps[0].id.clone(), jumps[1].id.clone()]
    );
}
