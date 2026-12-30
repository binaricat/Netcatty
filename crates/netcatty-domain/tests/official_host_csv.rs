use netcatty_domain::importers::{CsvImporter, NetcattyJsonImporter, OpenSshConfigImporter, VaultImporter};
use netcatty_domain::models::Host;

#[test]
fn six_host_types_match_the_original_export_and_reimport_with_multiline_notes() {
    let hosts: Vec<Host> =
        serde_json::from_str(include_str!("fixtures/official-hosts-export-input.json")).unwrap();
    let expected = include_str!("fixtures/official-hosts-export.csv");
    assert_eq!(CsvImporter.export_hosts(&hosts).unwrap(), expected);
    let imported = CsvImporter.import_str(expected).unwrap();
    assert_eq!(imported.hosts.len(), 6);
    let remote = &imported.hosts[1];
    assert_eq!(remote.notes, hosts[1].notes);
    assert_eq!(remote.group, hosts[1].group);
    assert_eq!(remote.tags, hosts[1].tags);
    assert_eq!(remote.identity_file_paths, hosts[1].identity_file_paths);
    assert_eq!(remote.proxy_config, hosts[1].proxy_config);
    assert_eq!(remote.password, hosts[1].password);
    assert_eq!(
        remote.host_chain.as_ref().unwrap().host_ids,
        [imported.hosts[0].id.clone()]
    );
    assert_eq!(imported.hosts[0].hostname, "2001:db8::8");
    let local = &imported.hosts[2];
    assert_eq!(local.local_shell_args, hosts[2].local_shell_args);
    assert_eq!(local.local_start_dir, hosts[2].local_start_dir);
    assert_eq!(local.os, "macos");
    assert_eq!(imported.hosts[3].rdp_config, hosts[3].rdp_config);
    assert_eq!(imported.hosts[4].vnc_config, hosts[4].vnc_config);
    assert_eq!(imported.hosts[5].telnet_username, hosts[5].telnet_username);
}

#[test]
fn matches_all_original_csv_export_suite_calls() {
    use netcatty_domain::models::{GroupConfig, Identity, ProxyProfile, SshKey};
    use serde::Deserialize;
    use std::collections::BTreeMap;
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct Options {
        key_paths_by_id: BTreeMap<String, String>,
        key_passphrases_by_id: BTreeMap<String, String>,
        key_passphrases: BTreeMap<String, String>,
        group_configs: Vec<GroupConfig>,
        proxy_profiles: Vec<ProxyProfile>,
        identities: Vec<Identity>,
    }
    #[derive(Deserialize)]
    struct Case {
        name: String,
        hosts: Vec<Host>,
        options: Options,
        csv: String,
    }
    let mut mismatches = Vec::new();
    for line in include_str!("fixtures/official-hosts-export-cases.jsonl").lines() {
        let case: Case = serde_json::from_str(line).unwrap();
        let options = case.options;
        let keys:Vec<SshKey>=options.key_paths_by_id.iter().map(|(id,path)|serde_json::from_value(serde_json::json!({
            "id":id,"label":id,"privateKey":"","type":"ED25519","source":"reference","category":"key","created":0,"filePath":path,
            "savePassphrase":options.key_passphrases_by_id.contains_key(id),"passphrase":options.key_passphrases_by_id.get(id)
        })).unwrap()).collect();
        let actual = netcatty_domain::importers::export_csv(
            &case.hosts,
            &options.group_configs,
            &keys,
            &options.proxy_profiles,
            &options.identities,
            &options.key_passphrases,
        );
        if actual != case.csv {
            mismatches.push(case.name);
        }
    }
    assert!(
        mismatches.is_empty(),
        "Different output in {:?}",
        mismatches
    );
}

#[test]
fn imports_default_new_ssh_hosts_off_and_preserve_missing_vault_flags() {
    let json = r#"{"hosts":[
        {"id":"legacy","label":"Legacy","hostname":"legacy.invalid"},
        {"id":"standard","label":"Standard","hostname":"standard.invalid","protocol":"ssh","sshInputCompatibility":false},
        {"id":"telnet","label":"Telnet","hostname":"telnet.invalid","protocol":"telnet"},
        {"id":"malformed","label":"Malformed","hostname":"malformed.invalid","protocol":"ssh","sshInputCompatibility":"true"}
    ]}"#;
    let legacy = NetcattyJsonImporter.import_str(json).unwrap();
    assert_eq!(legacy.hosts[0].ssh_input_compatibility, None);
    assert_eq!(legacy.hosts[1].ssh_input_compatibility, Some(false));
    assert_eq!(legacy.hosts[2].ssh_input_compatibility, None);
    assert_eq!(legacy.hosts[3].ssh_input_compatibility, Some(false));

    let ssh = OpenSshConfigImporter::default()
        .import_str("Host new\n  HostName new.invalid\n")
        .unwrap();
    assert_eq!(ssh.hosts[0].ssh_input_compatibility, Some(false));

    let csv = CsvImporter
        .import_str("Label,Hostname/IP,Protocol,SshInputCompatibility\nNew,new.invalid,ssh,\nOld,old.invalid,ssh, TRUE \nBad,bad.invalid,ssh,broken\n")
        .unwrap();
    let choices: Vec<_> = csv.hosts.iter().map(|host| host.ssh_input_compatibility).collect();
    assert_eq!(choices, [Some(false), Some(true), Some(false)]);
}
