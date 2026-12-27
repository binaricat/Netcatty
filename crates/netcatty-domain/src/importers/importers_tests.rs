use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        KeyCategory, KeySource, KeyType, Note, PortForwardRule, PortForwardStatus,
        PortForwardType, RemoteDesktopCert, SnippetKind,
    };

    fn moba_ssh_session(hostname: &str, port: u16, username: &str) -> String {
        format!(
            "#109#0%{hostname}%{port}%{username}%%-1%-1%%%%%0%0%0%%%-1%0%0%0%%1080%%0%0%1%#MobaFont%10%0%0%-1#0# #-1"
        )
    }

    #[test]
    fn mobaxterm_crypto_vectors_match_electron() {
        // HyperSine published master-password AES-256-CFB8 vectors
        assert_eq!(
            decrypt_moba_stored_secret(MobaStoredSecretInput {
                ciphertext: "1du11XKQBOxud/FWh4ouWA==",
                master_password: Some("12345678"),
                ..Default::default()
            })
            .as_deref(),
            Some("Lw3+cZ2s.w@U@f]U")
        );
        assert_eq!(
            decrypt_moba_stored_secret(MobaStoredSecretInput {
                ciphertext: "0XROpGmLAYVx",
                master_password: Some("12345678"),
                ..Default::default()
            })
            .as_deref(),
            Some("HyperSine")
        );

        // v25 random-IV alt-base64 format (`_@<16-byte-IV>...`)
        assert_eq!(
            decrypt_moba_stored_secret(MobaStoredSecretInput {
                ciphertext: "_@ABCDEFGHIJKLMNOPQR_zkCyQ8s2M6aGLvG_3AB",
                master_password: Some("netcatty-master"),
                ..Default::default()
            })
            .as_deref(),
            Some("imported-secret")
        );

        // Leading/trailing whitespace preserved in master password
        assert_eq!(
            decrypt_moba_stored_secret(MobaStoredSecretInput {
                ciphertext: "8rIS+eYGJUNxJGMm7Q==",
                master_password: Some(" 12345678"),
                ..Default::default()
            })
            .as_deref(),
            Some("spaced-secret")
        );
        assert_eq!(
            decrypt_moba_stored_secret(MobaStoredSecretInput {
                ciphertext: "8rIS+eYGJUNxJGMm7Q==",
                master_password: Some("12345678"),
                ..Default::default()
            }),
            None
        );

        // Wrong master passwords rejected
        for wrong in ["wrong-password", "wrong0", "wrong25", "x", "0"] {
            assert_eq!(
                decrypt_moba_stored_secret(MobaStoredSecretInput {
                    ciphertext: "1du11XKQBOxud/FWh4ouWA==",
                    master_password: Some(wrong),
                    ..Default::default()
                }),
                None,
                "wrong={wrong}"
            );
            assert_eq!(
                decrypt_moba_stored_secret(MobaStoredSecretInput {
                    ciphertext: "0XROpGmLAYVx",
                    master_password: Some(wrong),
                    ..Default::default()
                }),
                None,
                "wrong={wrong}"
            );
        }

        // Weak SessionP and connection ciphers
        let sp_key = craft_moba_session_p_key("165821882556840");
        assert_eq!(
            decrypt_moba_weak_cipher(
                "bSj4VWbHezNH3tTY9Nil2RzJX57p7/S6KqMw8VsiT/WH+I8p03pqnInAu",
                &sp_key
            )
            .and_then(|b| decode_moba_plaintext(&b))
            .as_deref(),
            Some("HyperSine")
        );
        let conn_key =
            craft_moba_connection_key("DoubleSine", "ShadowSurface", "root", "45.32.110.171");
        assert_eq!(
            decrypt_moba_weak_cipher(
                "F0+wuBvbe9qPW6ypiOeYHTHhKdShRc/nXaM1Ky1jeTfw46TzQoSesX9buGm0WW36yP4lhH70ZCHZpEo4wLJhIl1",
                &conn_key
            )
            .and_then(|b| decode_moba_plaintext(&b))
            .as_deref(),
            Some("Lw3+cZ2s.w@U@f]U")
        );

        // Plaintext NUL and invalid UTF-8 checks
        assert_eq!(
            decode_moba_plaintext(&[0x4d, 0x29, 0x38, 0x25, 0x00, 0x72, 0x33, 0x8a, 0xa8]),
            None
        );
        assert_eq!(
            decode_moba_plaintext(&[0x48, 0x69, 0x00, 0x00]).as_deref(),
            Some("Hi")
        );
        assert_eq!(
            decode_moba_plaintext(&[0xd7, 0xf4, 0x5f, 0xb8, 0x77, 0xf9, 0x9c, 0xc9, 0x40]),
            None
        );
    }

    #[test]
    fn mobaxterm_import_sessions_passwords_rdp_vnc_and_warnings() {
        // 1. Standard sessions + <default> user + SubRep groups
        let basic = [
            "[Bookmarks]",
            "SubRep=",
            "ImgNum=42",
            &format!("root-server={}", moba_ssh_session("root.example.com", 22, "<default>")),
            "",
            "[Bookmarks_1]",
            "SubRep=Production\\Linux",
            "ImgNum=41",
            &format!("web-server={}", moba_ssh_session("10.0.0.20", 2222, "deploy")),
        ]
        .join("\n");
        let basic_res = MobaXtermImporter.import_str(&basic).unwrap();
        assert_eq!(basic_res.hosts.len(), 2);
        assert_eq!(basic_res.hosts[0].username, "");
        assert_eq!(basic_res.hosts[0].group, None);
        assert_eq!(basic_res.hosts[1].username, "deploy");
        assert_eq!(basic_res.hosts[1].port, Some(2222));
        assert_eq!(basic_res.hosts[1].group.as_deref(), Some("Production/Linux"));
        assert_eq!(basic_res.groups, vec!["Production/Linux"]);

        // 2. Path-based groups when SubRep is absent (legacy format)
        let legacy = "[Bookmarks]\nLegacy\\server=deploy@legacy.example.com:2222#ssh\n";
        let legacy_res = MobaXtermImporter.import_str(legacy).unwrap();
        assert_eq!(legacy_res.hosts.len(), 1);
        assert_eq!(legacy_res.hosts[0].label, "server");
        assert_eq!(legacy_res.hosts[0].group.as_deref(), Some("Legacy"));
        assert_eq!(legacy_res.hosts[0].hostname, "legacy.example.com");
        assert_eq!(legacy_res.hosts[0].port, Some(2222));
        assert_eq!(legacy_res.hosts[0].username, "deploy");

        // 3. Incomplete / unsupported session records warn & skip safely
        let incomplete = [
            "[Bookmarks]",
            "SubRep=",
            "ImgNum=42",
            "short=#109#0%short.example.com",
            "missing-host=#109#0",
            "missing-type=#109#",
            "unsupported=#91#4",
        ]
        .join("\n");
        let inc_res = MobaXtermImporter.import_str(&incomplete).unwrap();
        assert_eq!(inc_res.hosts.len(), 1);
        assert_eq!(inc_res.hosts[0].hostname, "short.example.com");
        assert_eq!(inc_res.hosts[0].port, Some(22));
        assert_eq!(inc_res.warnings.len(), 3);

        // 4. Master-password full config export ([Sesspass], [Passwords], [Credentials])
        let full = [
            "[Misc]",
            "SessionP=165821882556840",
            "[Sesspass]",
            "Administrator@WIN=dummy",
            "[Passwords]",
            "deploy@10.0.0.20=1du11XKQBOxud/FWh4ouWA==",
            "[Credentials]",
            "prod=root:0XROpGmLAYVx",
            "[Bookmarks]",
            "SubRep=",
            "ImgNum=42",
            &format!("web-server={}", moba_ssh_session("10.0.0.20", 2222, "deploy")),
            &format!("root-server={}", moba_ssh_session("root.example.com", 22, "root")),
        ]
        .join("\n");

        let ok_full = MobaXtermImporter
            .import_with_master_password(&full, Some("12345678"))
            .unwrap();
        let web = ok_full.hosts.iter().find(|h| h.label == "web-server").unwrap();
        let root = ok_full.hosts.iter().find(|h| h.label == "root-server").unwrap();
        assert_eq!(web.password.as_deref(), Some("Lw3+cZ2s.w@U@f]U"));
        assert_eq!(web.save_password, Some(true));
        assert_eq!(root.password.as_deref(), Some("HyperSine"));
        assert!(ok_full.warnings.is_empty());

        // Wrong master password aborts without attaching garbage
        for bad in ["wrong0", "wrong25", "wrong-password"] {
            let bad_res = MobaXtermImporter
                .import_with_master_password(&full, Some(bad))
                .unwrap();
            assert_eq!(bad_res.hosts.len(), 2);
            assert!(bad_res.hosts.iter().all(|h| h.password.is_none()));
            assert!(bad_res
                .warnings
                .iter()
                .any(|w| w.contains("master password")));
        }

        // Missing master password with [Sesspass] warns & leaves sessions intact
        let no_pw = MobaXtermImporter.import_str(&full).unwrap();
        assert_eq!(no_pw.hosts.len(), 2);
        assert!(no_pw.hosts.iter().all(|h| h.password.is_none()));
        assert!(no_pw
            .warnings
            .iter()
            .any(|w| w.contains("master password")));

        // Leading space in master password is preserved
        let spaced = [
            "[Sesspass]",
            "Administrator@WIN=dummy",
            "[Passwords]",
            "deploy@10.0.0.20=8rIS+eYGJUNxJGMm7Q==",
            "[Bookmarks]",
            "SubRep=",
            "ImgNum=42",
            &format!("web-server={}", moba_ssh_session("10.0.0.20", 2222, "deploy")),
        ]
        .join("\n");
        let spaced_res = MobaXtermImporter
            .import_with_master_password(&spaced, Some(" 12345678"))
            .unwrap();
        assert_eq!(
            spaced_res.hosts[0].password.as_deref(),
            Some("spaced-secret")
        );

        // 5. RDP (type 4) and VNC (type 5) with rdp:/vnc: passwords & numeric flag filtering
        let rdp_vnc = [
            "[Sesspass]",
            "Administrator@WIN=dummy",
            "[Passwords]",
            "rdp3390:CORP\\Administrator@10.0.1.10=ENfd6SW9SeM=",
            "vnc5901:10.0.1.20=FL/QgO/7MVY=",
            "[Bookmarks]",
            "SubRep=Desktops",
            "ImgNum=42",
            "Win Server=#91#4%10.0.1.10%3390%CORP\\Administrator%0%0%0%-1#",
            "Linux VNC=#107#5%10.0.1.20%5901%-1%0#",
        ]
        .join("\n");
        let rv_res = MobaXtermImporter
            .import_with_master_password(&rdp_vnc, Some("moba-master-pass"))
            .unwrap();
        assert_eq!(rv_res.hosts.len(), 2);
        let rdp = rv_res
            .hosts
            .iter()
            .find(|h| h.protocol == Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp)))
            .unwrap();
        let vnc = rv_res
            .hosts
            .iter()
            .find(|h| h.protocol == Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Vnc)))
            .unwrap();
        assert_eq!(rdp.port, Some(3390));
        assert_eq!(rdp.username, "Administrator");
        assert_eq!(
            rdp.rdp_config.as_ref().and_then(|c| c.domain.as_deref()),
            Some("CORP")
        );
        assert_eq!(rdp.os, "windows");
        assert_eq!(rdp.password.as_deref(), Some("rdp-pass"));
        assert_eq!(rdp.auth_method, Some(HostAuthMethod::Password));

        assert_eq!(vnc.port, Some(5901));
        assert_eq!(vnc.username, "");
        assert_eq!(vnc.password.as_deref(), Some("vnc-pass"));
        assert_eq!(vnc.auth_method, Some(HostAuthMethod::Password));

        // 6. PasswordsInRegistry=1 without ciphertexts warns
        let reg_only = [
            "[Misc]",
            "PasswordsInRegistry=1",
            "[Bookmarks]",
            "SubRep=",
            "ImgNum=42",
            &format!("srv={}", moba_ssh_session("10.0.0.1", 22, "root")),
        ]
        .join("\n");
        let reg_res = MobaXtermImporter.import_str(&reg_only).unwrap();
        assert_eq!(reg_res.hosts.len(), 1);
        assert!(reg_res
            .warnings
            .iter()
            .any(|w| w.contains("Windows registry")));
    }

    #[test]
    fn finalshell_crypto_and_import_match_electron() {
        let make_conn = |pw: &str| {
            serde_json::json!({
                "name": "Synthetic FinalShell",
                "host": "synthetic.example.test",
                "port": 2222,
                "user_name": "tester",
                "conection_type": 100,
                "password": pw,
                "description": "Prod node"
            })
            .to_string()
        };

        // 1. Decrypt synthetic ASCII password & letter-number-dot password & negative head[0]
        let r1 = FinalShellImporter
            .import_str(&make_conn("AxI0VngLIjjT7Tqj1g+7ncTd2V2/FtHYXIzBwBxROTM="))
            .unwrap();
        assert_eq!(r1.hosts.len(), 1);
        assert_eq!(r1.hosts[0].password.as_deref(), Some("synthetic-secret"));
        assert_eq!(r1.hosts[0].notes.as_deref(), Some("Prod node"));
        assert_eq!(r1.hosts[0].port, Some(2222));
        assert!(r1.warnings.is_empty());

        let r2 = FinalShellImporter
            .import_str(&make_conn("BckRWJAXTceq4meQSu7nj2WULgDD9v50"))
            .unwrap();
        assert_eq!(r2.hosts[0].password.as_deref(), Some("Alpha9.beta2026"));
        assert!(r2.warnings.is_empty());

        assert_eq!(
            decode_finalshell_password("yAoUHigPMjzT1MiwDESr1UtKprZK0Vw7").as_deref(),
            Some("neg-head0-ok")
        );

        // 2. Damaged ciphertext skips password and warns
        let damaged = "Aik/VWsdM0ljdkmIDn+Oru2x2We598pfJAiDs1N6ruAA";
        let r_dmg = FinalShellImporter.import_str(&make_conn(damaged)).unwrap();
        assert_eq!(r_dmg.hosts.len(), 1);
        assert_eq!(r_dmg.hosts[0].password, None);
        assert!(r_dmg.warnings.iter().any(|w| w.contains("decrypt")));

        // 3. Empty password accepted without warning
        let r_empty = FinalShellImporter.import_str(&make_conn("")).unwrap();
        assert_eq!(r_empty.hosts.len(), 1);
        assert_eq!(r_empty.hosts[0].password, None);
        assert!(r_empty.warnings.is_empty());

        // 4. Control character U+0085 rejected
        let r_ctrl = FinalShellImporter
            .import_str(&make_conn("BBowRlwfNUu+XISixOnisbGwW+yqQG+5oJW8kqetBWs="))
            .unwrap();
        assert_eq!(r_ctrl.hosts.len(), 1);
        assert_eq!(r_ctrl.hosts[0].password, None);
        assert!(r_ctrl.warnings.iter().any(|w| w.contains("decrypt")));

        // 5. Non-SSH conection_type skipped with warning
        let non_ssh = serde_json::json!({
            "name": "RDP",
            "host": "windows.example.com",
            "port": 3389,
            "user_name": "Administrator",
            "conection_type": 1
        })
        .to_string();
        let r_non_ssh = FinalShellImporter.import_str(&non_ssh).unwrap();
        assert!(r_non_ssh.hosts.is_empty());
        assert!(r_non_ssh
            .warnings
            .iter()
            .any(|w| w.contains("unsupported connection type")));

        // 6. UTF-8 BOM and null/missing user_name accepted; JSON array rejected
        let bom_json =
            "\u{feff}{\"host\":\"bom.example.com\",\"conection_type\":100,\"user_name\":null}";
        let r_bom = FinalShellImporter.import_str(bom_json).unwrap();
        assert_eq!(r_bom.hosts.len(), 1);
        assert_eq!(r_bom.hosts[0].hostname, "bom.example.com");
        assert_eq!(r_bom.hosts[0].username, "");
        assert!(FinalShellImporter.import_str("[{}]").is_err());
    }

    #[test]
    fn netcatty_json_export_vault_bundles_all_12_collections_matching_electron() {
        let mut payload = SyncPayload::default();
        payload.monitor_panels = Some(vec![serde_json::json!({"id": "mp-1", "title": "Prod"})]);
        payload.hosts.push(Host {
            id: "h-1".into(),
            label: "Edge".into(),
            hostname: "10.0.0.1".into(),
            ..Default::default()
        });
        payload.keys.push(SshKey {
            id: "k-1".into(),
            label: "Key".into(),
            key_type: KeyType::Ed25519,
            key_size: None,
            private_key: "PRIVATE".into(),
            public_key: Some("PUBLIC".into()),
            certificate: None,
            passphrase: None,
            save_passphrase: None,
            source: KeySource::Imported,
            category: KeyCategory::Key,
            created: 10,
            file_path: None,
            order: None,
            extras: BTreeMap::new(),
        });
        payload.identities.push(Identity {
            id: "id-1".into(),
            label: "Ops".into(),
            username: "ops".into(),
            domain: None,
            auth_method: crate::models::IdentityAuthMethod::Password,
            password: Some("pw".into()),
            key_id: None,
            created: 20,
            order: None,
            extras: BTreeMap::new(),
        });
        payload.proxy_profiles.push(ProxyProfile {
            id: "pp-1".into(),
            label: "Socks".into(),
            config: ProxyConfig {
                kind: ProxyType::Socks5,
                host: "127.0.0.1".into(),
                port: 1080,
                command: None,
                identity_id: None,
                username: None,
                password: None,
                extras: BTreeMap::new(),
            },
            created_at: 30,
            updated_at: None,
            order: None,
            extras: BTreeMap::new(),
        });
        payload.snippets.push(Snippet {
            id: "sn-1".into(),
            label: "Ping".into(),
            command: "ping -c1 1.1.1.1".into(),
            tags: None,
            package: Some("Net".into()),
            targets: None,
            target_groups: None,
            targets_all_hosts: None,
            shortkey: None,
            no_auto_run: None,
            multi_line_run_mode: None,
            order: None,
            kind: Some(SnippetKind::Snippet),
            language: None,
            description: None,
            trigger: None,
            trigger_pattern: None,
            extras: BTreeMap::new(),
        });
        payload.custom_groups.push("Prod".into());
        payload.snippet_packages.push("Net".into());
        payload.notes.push(Note {
            id: "n-1".into(),
            title: "Runbook".into(),
            content: "# Ops".into(),
            group: Some("Runbooks".into()),
            tags: None,
            linked_host_ids: None,
            created_at: 40,
            updated_at: 40,
            order: Some(0),
            is_pinned: None,
            extras: BTreeMap::new(),
        });
        payload.note_groups.push("Runbooks".into());
        payload.known_hosts.push(KnownHost {
            id: "kh-1".into(),
            hostname: "10.0.0.1".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            public_key: "ssh-ed25519 AAAA".into(),
            fingerprint: None,
            discovered_at: 50,
            last_seen: None,
            converted_to_host_id: None,
            order: None,
            extras: BTreeMap::new(),
        });
        payload.group_configs.push(GroupConfig {
            path: "Prod".into(),
            ..Default::default()
        });
        payload.port_forwarding_rules.push(PortForwardRule {
            id: "pf-1".into(),
            label: "PF".into(),
            order: None,
            kind: PortForwardType::Local,
            local_port: 8080,
            bind_address: "127.0.0.1".into(),
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(80),
            host_id: Some("h-1".into()),
            auto_start: None,
            auto_reconnect: None,
            status: PortForwardStatus::Inactive,
            error: None,
            created_at: 60,
            last_used_at: None,
            extras: BTreeMap::new(),
        });
        payload.remote_desktop_certs.push(RemoteDesktopCert {
            id: "rd-1".into(),
            hostname: "win.local".into(),
            port: 3389,
            protocol: "rdp".into(),
            subject: "CN=win".into(),
            fingerprint_sha256: "abc".into(),
            trusted_at: 70,
            expires_at: None,
            extras: BTreeMap::new(),
        });

        let json_str = export_vault_json(&payload).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        let obj = parsed.as_object().unwrap();
        for key in [
            "monitorPanels",
            "hosts",
            "keys",
            "identities",
            "proxyProfiles",
            "snippets",
            "customGroups",
            "snippetPackages",
            "notes",
            "noteGroups",
            "knownHosts",
            "groupConfigs",
        ] {
            assert!(obj.contains_key(key), "missing exportData key {key}");
            assert_eq!(obj[key].as_array().unwrap().len(), 1, "key={key}");
        }
        assert_eq!(obj.len(), 12);

        // Host-only API remains compatible & includes all 12 collections
        let host_only = NetcattyJsonImporter.export_hosts(&payload.hosts).unwrap();
        let host_only_obj: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&host_only).unwrap();
        assert_eq!(host_only_obj.len(), 12);
        assert_eq!(host_only_obj["hosts"].as_array().unwrap().len(), 1);
        assert!(host_only_obj["knownHosts"].as_array().unwrap().is_empty());
        assert!(host_only_obj["monitorPanels"].as_array().unwrap().is_empty());

        let restored = crate::storage::import_official_netcatty_backup(&json_str, None).unwrap();
        assert_eq!(restored.hosts.len(), 1);
        assert_eq!(restored.keys.len(), 1);
        assert_eq!(restored.identities.len(), 1);
        assert_eq!(restored.proxy_profiles.len(), 1);
        assert_eq!(restored.snippets.len(), 1);
        assert_eq!(restored.custom_groups, vec!["Prod"]);
        assert_eq!(restored.snippet_packages, vec!["Net"]);
        assert_eq!(restored.notes.len(), 1);
        assert_eq!(restored.note_groups, vec!["Runbooks"]);
        assert_eq!(restored.known_hosts.len(), 1);
        assert_eq!(restored.group_configs.len(), 1);
        assert_eq!(restored.monitor_panels.as_ref().map(Vec::len), Some(1));
    }
}

