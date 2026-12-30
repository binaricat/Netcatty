use super::*;

#[cfg(test)]
mod marker_tests {
    use super::*;

    #[test]
    fn marked_fields_keep_the_complete_original_when_uri_decoding_fails() {
        for suffix in ["%", "bad%3", "%XX", "%ff", "ok%20bad%80"] {
            let raw = format!("__netcatty_csv_keypath_v1__:{suffix}");
            assert_eq!(decode("keypath", &raw), raw);
        }
        assert_eq!(
            decode("keypath", "__netcatty_csv_keypath_v1__:%2B%E7%8C%AB"),
            "+猫"
        );
    }

    #[test]
    fn csv_distinguishes_empty_files_missing_host_header_and_empty_templates() {
        for input in ["", "\u{feff} ,\r\n\t, "] {
            assert!(matches!(
                CsvImporter.import_str(input),
                Err(DomainError::Import(message)) if message == "CSV is empty."
            ));
        }
        assert!(matches!(
            CsvImporter.import_str("Label,Username\nfoo,dev"),
            Err(DomainError::Import(message))
                if message == "CSV header must include a Hostname column (e.g. Hostname, Host)."
        ));
        let template = CsvImporter.import_str("Hostname,Username\n").unwrap();
        assert!(template.hosts.is_empty());
        assert!(template.warnings.is_empty());
    }

    #[test]
    fn csv_passphrase_without_keypath_disambiguates_legacy_and_warns_when_keypath_empty() {
        // 1. Legacy Passphrase column without KeyPath -> login password, no warning
        let legacy = CsvImporter
            .import_str("Hostname,Username,Passphrase\nlegacy.example.com,root,login-secret")
            .unwrap();
        assert_eq!(legacy.hosts[0].password.as_deref(), Some("login-secret"));
        assert!(legacy.csv_passphrases.is_empty());
        assert!(legacy.warnings.is_empty());

        // 2. Annotated legacy login-password columns without KeyPath
        for header in [
            "Password (optional)",
            "Password_Value",
            "Passphrase (optional)",
            "Passphrase_Value",
            "Pass (optional)",
            "Passcode",
        ] {
            let csv = format!("Hostname,Username,{header}\nlegacy.example.com,root,login-secret");
            let res = CsvImporter.import_str(&csv).unwrap();
            assert_eq!(res.hosts[0].password.as_deref(), Some("login-secret"), "{header}");
            assert!(res.warnings.is_empty(), "{header}");
        }

        // 3. Explicit Password preferred over legacy Passphrase
        let both = CsvImporter
            .import_str(
                "Hostname,Username,Password,Passphrase\nlegacy.example.com,root,login-secret,legacy-fallback",
            )
            .unwrap();
        assert_eq!(both.hosts[0].password.as_deref(), Some("login-secret"));
        assert!(both.csv_passphrases.is_empty());

        // 4. Descriptive headers (KeyPathDescription, PassphraseHint) are NOT treated as credentials
        let desc = CsvImporter
            .import_str("Hostname,KeyPathDescription,PassphraseHint\nhost.example.com,doc,NOT_A_SECRET")
            .unwrap();
        assert_eq!(desc.hosts[0].identity_file_paths, None);
        assert_eq!(desc.hosts[0].password, None);
        assert!(desc.csv_passphrases.is_empty());

        // 5. KeyPath column present with empty KeyPath cell and non-empty Passphrase -> warns & ignores
        let broken = CsvImporter
            .import_str("Label,Hostname,KeyPath,Passphrase\nbroken,broken.example.com,,secret")
            .unwrap();
        assert_eq!(broken.hosts.len(), 1);
        assert_eq!(broken.hosts[0].password, None);
        assert!(broken.csv_passphrases.is_empty());
        assert!(broken.warnings.iter().any(|w| w.contains("KeyPath is empty")));

        // 6. Encrypted placeholder enc:v1: rejected with warning
        let placeholder = "enc:v1:djEwYWJjAAAAAAAAAAAAAAAAAA==";
        for val in [placeholder, &marked("passphrase", placeholder)] {
            let csv = format!("Hostname,KeyPath,Passphrase\nhost.example.com,~/.ssh/id_ed25519,{val}");
            let res = CsvImporter.import_str(&csv).unwrap();
            assert!(res.csv_passphrases.is_empty());
            assert!(res.warnings.iter().any(|w| w.contains("encrypted credential values")));
        }

        // 7. Conflicting passphrases for shared KeyPath -> warns and saves neither
        let conflict = CsvImporter
            .import_str(
                "Label,Hostname,Username,KeyPath,Passphrase\nfirst,a.example.com,root,~/.ssh/id_shared,first-secret\nsecond,b.example.com,root,~/.ssh/id_shared,second-secret",
            )
            .unwrap();
        assert_eq!(conflict.hosts.len(), 2);
        assert!(conflict.csv_passphrases.is_empty());
        assert!(conflict.warnings.iter().any(|w| w.contains("Conflicting")));

        // 8. Duplicate rows: later key credential merges, different retained key ignores passphrase
        let merge_later = CsvImporter
            .import_str(
                "Label,Hostname,Username,KeyPath,Passphrase\nfirst,dup.example.com,root,,\nsecond,dup.example.com,root,~/.ssh/id_ed25519,secret",
            )
            .unwrap();
        assert_eq!(merge_later.hosts.len(), 1);
        assert_eq!(
            merge_later.hosts[0].identity_file_paths.as_deref(),
            Some(&["~/.ssh/id_ed25519".to_string()][..])
        );
        assert_eq!(
            merge_later.csv_passphrases,
            vec![("~/.ssh/id_ed25519".to_string(), "secret".to_string())]
        );

        let diff_key = CsvImporter
            .import_str(
                "Label,Hostname,Username,KeyPath,Passphrase\nfirst,dup.example.com,root,~/.ssh/id_first,\nsecond,dup.example.com,root,~/.ssh/id_second,secret",
            )
            .unwrap();
        assert_eq!(diff_key.hosts.len(), 1);
        assert_eq!(
            diff_key.hosts[0].identity_file_paths.as_deref(),
            Some(&["~/.ssh/id_first".to_string()][..])
        );
        assert!(diff_key.csv_passphrases.is_empty());
    }