#[test]
fn putty_registry_import_matches_electron_sessions_ports_and_escaped_users() {
    let raw = r#"[hkey_local_machine\software\simontatham\putty\sessions\Lab%20Shell]
"HostName"="router"
"UserName"="ACME\\qa"
"Protocol"="telnet"
"PortNumber"=dword:00000000
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Bad%20%FF]
"HostName"="sshbox"
"PortNumber"=dword:ff
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Screen]
"HostName"="screen"
"Protocol"="rdp"
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Default%20Settings]
"HostName"="saved"
"#;
    let result = PuttyRegImporter.import_str(raw).unwrap();
    assert_eq!((result.stats.parsed, result.stats.imported, result.stats.skipped), (4, 3, 1));
    assert_eq!(result.hosts[0].label, "Lab Shell");
    assert_eq!(result.hosts[0].username, r"ACME\qa");
    assert_eq!(result.hosts[0].port, Some(23));
    assert_eq!(result.hosts[0].protocol.as_ref().unwrap().as_str(), "telnet");
    assert_eq!(result.hosts[1].label, "Bad%20%FF");
    assert_eq!(result.hosts[1].port, Some(22));
    assert_eq!(result.hosts[2].label, "Default Settings");
    assert_eq!(result.hosts[2].ssh_input_compatibility, Some(false));
    assert_eq!(result.warnings, ["PuTTY session \"Screen\": unsupported protocol."]);
}

#[test]
fn putty_registry_import_ignores_other_session_trees_and_dedupes_default_ports() {
    let raw = r#"[HKEY_CURRENT_USER\Software\Other\Sessions\Unrelated]
"HostName"="unrelated"
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\First]
"HostName"="same"
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Second]
"HostName"="same"
"PortNumber"=dword:00000016
"#;
    let result = PuttyRegImporter.import_str(raw).unwrap();
    assert_eq!(result.hosts.len(), 1);
    assert_eq!(result.stats.duplicates, 1);
    assert_eq!(result.hosts[0].label, "First");
}

#[test]
fn putty_registry_import_trims_decoded_labels_and_falls_back_to_hostname() {
    let raw = r#"[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\%20]
"HostName"="router"
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\%20name%20]
"HostName"="sshbox"
"#;
    let result = PuttyRegImporter.import_str(raw).unwrap();
    assert_eq!(result.hosts[0].label, "router");
    assert_eq!(result.hosts[1].label, "name");
    assert!(result.hosts.iter().all(|h| h.created_at.is_some()));
}

#[test]
fn mobaxterm_bookmarks_resolve_legacy_targets_and_standard_port_prefixes() {
    let input = r#"[Bookmarks_1]
SubRep=Lab\Routers
Shell=ssh -p 2244 -l operator example.org
Router=admin@switch:telnet
IPv6=joe@[2001:db8::1]
Gateway=ops@edge@bastion:2201
Port=#109#0%server%2222tcp%dev%
Broken=ops@jump:0
"#;
    let result = MobaXtermImporter.import_str(input).unwrap();
    assert_eq!((result.stats.parsed, result.stats.imported, result.stats.skipped), (6, 5, 1));
    assert_eq!(result.warnings, ["MobaXterm entry \"Broken\": missing hostname."]);
    let expected = [
        ("ssh", "example.org", 2244, "operator"),
        ("telnet", "switch", 23, "admin"),
        ("ssh", "2001:db8::1", 22, "joe"),
        ("ssh", "bastion", 2201, "ops@edge"),
        ("ssh", "server", 2222, "dev"),
    ];
    for (host, (protocol, hostname, port, user)) in result.hosts.iter().zip(expected) {
        assert_eq!(host.group.as_deref(), Some("Lab/Routers"));
        assert_eq!(host.protocol.as_ref().unwrap().as_str(), protocol);
        assert_eq!(host.hostname, hostname);
        assert_eq!(host.port, Some(port));
        assert_eq!(host.username, user);
    }
}