    #[test]
    fn csv_jump_hop_resolution_inline_existing_preference_cycles_and_retargeting() {
        // 1. Existing vault host binding + same-group preference over cross-group CSV match
        let existing = Host {
            id: "vault-jump".into(),
            label: "Bastion".into(),
            hostname: "bastion.example.com".into(),
            username: "alice".into(),
            port: Some(22),
            group: Some("Prod".into()),
            ..Default::default()
        };
        let imported = import_csv_with_existing(
            "Groups,Hostname,Username,ProxyJump\nOther,bastion.example.com,alice,\nProd,app.example.com,root,alice@bastion.example.com\n",
            &[existing.clone()],
        )
        .unwrap();
        let app = imported
            .hosts
            .iter()
            .find(|h| h.hostname == "app.example.com")
            .unwrap();
        assert_eq!(
            app.host_chain.as_ref().unwrap().host_ids,
            vec!["vault-jump".to_string()]
        );

        // 2. Inline jump host creation when hop is absent from CSV & vault
        let inline_res = import_csv_with_existing(
            "Hostname,Username,ProxyJump\napp.example.com,root,alice@bastion.example.com:2222\n",
            &[],
        )
        .unwrap();
        assert_eq!(inline_res.hosts.len(), 2);
        let target = inline_res
            .hosts
            .iter()
            .find(|h| h.hostname == "app.example.com")
            .unwrap();
        let jump = inline_res
            .hosts
            .iter()
            .find(|h| h.hostname == "bastion.example.com")
            .unwrap();
        assert_eq!(jump.username, "alice");
        assert_eq!(jump.port, Some(2222));
        assert_eq!(
            target.host_chain.as_ref().unwrap().host_ids,
            vec![jump.id.clone()]
        );
        assert!(inline_res
            .warnings
            .iter()
            .any(|w| w.contains("inline jump host")));

        // 3. Circular dependency (a -> b -> a) drops chains and warns
        let cyclic = import_csv_with_existing(
            "Hostname,Username,ProxyJump\na.example.com,root,b.example.com\nb.example.com,root,a.example.com\n",
            &[],
        )
        .unwrap();
        assert_eq!(cyclic.hosts.len(), 2);
        assert!(cyclic.hosts.iter().all(|h| h.host_chain.is_none()));
        assert!(cyclic.warnings.iter().any(|w| w.contains("circular")));

        // 4. Retarget jump hop IDs when apply_vault_host_import dedupes bastion against existing vault host
        let bastion = Host {
            id: "jump-1".into(),
            label: "Bastion".into(),
            hostname: "bastion.example.com".into(),
            username: "alice".into(),
            port: Some(22),
            group: Some("Prod".into()),
            ..Default::default()
        };
        let mut target_export = Host {
            id: "app-1".into(),
            label: "App".into(),
            hostname: "app.example.com".into(),
            username: "root".into(),
            port: Some(22),
            group: Some("Prod".into()),
            ..Default::default()
        };
        target_export.host_chain = Some(HostChainConfig {
            host_ids: vec![bastion.id.clone()],
            ..Default::default()
        });
        let csv = export_csv(
            &[bastion, target_export],
            &[],
            &[],
            &[],
            &[],
            &BTreeMap::new(),
        );
        let parsed = CsvImporter.import_str(&csv).unwrap();
        let applied = apply_vault_host_import(&[existing], &["Prod".into()], &parsed, true);
        assert_eq!(applied.added_count, 1);
        assert_eq!(applied.skipped_existing_count, 1);
        assert_eq!(
            applied.added_hosts[0].host_chain.as_ref().unwrap().host_ids,
            vec!["vault-jump".to_string()]
        );
    }