#[test]
fn secure_crt_multi_session_port_precedence_labels_and_duplicates_match_electron() {
    let input = r#"S:"Hostname"="edge"
S:"Session Name"="Legacy"
S:"Username"="qa"
S:"Protocol Name"=SSH1
D:"[SSH1] Port"=000008ae
D:"[SSH2] Port"=00000016
S:"Hostname"=router
S:"Protocol Name"=telnet
D:"[SSH2] Port"=00000016
B:"Port"="2323"
S:"Hostname"=screen
S:"Protocol Name"=rdp
S:"Hostname"=modern
S:"Protocol Name"=SSH-2
S:"Port"=2224
S:"[SSH1] Port"=2228
S:"Hostname"=dual
S:"[SSH1] Port"=2228
S:"[SSH2] Port"=2229
S:"Hostname"=dual
S:"[SSH2] Port"=2229"#;
    let result = SecureCrtImporter.import_with_file_name(input, Some("Fleet.prod.ini")).unwrap();
    assert_eq!(result.stats, VaultImportStats { parsed: 6, imported: 4, skipped: 1, duplicates: 1 });
    assert_eq!(result.warnings, ["SecureCRT session: unsupported protocol."]);
    for (host, (label, protocol, hostname, port, username)) in result.hosts.iter().zip([
        ("Legacy", "ssh", "edge", 2222, "qa"),
        ("Fleet.prod 2", "telnet", "router", 2323, ""),
        ("Fleet.prod 4", "ssh", "modern", 2224, ""),
        ("Fleet.prod 5", "ssh", "dual", 2229, ""),
    ]) {
        assert_eq!(host.label, label);
        assert_eq!(host.protocol.as_ref().unwrap().as_str(), protocol);
        assert_eq!(host.hostname, hostname);
        assert_eq!(host.port, Some(port));
        assert_eq!(host.username, username);
        assert_eq!(host.ssh_input_compatibility, Some(false));
    }
}

#[test]
fn secure_crt_default_label_and_incomplete_session_match_electron() {
    let single = SecureCrtImporter.import_str("S:\"Hostname\"=alone").unwrap();
    assert_eq!(single.hosts[0].label, "SecureCRT Session");
    assert_eq!(single.hosts[0].port, Some(22));
    let partial = SecureCrtImporter.import_str("S:\"Username\"=orphan").unwrap();
    assert_eq!(partial.stats, VaultImportStats::default());
    assert!(partial.warnings.is_empty());
}

#[test]
fn rdp_import_file_label_gateway_warning_and_standalone_settings_match_electron() {
    let input = concat!(
        "full address:s:win.example:3392\r\nusername:s:ACME\\ops\r\n",
        "gatewayhostname:s:gw.example\r\nredirectclipboard:i:0\r\n",
        "remoteapplicationmode:i:1\r\nremoteapplicationprogram:s:||App",
    );
    let result = RdpFileImporter.import_with_file_name(input, Some("上海 Workspace.RDP")).unwrap();
    assert_eq!(result.warnings, [
        "RDP file specifies an RD Gateway (gw.example); use \"Open in System RDP Client\" if gateway tunneling is required."
    ]);
    assert_eq!((result.stats.parsed, result.stats.imported), (1, 1));
    let host = &result.hosts[0];
    assert_eq!(host.label, "上海 Workspace");
    assert_eq!(host.port, Some(3392));
    assert_eq!(host.username, "ops");
    assert_eq!(host.os_override.as_deref(), Some("windows"));
    assert_eq!(host.group.as_deref(), Some(""));
    assert_eq!(host.et_enabled, Some(false));
    assert_eq!(host.mosh_enabled, Some(false));
    assert_eq!(host.ssh_input_compatibility, Some(false));
    let cfg = host.rdp_config.as_ref().unwrap();
    assert_eq!(cfg.domain.as_deref(), Some("ACME"));
    assert_eq!(cfg.clipboard_sync, Some(false));
    assert_eq!(cfg.remote_application_program.as_deref(), Some("||App"));
    assert_eq!(cfg.remote_application_mode, Some(true));
    assert!(cfg.enabled.is_none() && cfg.default_connect.is_none());
}