    #[test]
    fn csv_stats_count_duplicate_empty_invalid_and_existing_rows() {
        let csv = "Groups,Label,Hostname,Username,Port,Tags\n\
Prod,Alpha,alpha.example.com,root,22,one\n\
Prod,Alpha again,alpha.example.com,root,22,two\n\
,No host,,root,22,\n\
,Broken,bad host name,root,22,\n\
Prod,Beta,beta.example.com,root,22,\n";
        let existing = Host {
            id: "vault-beta".into(),
            label: "Beta".into(),
            hostname: "beta.example.com".into(),
            username: "root".into(),
            port: Some(22),
            group: Some("Prod".into()),
            ..Default::default()
        };
        let parsed = import_csv_with_existing(csv, &[existing.clone()]).unwrap();

        // Four rows carry a hostname: two kept hosts, one merged duplicate, one invalid.
        assert_eq!(parsed.stats.parsed, 4);
        assert_eq!(parsed.stats.skipped, 1);
        assert_eq!(parsed.stats.duplicates, 1);
        assert_eq!(parsed.stats.imported, 2);
        assert_eq!(parsed.hosts.len(), 2);

        // The empty-hostname row is ignored silently, the invalid one warns once.
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.contains("invalid hostname value \"bad host name\"")));
        assert!(parsed
            .warnings
            .iter()
            .all(|warning| !warning.contains("empty hostname")));

        // The in-source duplicate is merged, keeping both tag sets.
        let alpha = parsed
            .hosts
            .iter()
            .find(|host| host.hostname == "alpha.example.com")
            .unwrap();
        assert_eq!(alpha.tags, vec!["one".to_string(), "two".to_string()]);

        // Hosts already in the vault stay out of the stats; the apply step reports them.
        let applied =
            apply_vault_host_import(&[existing], &["Prod".into()], &parsed, true);
        assert_eq!(applied.skipped_existing_count, 1);
        assert_eq!(applied.added_count, 1);
    }
}