#[test]
fn rdp_import_rejects_plus_prefixed_and_unsafe_integer_fields() {
    let input = [
        "full address:s:primary.example:+3390",
        "alternate full address:s:backup.example",
        "server port:i:+3388",
        "authentication level:i:+0",
        "enablecredsspsupport:i:+0",
        "audiomode:i:9007199254740992",
    ].join("\n");
    let result = RdpFileImporter.import_with_file_name(&input, Some("部署")).unwrap();
    let host = &result.hosts[0];
    assert_eq!(host.label, "部署");
    assert_eq!(host.hostname, "backup.example");
    assert_eq!(host.port, Some(3389));
    let cfg = host.rdp_config.as_ref().unwrap();
    assert_eq!(cfg.ignore_cert_errors, None);
    assert_eq!(cfg.security_mode, None);
    assert_eq!(cfg.audio_enabled, None);

    for (value, expected) in [
        ("0x1fffffffffffff", Some(false)),
        ("0x20000000000000", None),
        ("-9007199254740991", Some(false)),
        ("-9007199254740992", None),
        ("-0", Some(true)),
    ] {
        let result = RdpFileImporter.import_str(&format!(
            "full address:s:host\nauthentication level:i:{value}"
        )).unwrap();
        assert_eq!(result.hosts[0].rdp_config.as_ref().unwrap().ignore_cert_errors, expected);
    }
}

#[test]
fn rdp_import_handles_alternate_address_unicode_names_and_invalid_batch_entries() {
    let input = "alternate full address:s:backup.example\nserver port:i:3395";
    let result = RdpFileImporter.import_with_file_name(input, Some("部署")).unwrap();
    assert_eq!(result.hosts[0].label, "部署");
    assert_eq!(result.hosts[0].hostname, "backup.example");
    assert_eq!(result.hosts[0].port, Some(3395));
    assert!(result.warnings.is_empty());
    let invalid = RdpFileImporter.import_str("username:s:guest").unwrap();
    assert!(invalid.hosts.is_empty());
    assert_eq!(invalid.warnings, ["RDP file is missing a valid full address."]);
    assert_eq!(invalid.stats, VaultImportStats { skipped: 1, ..Default::default() });
}

#[test]
fn finalshell_import_port_keeps_numeric_prefix_and_uses_hostname_as_label() {
    let input = r#"{"conection_type":100,"host":"host.example","port":"2202tcp"}"#;
    let result = FinalShellImporter.import_str(input).unwrap();
    assert_eq!(result.hosts[0].label, "host.example");
    assert_eq!(result.hosts[0].port, Some(2202));
    assert_eq!(result.hosts[0].os_override.as_deref(), Some("auto"));
}

#[test]
fn putty_and_mobaxterm_reject_invalid_session_fields_before_merging() {
    let putty = |label: &str, hostname: &str, username: &str| format!(
        "[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\{label}]\n\"HostName\"=\"{hostname}\"\n\"UserName\"=\"{username}\""
    );
    let moba = |hostname: &str, username: &str| {
        format!("[Bookmarks]\nInvalid=#109#0%{hostname}%22%{username}%")
    };
    for (hostname, username, error) in [
        ("node other", "ops", "hostname must not contain whitespace."),
        ("node", "ops\0qa", "username must not contain line breaks or null bytes."),
    ] {
        for result in [
            PuttyRegImporter.import_str(&putty("Bad", hostname, username)),
            MobaXtermImporter.import_str(&moba(hostname, username)),
        ] {
            assert!(matches!(result, Err(DomainError::Import(reason)) if reason == error));
        }
    }
    for (label, hostname, error) in [
        ("Bad%0AName", "node", "label must not contain line breaks or null bytes."),
        ("Bad", "   ", "hostname is required."),
    ] {
        let result = PuttyRegImporter.import_str(&putty(label, hostname, "ops"));
        assert!(matches!(result, Err(DomainError::Import(reason)) if reason == error));
    }
}

#[test]
fn mobaxterm_local_shell_matches_csv_destination_and_records_creation_time() {
    let input = "[Bookmarks]\nLocal=localhost:local\nRemote=#109#4%win.example%3389%user%";
    let mut result = MobaXtermImporter.import_str(input).unwrap();
    assert_eq!(result.hosts.len(), 2);
    assert_eq!(result.hosts[0].port, Some(22));
    assert_eq!(result.hosts[1].port, Some(3389));
    assert!(result.hosts.iter().all(|host| {
        host.created_at.is_some() && host.ssh_input_compatibility == Some(false)
    }));
    let csv = CsvImporter.import_str("Hostname,Protocol\nlocalhost,local").unwrap();
    assert_eq!(result.skip_existing(ImportFormat::MobaxtermIni, &csv.hosts), 1);
    assert_eq!(result.hosts[0].label, "Remote");
}