#[test]
fn csv_target_matches_quick_connect_uris_and_protocol_suffixes() {
    let result = CsvImporter.import_str(concat!(
        "Hostname,Protocol,Port,Username,Tags\n",
        "ssh -p 2222 -l deploy gate.example,,,,a|b;c\n",
        "ops@node:telnet,,,,\nuser@x:1234 ssh2,,,,\nworker:rdp,invalid,,,\n",
        "rdp://LAB%5Cname@pc:9000,,,,\nvnc://desk:3,,,,\n",
        "ssh://a%20b@[2001:db8::4]:2222,,,,\nrelay,,2200ms,,\n",
        "my_alias,,,,\nserver:70000,,,,\n00:11:22:33:44:55,,,,\na@b@c@d@e,,,,\n",
    )).unwrap();
    assert_eq!((result.stats.parsed, result.stats.imported, result.stats.skipped), (12, 8, 4));
    let entries = result.hosts.iter().map(|h| (
        h.hostname.as_str(), h.username.as_str(), h.port.unwrap(), h.protocol.as_ref().unwrap().as_str(),
    )).collect::<Vec<_>>();
    assert_eq!(entries, [
        ("gate.example", "deploy", 2222, "ssh"),
        ("node", "ops", 23, "telnet"),
        ("x", "user", 1234, "ssh"),
        ("worker", "", 3389, "rdp"),
        ("pc", "name", 9000, "rdp"),
        ("desk", "", 5903, "vnc"),
        ("[2001:db8::4]", "a%20b", 2222, "ssh"),
        ("relay", "", 2200, "ssh"),
    ]);
    assert_eq!(result.hosts[0].tags, ["a|b", "c"]);
    assert_eq!(result.hosts[4].rdp_config.as_ref().unwrap().domain.as_deref(), Some("LAB"));
    assert_eq!(result.hosts[5].vnc_config.as_ref().unwrap().port, Some(5903));
    assert_eq!(result.warnings.len(), 4);
    assert!(result.warnings[0].starts_with("CSV row 10: invalid hostname value"));
}

#[test]
fn csv_jump_zero_port_rejects_the_chain_and_drops_new_inline_hops() {
    let result = CsvImporter.import_str(concat!(
        "Hostname,ProxyJump\napp,\"one,ops@jump:0\"\n",
        "app2,ops@edge:2222tail\napp3,ops@[::1]:2233tail\n",
        "app4,ssh://alice@[2001:db8::9]:2244\napp5,2001:db8::8\napp6,bad host\n",
    )).unwrap();
    assert_eq!((result.stats.parsed, result.stats.imported, result.stats.skipped), (6, 9, 0));
    assert!(result.hosts.iter().all(|h| h.hostname != "one"));
    for i in [0, 4, 5] {
        assert!(result.hosts[i].host_chain.is_none());
    }
    for (i, name, port) in [(1, "edge", 2222), (2, "::1", 2233), (3, "[2001:db8::9]", 2244)] {
        let jump = &result.hosts[5 + i];
        assert_eq!(jump.hostname, name);
        assert_eq!(jump.port, Some(port));
        assert_eq!(result.hosts[i].host_chain.as_ref().unwrap().host_ids, [jump.id.clone()]);
    }
    assert!(result.warnings[0].contains("CSV row 2: ProxyJump hop \"ops@jump:0\" was ignored"));
}

#[test]
fn csv_jump_matches_unicode_user_and_label_before_inline_validation() {
    let result = CsvImporter.import_str(
        "Label,Hostname,Username,ProxyJump\nÜber,relay.example,Éva,\nTarget,dest.example,,éVA@über\n",
    ).unwrap();
    assert_eq!(result.hosts.len(), 2);
    assert!(result.warnings.is_empty());
    assert_eq!(result.hosts[1].host_chain.as_ref().unwrap().host_ids, [result.hosts[0].id.clone()]);
}

#[test]
fn csv_jump_literal_marker_is_not_decoded_as_a_second_route() {
    let result = CsvImporter.import_str(concat!(
        "Hostname,ProxyJump\n",
        "app,__netcatty_csv_proxyjump_v1__:__netcatty_csv_proxyjump_v1__%3Ajump\n",
        "other,__netcatty_csv_proxyjump_v1__:valid\n",
    )).unwrap();
    assert_eq!(result.hosts.len(), 3);
    assert!(result.hosts[0].host_chain.is_none());
    assert!(result.warnings[0].contains("__netcatty_csv_proxyjump_v1__:jump"));
    assert_eq!(result.hosts[2].hostname, "valid");
    assert_eq!(result.hosts[1].host_chain.as_ref().unwrap().host_ids, [result.hosts[2].id.clone()]);
}

#[test]
fn csv_target_ssh_aliases_depend_on_the_field() {
    let result = CsvImporter.import_str(concat!(
        "Hostname,Protocol\nserver:ssh-2,\nserver ssh-2,\nbox:SSH2,\n",
        "dns:23 ssh2,\nssh-2://user@alias,\nnode,ssh-2\n",
    )).unwrap();
    assert_eq!(result.stats.skipped, 2);
    assert_eq!(result.hosts.iter().map(|h| (h.hostname.as_str(), h.port)).collect::<Vec<_>>(),
        [("box", Some(22)), ("dns", Some(23)), ("alias", Some(22)), ("node", Some(22))]);
}

#[test]
fn csv_proxy_invalid_authorities_warn_without_exposing_credentials_or_forcing_direct() {
    for value in [
        "http://user@x@proxy:80",
        "http://:pass@host:80",
        "http://name:bad?secret@host:80",
        "http://[]:80",
        "http://host]:80",
        "http://host:+80",
        "DIRECT",
    ] {
        let csv = format!("Hostname,Proxy\ntest,{value}\n");
        let result = CsvImporter.import_str(&csv).unwrap();
        assert!(result.hosts[0].proxy_config.is_none(), "{value}");
        assert_ne!(result.hosts[0].direct_proxy, Some(true));
        assert_eq!(result.warnings, [
            "CSV row 2: Proxy was ignored because it is not a valid http://, socks5://, or command:// value."
        ]);
    }
}

#[test]
fn csv_proxy_decodes_credentials_independently_and_keeps_malformed_components_intact() {
    let result = CsvImporter
        .import_str(
            "Hostname,Proxy\na,http://%41%XX:abc%20%FF@host:80\nb,socks5://user%40ops:%20%20@[::1]:1080\n",
        )
        .unwrap();
    assert!(result.warnings.is_empty());
    let a = result.hosts[0].proxy_config.as_ref().unwrap();
    assert_eq!(a.username.as_deref(), Some("%41%XX"));
    assert_eq!(a.password.as_deref(), Some("abc%20%FF"));
    let b = result.hosts[1].proxy_config.as_ref().unwrap();
    assert_eq!(b.username.as_deref(), Some("user@ops"));
    assert_eq!(b.password.as_deref(), Some("  "));
    assert_eq!(b.host, "::1");
}