#[test]
fn ssh_config_invalid_inline_hops_do_not_produce_partial_connections() {
    let importer = OpenSshConfigImporter::default();
    for (directive, expected) in [
        ("ProxyJump relay backup", "hostname must not contain whitespace."),
        ("ProxyJump one,ssh://ops@relay:0", "port must be an integer between 1 and 65535."),
        ("User bad\0value", "username must not contain line breaks or null bytes."),
    ] {
        let result = importer.import_str(&format!("Host app\n {directive}\n"));
        assert!(matches!(result, Err(DomainError::Import(reason)) if reason == expected));
    }
    let matched = importer.import_str(
        "Host app\n ProxyJump ssh://ops@relay:0\nHost relay\n HostName relay.test\n"
    ).unwrap();
    assert_eq!(matched.hosts.len(), 2);
    assert_eq!(matched.hosts[0].host_chain.as_ref().unwrap().host_ids[0], matched.hosts[1].id);
    assert_eq!(matched.hosts[1].port, Some(22));
}

#[test]
fn ssh_config_inline_hop_normalization_and_export_errors_match_electron() {
    let importer = OpenSshConfigImporter::default();
    let result = importer.import_str("Host app\n ProxyJump ops@ relay:2202\n").unwrap();
    assert_eq!(result.hosts[1].hostname, "relay");
    assert_eq!(result.hosts[1].label, "relay");
    assert!(result.hosts.iter().all(|host| {
        host.created_at.is_some() && host.os_override.as_deref() == Some("auto")
    }));
    assert_eq!(importer.export_hosts(&result.hosts).unwrap(), concat!(
        "Host app\n    ProxyJump ops@relay:2202\n\n",
        "Host relay\n    User ops\n    Port 2202\n"
    ));
    let bad = importer.import_str("Host app\n ProxyJump tra il@relay\n").unwrap();
    assert!(matches!(importer.export_hosts(&bad.hosts),
        Err(DomainError::Validation(reason))
        if reason == "Jump host username contains SSH ProxyJump separator characters."
    ));
}

#[test]
fn ssh_config_include_and_repeated_aliases_export_the_retained_route() {
    let result = OpenSshConfigImporter::default().import_str(concat!(
        "Include extra/*\nHost server alias\n HostName app.test\n User dev\n ProxyJump relay\n",
        "Host relay\n HostName jump.test\n User operator\n Port 2222\n",
        "Host server\n IdentityFile ~/.ssh/work\n",
    )).unwrap();
    assert_eq!((result.stats.parsed, result.stats.imported, result.stats.duplicates), (3, 2, 1));
    let payload = SyncPayload { hosts: result.hosts, ..Default::default() };
    let export = export_vault_ssh_config(&payload).unwrap();
    assert_eq!(export.text, concat!(
        "Host server\n    HostName app.test\n    User dev\n    IdentityFile ~/.ssh/work\n",
        "    ProxyJump operator@relay:2222\n\n",
        "Host relay\n    HostName jump.test\n    User operator\n    Port 2222\n"
    ));
}

#[test]
fn secure_crt_validates_before_merge_and_normalizes_file_and_session_labels() {
    for (line, message) in [
        ("S:\"Hostname\"=db 2.internal", "hostname must not contain whitespace."),
        ("S:\"Username\"=ops\0qa", "username must not contain line breaks or null bytes."),
        ("S:\"Session Name\"=db\0qa", "label must not contain line breaks or null bytes."),
    ] {
        let text = format!("S:\"Hostname\"=db.internal\nS:\"Hostname\"=db.internal\n{line}");
        assert!(matches!(SecureCrtImporter.import_str(&text), Err(DomainError::Import(e)) if e == message));
    }
    let parse = |extra: &str| {
        SecureCrtImporter.import_with_file_name(
            &format!("S:\"Hostname\"=db.internal\nD:\"[SSH2] Port\"=000008ae\n{extra}"),
            Some(" Fleet .ini"),
        ).unwrap().hosts.remove(0)
    };
    assert_eq!(parse("").label, "Fleet");
    let host = parse("S:\"Session Name\"=\"   \"");
    assert_eq!(host.label, "db.internal");
    assert_eq!(host.port, Some(2222));
}

#[test]
fn finalshell_validates_connection_fields_but_preserves_multiline_notes() {
    for (field, value, message) in [
        ("host", "db 1.internal", "hostname must not contain whitespace."),
        ("user_name", "ops\nadmin", "username must not contain line breaks or null bytes."),
        ("name", "two\nlines", "label must not contain line breaks or null bytes."),
    ] {
        let mut draft = serde_json::json!({"conection_type": 100, "host": "db.internal"});
        draft[field] = value.into();
        assert!(matches!(FinalShellImporter.import_str(&draft.to_string()), Err(DomainError::Import(e)) if e == message));
    }
    let result = FinalShellImporter.import_str(
        r#"{"conection_type":100,"host":"db.internal","description":"two\nlines","port":2222}"#,
    ).unwrap();
    assert_eq!(result.hosts[0].notes.as_deref(), Some("two\nlines"));
    assert_eq!(result.hosts[0].port, Some(2222));
}