#[test]
fn csv_local_shell_partially_invalid_fields_keep_distinct_sessions_and_launch_settings() {
    let mut csv = String::from("Label,Hostname,Protocol,LocalShell\n");
    for (label, spec) in [
        ("PowerShell", r#"{"os":"windows","shell":"pwsh.exe","shellName":"PowerShell","shellArgs":["ok",3],"shellIcon":3,"startDir":"C:/dev"}"#),
        ("CMD", r#"{"os":"windows","shell":"cmd.exe","shellName":"CMD","shellArgs":"/K"}"#),
        ("Linux", r#"{"os":"linux"}"#),
    ] {
        csv.push_str(&format!("{label},localhost,local,{}\n", csv_escape(spec)));
    }
    let imported = CsvImporter.import_str(&csv).unwrap();
    assert!(imported.warnings.is_empty());
    let hosts = &imported.hosts;
    assert_eq!(hosts.len(), 3);
    assert_eq!(hosts[0].os, "windows");
    assert_eq!(hosts[0].local_shell.as_deref(), Some("pwsh.exe"));
    assert_eq!(hosts[0].local_shell_name.as_deref(), Some("PowerShell"));
    assert_eq!(hosts[0].local_start_dir.as_deref(), Some("C:/dev"));
    assert!(hosts[0].local_shell_args.is_none());
    assert!(hosts[0].local_shell_icon.is_none());
    assert_eq!(hosts[1].local_shell.as_deref(), Some("cmd.exe"));
    assert!(hosts[1].local_shell_args.is_none());
    assert_eq!(hosts[2].os, "linux");
    let round_trip = CsvImporter.import_str(&CsvImporter.export_hosts(hosts).unwrap()).unwrap();
    assert_eq!(round_trip.hosts.len(), 3);
    assert_eq!(round_trip.hosts[0].local_start_dir.as_deref(), Some("C:/dev"));
}

#[test]
fn csv_local_shell_validates_remote_rows_without_applying_shell_or_trimming_passwords() {
    let csv = format!(
        "Hostname,Protocol,LocalShell,Password\nother,ssh,{},\"  \"\nbox,ssh,{},\n",
        csv_escape(r#"{"shellArgs":[null]}"#),
        csv_escape(r#"{"os":"windows","shell":"ignored"}"#),
    );
    let imported = CsvImporter.import_str(&csv).unwrap();
    assert_eq!(imported.warnings, [
        "CSV row 2: LocalShell was ignored because it is not a valid encoded local-shell value."
    ]);
    assert_eq!(imported.hosts[1].os, "linux");
    assert!(imported.hosts[1].local_shell.is_none());
    assert_eq!(imported.hosts[0].password.as_deref(), Some("  "));
    assert!(imported.hosts[1].password.is_none());
    let exported = CsvImporter.export_hosts(&imported.hosts).unwrap();
    let restored = CsvImporter.import_str(&exported).unwrap();
    assert_eq!(restored.hosts[0].password.as_deref(), Some("  "));
}

#[test]
fn vault_csv_template_matches_electron_bytes_and_imports_the_three_examples() {
    use sha2::{Digest, Sha256};

    // Raw UTF-8 results of getVaultCsvTemplate at Electron 3ff1dc911.
    for (examples, size, digest) in [
        (false, 137, "ddf54d4ca3727849903a072a63472fc81b0d5cd851784a8746d08f31bd3f173d"),
        (true, 422, "22da79cbb21ad01b543707c33adb2f104dd0e57d1e3a30dd94313d8f320f3aac"),
    ] {
        let csv = get_vault_csv_template(examples);
        assert_eq!(csv.len(), size);
        assert_eq!(format!("{:x}", Sha256::digest(csv.as_bytes())), digest);
        let parsed = CsvImporter.import_str(&csv).unwrap();
        assert!(parsed.warnings.is_empty());
        assert_eq!(parsed.hosts.len(), if examples { 3 } else { 0 });
        if examples {
            assert_eq!(parsed.hosts[0].tags, ["dev", "web"]);
            assert_eq!(parsed.hosts[0].proxy_config.as_ref().unwrap().port, 1080);
            assert_eq!(parsed.hosts[2].port, Some(4567));
        }
    }
}

#[test]
fn csv_draft_defaults_tags_and_protocol_suffixes_follow_vault_import() {
    let parsed = CsvImporter.import_str(concat!(
        "Hostname,Protocol,Tags,SSHInputCompatibility\n",
        "rdp://LAB%5Calice@box,,\"测试;测试，Blue,blue;Blue\",true\n",
        "rdp://LAB%5Calice@other:rdp,,,\n",
        "server,ssh,,true\n",
        "screen,vnc,,true\n",
        "router,telnet,,\n",
        "localhost,local,,\n",
    )).unwrap();
    assert_eq!(parsed.hosts.len(), 6);
    let desktop = &parsed.hosts[0];
    assert_eq!(desktop.tags, ["测试", "Blue", "blue"]);
    assert_eq!(desktop.rdp_config.as_ref().unwrap().domain.as_deref(), Some("LAB"));
    assert_eq!(parsed.hosts[1].rdp_config.as_ref().unwrap().domain, None);
    for h in &parsed.hosts {
        let rdp = h.rdp_config.is_some();
        assert_eq!(h.os, if rdp { "windows" } else { "linux" });
        assert_eq!(h.os_override.as_deref(), Some(if rdp { "windows" } else { "auto" }));
        assert_eq!(h.ssh_input_compatibility, Some(h.hostname == "server"));
    }
}

#[test]
fn csv_jump_validates_only_new_inline_drafts_and_rolls_back_the_rejected_chain() {
    let result = CsvImporter.import_str(concat!(
        "Hostname,Username,ProxyJump\n",
        "app,,\"bastion,ssh://ops@relay:0\"\n",
        "broken,,\"ops\nfoo@relay\"\n",
        "valid,,ops @ relay:2222\n",
        "known,ops,\n",
        "linked,,ssh://ops@known:0\n",
    )).unwrap();
    assert_eq!((result.stats.parsed, result.stats.imported), (5, 6));
    assert!(result.hosts[..2].iter().all(|h| h.host_chain.is_none()));
    let relay = &result.hosts[5];
    assert_eq!(relay.hostname, "relay");
    assert_eq!(relay.label, "relay");
    assert_eq!(relay.username, "ops");
    assert_eq!(relay.port, Some(2222));
    for (index, target) in [(2, relay), (4, &result.hosts[3])] {
        assert_eq!(result.hosts[index].host_chain.as_ref().unwrap().host_ids, [target.id.clone()]);
    }
    assert_eq!(result.warnings.len(), 3);
    assert!(result.warnings[0].starts_with("CSV row 2: ProxyJump hop"));
    assert!(result.warnings[1].starts_with("CSV row 3: ProxyJump hop"));
}

#[test]
fn csv_validates_drafts_before_merging_and_preserves_multiline_notes_and_passwords() {
    for (field, value, name) in [
        ("Label", "one\ntwo", "label"),
        ("Username", "one\0two", "username"),
        ("KeyPath", "__netcatty_csv_keypath_v1__:one%0Dtwo", "keyPath"),
    ] {
        let csv = format!("Hostname,{field}\napp,\napp,\"{value}\"\n");
        assert!(matches!(CsvImporter.import_str(&csv), Err(DomainError::Import(reason))
            if reason == format!("{name} must not contain line breaks or null bytes.")));
    }
    let accepted = CsvImporter.import_str("Hostname,Notes,Password\napp,\"a\nb\",\"c\nd\"\n").unwrap();
    assert_eq!(accepted.hosts[0].notes.as_deref(), Some("a\nb"));
    assert_eq!(accepted.hosts[0].password.as_deref(), Some("c\nd"));
}

#[test]
fn csv_import_trims_field_boms_without_changing_credentials() {
    let parsed = CsvImporter
        .import_str(concat!(
            "Hostname,Port,Username,Label,Tags,Groups,Notes,Proxy,Protocol,Password,KeyPath,Passphrase\n",
            "\u{feff}\n",
            "\u{feff}gw,\u{feff}2201,\u{feff}ops,\u{feff}prod,\u{feff}blue;\u{feff}red,",
            "\u{feff}Ops/\u{feff}Main,\u{feff}hello,\u{feff}direct,\u{feff}telnet,\u{feff}demo,,\n",
            "server,,,,,,,,ssh,,\u{feff}~/.ssh/id,\u{feff} pass \n",
        ))
        .unwrap();
    assert_eq!(parsed.stats.parsed, 2);
    let h = &parsed.hosts[0];
    assert_eq!(h.hostname, "gw");
    assert_eq!(h.port, Some(2201));
    assert_eq!(h.username, "ops");
    assert_eq!(h.label, "prod");
    assert_eq!(h.tags, ["blue", "red"]);
    assert_eq!(h.group.as_deref(), Some("Ops/Main"));
    assert_eq!(h.notes.as_deref(), Some("hello"));
    assert_eq!(h.direct_proxy, Some(true));
    assert_eq!(h.protocol.as_ref().unwrap().as_str(), "telnet");
    assert_eq!(h.password.as_deref(), Some("\u{feff}demo"));
    assert_eq!(parsed.csv_passphrases, vec![("~/.ssh/id".into(), "\u{feff} pass ".into())]);
}

#[test]
fn csv_export_trims_route_fields_and_skips_bom_only_key_paths() {
    let host = |fields: serde_json::Value| -> Host {
        let mut value = serde_json::to_value(Host::default()).unwrap();
        value.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    };
    let hosts = [
        host(serde_json::json!({
            "id":"hop", "hostname":"\u{feff}[2001:db8::1]\u{feff}", "username":"\u{feff}ops\u{feff}", "port":2222
        })),
        host(serde_json::json!({
            "id":"target", "hostname":"srv", "hostChain":{"hostIds":["hop"]},
            "identityFilePaths":["\u{feff}", "\u{feff} ~/.ssh/id \u{feff}"],
            "proxyConfig":{"type":"http", "username":"\u{feff}", "password":"no-export",
                           "host":"\u{feff}proxy.test\u{feff}", "port":80}
        })),
        host(serde_json::json!({
            "id":"rdp", "hostname":"desk", "username":"alice", "protocol":"rdp",
            "rdpConfig":{"domain":"\u{feff}LAB\u{feff}", "port":3344}
        })),
    ];
    let phrases = BTreeMap::from([("~/.ssh/id".into(), "\u{feff} phrase ".into())]);
    let report = export_csv_with_stats(&hosts, &[], &[], &[], &[], &phrases);
    assert!(!report.text.contains("no-export"));
    let data = rows(&report.text);
    assert_eq!(&data[2][9..13], ["~/.ssh/id", "\u{feff} phrase ", "http://proxy.test:80", "ops@[2001:db8::1]:2222"]);
    assert_eq!(&data[3][6..8], ["3344", "LAB\\alice"]);
}
