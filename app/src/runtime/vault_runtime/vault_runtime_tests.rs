use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn installed_chat_include_omit_and_concurrent_delete() {
        const CHILD: &str = "NETCATTY_TEST_CHAT_ROOT";
        let Some(dir) = std::env::var_os(CHILD) else {
            let temp = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("installed_chat_include_omit_and_concurrent_delete")
                .env_clear().env(CHILD, temp.path()).env("HOME", temp.path())
                .env("XDG_CONFIG_HOME", temp.path()).env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
                .status().unwrap();
            assert!(status.success());
            return;
        };
        let root = PathBuf::from(dir).join("netcatty");
        assert_eq!(netcatty_domain::profile_directory::profile_directory(), Some(root.clone()));
        assert!(!root.exists());
        FileVaultStore::connect_installed_desktop().unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
        assert!(vault.store.shares_desktop());
        // The installed Linux provider store must reject unsealed credentials.
        let field = crate::chrome::settings::tab_ai::decrypt_secret_field("unsealed");
        assert!(field.unread && field.value.is_none());
        let empty = vault.cloud_payload_with_chats(true).unwrap();
        assert_eq!(empty.ai_sessions, Some(vec![]));
        let mut incoming = empty.clone();
        let row = serde_json::json!({"id":"saved","title":"A","updatedAt":3,"createdAt":1,
            "scope":{"type":"global"},"agentId":"catty","messages":[]});
        incoming.ai_sessions = Some(vec![row.clone()]);
        vault.restore_empty_vault_if_chats_unchanged(incoming, &empty).unwrap();
        let mut other = vault.reopen().unwrap();
        assert!(other.payload().ai_sessions.is_none());
        assert_eq!(other.portable_payload().unwrap().ai_sessions, Some(vec![row.clone()]));
        let omitted = other.cloud_payload_with_chats(false).unwrap();
        assert!(omitted.ai_sessions.is_none());
        other.replace_payload_if_chats_unchanged(omitted.clone(), &omitted).unwrap();
        let before = other.cloud_payload().unwrap();
        assert_eq!(before.ai_sessions, Some(vec![row]));
        let sessions = chat_sessions::ChatSessionStore::new(root);
        sessions.delete("saved").unwrap();
        assert!(vault.replace_payload_if_chats_unchanged(before.clone(), &before).is_err());
        assert!(sessions.read().unwrap().is_empty());
        let after = other.cloud_payload().unwrap();
        assert_eq!(after.ai_sessions, Some(vec![]));
        assert!(after.sync_meta.unwrap().deletions.iter().any(|d| d.id == "saved"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn csv_rename_failure_rolls_back_and_retries_in_same_runtime() {
        use netcatty_domain::storage::Device;
        use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let secrets = Arc::new(MemorySecretStore::default());
        let device = Device::new(root.clone(), secrets.clone());
        let store = FileVaultStore::with_device(root, device);
        store.save_snapshot(&VaultSnapshot::default()).unwrap();
        let mut vault = VaultRuntime::open_with_store(store.clone(), secrets).unwrap();
        let csv = "Label,Hostname,Port\nAlpha,127.0.0.1,42131\nBeta,127.0.0.1,42132\n";
        let extended = format!("{csv}Gamma,127.0.0.1,42133\n");
        let import = |vault: &mut VaultRuntime, text: &str| {
            vault.import_named_texts_with(ImportFormat::Csv, &[("hosts.csv".into(), text.into())], None, None)
        };
        assert_eq!(import(&mut vault, csv).unwrap().hosts.len(), 2);
        let original = vault.snapshot.clone();
        let last_saved = vault.last_saved.lock().clone();
        let path = store.vault_file_path();
        let bytes = fs::read(&path).unwrap();

        // Keep the directory writable so only replacement of the existing vault fails.
        let flag = |name: &str| Command::new("/usr/bin/chflags").arg(name).arg(&path).status().unwrap().success();
        assert!(flag("uchg"));
        let result = catch_unwind(AssertUnwindSafe(|| import(&mut vault, &extended)));
        assert!(flag("nouchg"));
        let error = result.unwrap_or_else(|panic| resume_unwind(panic)).unwrap_err();
        assert!(matches!(&error, DomainError::Storage(s) if s.starts_with("atomic rename ")), "{error}");
        assert_eq!(vault.snapshot, original);
        assert_eq!(*vault.last_saved.lock(), last_saved);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(!fs::read_dir(dir.path()).unwrap().any(|entry| {
            entry.unwrap().file_name().to_string_lossy().starts_with(".vault.json.tmp.")
        }));

        let added = import(&mut vault, &extended).unwrap().hosts;
        assert_eq!(added.len(), 1);
        assert_eq!((added[0].label.as_str(), added[0].port), ("Gamma", Some(42133)));
        let mut expected = original.payload.hosts.clone();
        expected.extend(added);
        assert_eq!(vault.payload().hosts, expected);
        assert_eq!(store.load_snapshot().unwrap().payload.hosts, expected);
        assert!(import(&mut vault, &extended).unwrap().hosts.is_empty());
        assert_eq!(vault.payload().hosts, expected);
        assert_eq!(vault.last_saved.lock().payload.hosts, expected);
        assert_eq!(vault.reopen().unwrap().payload().hosts, expected);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires the disposable linux-credentials lab after restore"]
    fn linux_lab_manual_backup() {
        let root = PathBuf::from("/home/lab/data/netcatty-gpui");
        assert_eq!(std::env::current_dir().unwrap(), Path::new("/home/lab"));
        assert_eq!(netcatty_domain::profile_directory::profile_directory().as_ref(), Some(&root));
        assert_eq!(root.canonicalize().unwrap(), root);
        assert!(root.join("vault.json").is_file());
        let vault = VaultRuntime::open_default().unwrap();
        assert_eq!(vault.local_backup_retention(), 1);
        assert!(vault.create_local_backup("manual").unwrap().is_some());
        assert_eq!(vault.list_local_backups().unwrap().len(), 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires the isolated linux-credentials lab and synthetic stdin"]
    fn linux_restored_settings_reader() {
        use crate::runtime::settings_runtime::SettingsRuntime;
        use netcatty_domain::storage::{ProfileSecrets, provider_fields::decrypt_secret_field_with_store};
        use std::io::Read;
        let root = PathBuf::from("/home/lab/data/netcatty-gpui");
        assert!(std::env::current_dir().unwrap() == Path::new("/home/lab"));
        assert!(netcatty_domain::profile_directory::profile_directory().as_ref() == Some(&root));
        let runtime = SettingsRuntime::open_in_dir(root).ok().expect("settings unavailable");
        let s = runtime.settings();
        assert!(s.theme == "dark" && s.note_font_size == Some(19.) && s.terminal_font_size == 23.);
        assert_eq!(s.ai.global_permission_mode, "observer");
        assert_eq!(s.ai.command_blocklist.as_ref().unwrap(), &["blocked"]);
        if let Ok(mode) = std::env::var("NC_LAB_AGENT") {
            assert!(matches!(mode.as_str(), "local" | "revoked"));
            assert_eq!(s.ai.default_agent_id(), "catty");
            for (key, value) in [("agentProviderMap", "target"), ("agentModelMap", "target-model"), ("agentThinkingMap", "low")] {
                let expected = if mode == "local" { serde_json::json!({"codex":value}) } else { serde_json::json!({}) };
                assert!(s.ai.extras.get(key) == Some(&expected), "unexpected local binding: {key}");
            }
        }
        let mut input = zeroize::Zeroizing::new(String::new());
        std::io::stdin().read_to_string(&mut input).unwrap();
        if input.is_empty() { return; }
        let provider = &s.ai.providers[0];
        assert!(provider["id"] == "lab-one" && provider["baseUrl"] == "https://one.invalid/v1");
        let store = ProfileSecrets::current("ai");
        let mut expected = input.split('\0');
        for field in [&provider["apiKey"], &provider["customHeaders"]["X-Test"], &s.ai.extras["webSearchConfig"]["apiKey"]] {
            let sealed = field.as_str().unwrap();
            assert!(sealed.starts_with("enc:v1:"));
            let value = decrypt_secret_field_with_store(sealed, &store);
            let wanted = expected.next().unwrap();
            assert!(!wanted.is_empty() && value.value.as_deref() == Some(wanted));
        }
        assert!(expected.next().is_none());
    }

    fn import_files(vault: &mut VaultRuntime, paths: &[PathBuf], group: Option<&str>) -> Result<(usize, usize), DomainError> {
        let files = VaultRuntime::read_note_files(paths)?;
        let (_, count) = vault.import_note_payloads(&files, group)?;
        Ok((count, paths.len() - files.len()))
    }

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("netcatty-vault-rt-{tag}-{}", Uuid::new_v4()))
    }

    #[test]
    fn notes_reorder_in_place_touches_only_dragged_note_once() {
        use crate::chrome::vault::notes::{DropAt, NotesAction, TreeItem};

        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        vault.snapshot.payload.notes = ["a", "b", "c"].into_iter().enumerate().map(|(i, id)| {
            serde_json::from_value(serde_json::json!({
                "id": id, "title": id, "content": "body", "group": "Ops",
                "createdAt": 10, "updatedAt": 20, "order": (i + 1) * 1000, "custom": id
            })).unwrap()
        }).collect();
        vault.save().unwrap();
        let mut pages = vault.to_ui_subpages();
        pages.notes.apply(NotesAction::MoveTreeItem(
            TreeItem::Note("a".into()), TreeItem::Note("c".into()), DropAt::After,
        ));
        vault.sync_from_ui_subpages(&pages).unwrap();
        let saved = vault.reopen().unwrap();
        let notes = &saved.payload().notes;
        assert_eq!(notes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["b", "c", "a"]);
        assert_eq!((notes[0].updated_at, notes[1].updated_at), (20, 20));
        assert!(notes[2].updated_at > 20);
        assert_eq!(notes[2].created_at, 10);
        assert_eq!(notes[2].extras["custom"], "a");

        vault.sync_from_ui_subpages(&pages).unwrap();
        assert_eq!(&vault.reopen().unwrap().payload().notes, notes);
    }

    #[test]
    fn forwarding_edits_preserve_sparse_order_until_dragged() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        vault.snapshot.payload.port_forwarding_rules = serde_json::from_value(serde_json::json!([
            {"id":"a","label":"A","type":"dynamic","localPort":1080,"bindAddress":"127.0.0.1","createdAt":10,"hostId":"old"},
            {"id":"b","label":"B","type":"dynamic","localPort":1081,"bindAddress":"127.0.0.1","createdAt":11,"order":500,"future":42},
            {"id":"c","label":"C","type":"dynamic","localPort":1082,"bindAddress":"127.0.0.1","createdAt":12,"autoStart":false}
        ])).unwrap();
        vault.save().unwrap();
        let mut expected = vault.payload().port_forwarding_rules.clone();
        let mut pages = vault.to_ui_subpages();
        assert_eq!(pages.port_forwarding.rules[1].id, "a");
        pages.port_forwarding.rules[1].host_id = Some("new".into());
        expected[0].host_id = Some("new".into());
        vault.sync_from_ui_subpages(&pages).unwrap();
        let mut reopened = vault.reopen().unwrap();
        assert_eq!(reopened.payload().port_forwarding_rules, expected);

        let mut pages = reopened.to_ui_subpages();
        pages.notes.groups.push("Other page".into());
        reopened.sync_from_ui_subpages(&pages).unwrap();
        let mut reopened = reopened.reopen().unwrap();
        assert_eq!(reopened.payload().note_groups, ["Other page"]);
        assert_eq!(reopened.payload().port_forwarding_rules, expected);

        let mut pages = reopened.to_ui_subpages();
        pages.port_forwarding.rules.rotate_right(1);
        reopened.sync_from_ui_subpages(&pages).unwrap();
        let after = reopened.reopen().unwrap().to_ui_subpages();
        assert_eq!(after.port_forwarding.rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
    }

    #[test]
    fn notes_sparse_order_survives_reopen_append_and_reorder() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        vault.snapshot.payload.notes = [None, Some(1000), Some(2000), None, Some(9000)]
            .into_iter().enumerate().map(|(i, order)| {
                serde_json::from_value(serde_json::json!({
                    "id": format!("n{i}"), "title": "T", "content": "Body",
                    "createdAt": 10, "updatedAt": 20, "order": order
                })).unwrap()
            }).collect();
        vault.save().unwrap();
        let mut pages = vault.to_ui_subpages();
        let notes = &mut pages.notes.notes;
        assert_eq!(notes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["n1", "n2", "n0", "n3", "n4"]);
        let mut added = notes[0].clone();
        added.id = "new".into();
        notes.push(added);
        vault.sync_from_ui_subpages(&pages).unwrap();
        let mut reopened = vault.reopen().unwrap();
        let orders = |v: &VaultRuntime| v.payload().notes.iter().map(|n| n.order.unwrap()).collect::<Vec<_>>();
        assert_eq!(orders(&reopened), [1000, 2000, 3000, 4000, 9000, 10000]);
        let mut pages = reopened.to_ui_subpages();
        pages.notes.notes.rotate_right(1);
        reopened.sync_from_ui_subpages(&pages).unwrap();
        let after = reopened.reopen().unwrap();
        assert_eq!(orders(&after), [1000, 2000, 3000, 4000, 5000, 6000]);
        assert_eq!(after.to_ui_subpages().notes.notes[0].id, "new");
    }

    #[test]
    fn notes_import_reads_duplicate_names_by_path_and_decodes_browser_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let mut paths = Vec::new();
        for (folder, bytes) in [
            ("first", b"\xef\xbb\xbf# Alpha".to_vec()),
            ("second", vec![0xff, 0xfe, 35, 0, 32, 0, 0x2d, 0x4e]),
            ("third", vec![0xfe, 0xff, 0, 35, 0, 32, 0x65, 0x87]),
            ("fourth", vec![0xff, 0x61]),
            ("fifth", b"~~~sh\n# comment\n~~~\n**Ops** Guide\n===".to_vec()),
        ] {
            let parent = dir.path().join(folder);
            fs::create_dir(&parent).unwrap();
            let path = parent.join("same.MD");
            fs::write(&path, bytes).unwrap();
            paths.push(path);
        }
        paths.push(dir.path().join("skip.pdf"));
        assert_eq!(import_files(&mut vault, &paths, Some("Ops")).unwrap(), (5, 1));
        let reopened = vault.reopen().unwrap();
        let notes = &reopened.payload().notes;
        assert!(notes.iter().all(|n| n.group.as_deref() == Some("Ops")));
        assert_eq!(notes.iter().map(|n| (n.title.as_str(), n.content.as_str())).collect::<Vec<_>>(),
            [("Alpha", "# Alpha"), ("中", "# 中"), ("文", "# 文"), ("same", "�a"),
             ("Ops Guide", "~~~sh\n# comment\n~~~\n**Ops** Guide\n===")]);
    }

    #[test]
    fn notes_import_unreadable_selection_cannot_commit_a_partial_batch() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let first = dir.path().join("one.md");
        fs::write(&first, "one").unwrap();
        let result = import_files(&mut vault, &[first, dir.path().join("missing.txt")], None);
        assert!(result.is_err());
        assert!(vault.payload().notes.is_empty());
        assert!(vault.reopen().unwrap().payload().notes.is_empty());
    }

    #[test]
    fn notes_import_rejected_write_does_not_leak_into_later_saves() {
        for save_between in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let open = || VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
            let mut vault = open();
            vault.create_snippet_package("existing".into()).unwrap();
            let a = dir.path().join("a.md");
            let b = dir.path().join("b.md");
            fs::write(&a, "rejected-A").unwrap();
            fs::write(&b, "accepted-B").unwrap();
            vault.snapshot.payload.synced_at = 123;
            vault.snapshot.payload.snippet_packages.push("local".into());
            let before = vault.snapshot.clone();
            let file = dir.path().join("vault.json");
            let backup = dir.path().join("original.json");
            fs::rename(&file, &backup).unwrap();
            fs::create_dir(&file).unwrap();
            assert!(import_files(&mut vault, &[a], None).is_err());
            fs::remove_dir(&file).unwrap();
            fs::rename(&backup, &file).unwrap();
            assert!(vault.snapshot == before, "failed import changed the live snapshot");
            assert!(open().payload().notes.is_empty());

            if save_between {
                vault.save().unwrap();
                assert!(open().payload().notes.is_empty());
                open().create_snippet_package("another-window".into()).unwrap();
            }
            assert_eq!(import_files(&mut vault, &[b], None).unwrap(), (1, 0));
            drop(vault);
            let reopened = open();
            let payload = reopened.payload();
            assert_eq!(payload.notes.len(), 1);
            assert_eq!(payload.notes[0].content, "accepted-B");
            assert!(payload.snippet_packages.iter().any(|p| p == "existing"));
            assert!(payload.snippet_packages.iter().any(|p| p == "local"));
            if save_between {
                assert!(payload.snippet_packages.iter().any(|p| p == "another-window"));
            }
        }
    }

    #[test]
    fn offline_portable_vault_keeps_connection_times_by_host_id() {
        use netcatty_domain::models::{retain_local_host_last_connected_at, with_hosts_sanitized_for_sync};
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let host = |id: &str, time| Host {
            id: id.into(), label: format!("peer-{id}"), hostname: "shared.invalid".into(),
            last_connected_at: Some(time), ..Host::default()
        };
        let mut local = SyncPayload::default();
        local.hosts = vec![host("a", 101), host("b", 202)];
        vault.replace_payload(local).unwrap();
        let mut peer = SyncPayload::default();
        peer.hosts = vec![host("b", 999), host("new", 888)];
        let mut incoming = with_hosts_sanitized_for_sync(&peer);
        assert!(incoming.hosts.iter().all(|h| h.last_connected_at.is_none()));
        retain_local_host_last_connected_at(&mut incoming.hosts, &vault.payload().hosts);
        vault.replace_payload(incoming).unwrap();
        let reopened = vault.reopen().unwrap();
        assert!(reopened.find_domain_host("a").is_none());
        assert_eq!(reopened.find_domain_host("b").unwrap().last_connected_at, Some(202));
        assert_eq!(reopened.find_domain_host("new").unwrap().last_connected_at, None);
    }

    #[test]
    fn offline_portable_chat_omission_deletion_and_device_state() {
        use netcatty_domain::sync::{restore_local_chat_data, strip_ai_session_payload_for_sync};
        use serde_json::json;
        let local = [json!({"id":"chat", "agentId":"catty", "title":"Local", "createdAt":1, "updatedAt":2,
            "externalSessionId":"device-thread", "messages":[{"id":"first","role":"user","timestamp":2,
            "content":"one", "attachments":[{"filename":"one.txt","mediaType":"text/plain",
            "base64Data":"b25l", "path":"device-only"}]}]})];
        assert_eq!(restore_local_chat_data(Some(&local), None).unwrap(), local);
        assert!(restore_local_chat_data(Some(&local), Some(&[])).unwrap().is_empty());
        let mut peer = strip_ai_session_payload_for_sync(&local);
        let wire = serde_json::to_string(&peer).unwrap();
        for marker in ["device-thread", "device-only", "b25l"] { assert!(!wire.contains(marker)); }
        let intact = restore_local_chat_data(Some(&local), Some(&peer)).unwrap();
        assert_eq!(intact[0]["externalSessionId"], "device-thread");
        peer[0]["externalSessionId"] = json!("foreign-thread");
        peer[0]["updatedAt"] = json!(4);
        peer[0]["messages"].as_array_mut().unwrap().push(json!({"id":"reply","role":"assistant","timestamp":4,"content":"two"}));
        let restored = restore_local_chat_data(Some(&local), Some(&peer)).unwrap();
        assert!(restored[0].get("externalSessionId").is_none());
        assert_eq!(restored[0]["messages"][0]["attachments"][0]["base64Data"], "b25l");
        assert_eq!(restored[0]["messages"][1]["content"], "two");
    }

    #[test]
    fn offline_legacy_vault_upgrade_preserves_fields_and_private_markers() {
        fn scan(dir: &Path, markers: &[&str]) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scan(&path, markers);
                } else {
                    let bytes = fs::read(&path).unwrap();
                    for marker in markers {
                        assert!(!bytes.windows(marker.len()).any(|part| part == marker.as_bytes()), "plaintext in {path:?}");
                    }
                }
            }
        }
        let root = tempfile::tempdir().unwrap();
        let store = FileVaultStore::with_dir(root.path().to_owned());
        let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
        let markers = ["fixture-ssh-450a", "fixture-proxy-450a", "fixture-telnet-450a"];
        let host = Host {
            id: "old".into(), label: "旧库 Ω".into(), hostname: "old.invalid".into(),
            username: "example".into(), telnet_password: Some(markers[2].into()),
            proxy_config: Some(serde_json::from_value(serde_json::json!({
                "type":"http", "host":"proxy.invalid", "port":8443, "password":markers[1]
            })).unwrap()),
            ..Host::default()
        };
        vault.save_host_form_with_password(host, Some(markers[0].into())).unwrap();
        let mut legacy = serde_json::to_value(store.load_snapshot().unwrap()).unwrap();
        legacy.as_object_mut().unwrap().remove("schemaVersion");
        legacy["completionSeededHosts"] = serde_json::json!(["old"]);
        legacy["payload"]["notes"] = serde_json::json!([
            {"id":"n", "title":"甲", "content":"first", "createdAt":1, "updatedAt":2, "order":1, "linkedHostIds":["old"]},
            {"id":"n", "title":"乙", "content":"second", "createdAt":3, "updatedAt":4, "order":0, "futureNote":[42]}
        ]);
        fs::write(store.vault_file_path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut expected: VaultSnapshot = serde_json::from_value(legacy).unwrap();
        let mut upgraded = vault.reopen().unwrap();
        let repaired = &upgraded.payload().notes[1].id;
        assert!(Uuid::parse_str(repaired).is_ok());
        expected.payload.notes[1].id.clone_from(repaired);
        assert_eq!(store.load_snapshot().unwrap(), expected);
        scan(root.path(), &markers);
        assert!(!upgraded.ensure_app_version_backup("1.0.0").unwrap());
        assert!(upgraded.ensure_app_version_backup("2.0.0").unwrap());
        let backup = upgraded.list_local_backups().unwrap().into_iter().find(|b| b.reason == "app_version_change").unwrap();
        let mut changed = upgraded.find_domain_host("old").unwrap().clone();
        changed.label = "changed".into();
        upgraded.upsert_host(changed).unwrap();
        assert_ne!(store.load_snapshot().unwrap(), expected);
        upgraded.restore_local_backup(&backup.path).unwrap();
        let reopened = upgraded.reopen().unwrap();
        let restore_id = &reopened.snapshot().local_restore_id;
        assert_ne!(restore_id, &expected.local_restore_id);
        assert_eq!(Uuid::parse_str(restore_id.as_deref().unwrap()).unwrap().get_version_num(), 4);
        expected.local_restore_id.clone_from(restore_id);
        // Restore inherits omitted preferences from the protective snapshot.
        let mut restored = store.load_snapshot().unwrap();
        let preferences = restored.payload.raw_settings_json.take().unwrap();
        assert_eq!(preferences["hostClickBehavior"], "connect");
        assert_eq!(preferences["showOnlyUngroupedHostsInRoot"], false);
        assert_eq!(preferences["showRecentHosts"], true);
        assert_eq!(preferences["showSftpTab"], true);
        assert_eq!(preferences["terminalFontSize"], 14.0);
        assert_eq!(preferences["terminalSettings"]["scrollback"], 3000);
        assert_eq!(preferences["defaultProxyProfileId"], "");
        assert_eq!(preferences["ai"], serde_json::json!({"providers":[]}));
        assert_eq!(restored.payload.settings.take(), Some(serde_json::from_value(preferences).unwrap()));
        assert_eq!(restored, expected);
        let saved = reopened.find_domain_host("old").unwrap();
        assert_eq!(reopened.load_secret("host:password:old").unwrap().as_deref(), Some(markers[0]));
        assert_eq!(reopened.host_proxy_password("old", saved.proxy_config.as_ref().unwrap()).unwrap().as_deref(), Some(markers[1]));
        assert_eq!(reopened.host_telnet_password(saved).unwrap().as_deref(), Some(markers[2]));
        scan(root.path(), &markers);
    }

    #[test]
    fn offline_non_host_identity_profile_and_group_restore() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let markers = [(); 7].map(|_| Uuid::new_v4().to_string());
        let payload = |offset: usize| -> SyncPayload {
            serde_json::from_value(json!({
                "identities":[{"id":"i", "label":"local", "username":"fixture", "authMethod":"password",
                    "created":1, "password":markers[0]}],
                "proxyProfiles":[{"id":"p", "label":"profile", "createdAt":2, "config":{
                    "type":"http", "host":"proxy.invalid", "port":8181, "password":markers[offset]} }],
                "groupConfigs":[{"path":"lab", "identityId":"i", "proxyProfileId":"p",
                    "password":markers[offset+1], "telnetPassword":markers[offset+2]}]
            })).unwrap()
        };
        let verify = |v: &VaultRuntime, offset: usize| {
            let data = v.payload();
            let identity = &data.identities[0];
            let proxy = &data.proxy_profiles[0];
            let group = &data.group_configs[0];
            assert!(identity.password.is_none() && identity.extras["gpuiIdentityPassword"] == true);
            assert!(proxy.config.password.is_none());
            assert!(group.password.is_none() && group.telnet_password.is_none());
            assert!(group.identity_id.as_ref() == Some(&identity.id));
            assert!(group.proxy_profile_id.as_ref() == Some(&proxy.id));
            assert!(v.identity_password(identity).unwrap().as_ref() == Some(&markers[0]));
            assert!(v.proxy_profile_password(proxy).unwrap().as_ref() == Some(&markers[offset]));
            let opened = v.group_for_edit(group).unwrap();
            assert!(opened.password.as_ref() == Some(&markers[offset+1]));
            assert!(opened.telnet_password.as_ref() == Some(&markers[offset+2]));
            for field in ["gpuiSealedGroupPassword", "gpuiSealedGroupTelnetPassword"] {
                assert!(group.extras[field].as_str().is_some_and(|s| !s.is_empty()));
                assert!(!opened.extras.contains_key(field));
            }
            assert_private_files(dir.path(), &markers);
            Uuid::parse_str(proxy.config.extras["gpuiPasswordRef"].as_str().unwrap()).unwrap()
        };
        vault.replace_payload(payload(1)).unwrap();
        let original = verify(&vault.reopen().unwrap(), 1);
        let backup = vault.create_local_backup("manual").unwrap().unwrap();
        vault.replace_payload(payload(4)).unwrap();
        let replacement = verify(&vault.reopen().unwrap(), 4);
        assert!(replacement != original);
        vault.restore_local_backup(&backup).unwrap();
        assert!(verify(&vault.reopen().unwrap(), 1) == original);
        let protective = vault.list_local_backups().unwrap().into_iter()
            .find(|b| b.reason == "before_restore").unwrap();
        vault.restore_local_backup(&protective.path).unwrap();
        assert!(verify(&vault.reopen().unwrap(), 4) == replacement);
    }

    fn assert_private_files(dir: &Path, markers: &[String]) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                assert_private_files(&path, markers);
            } else {
                let raw = fs::read(path).unwrap();
                for marker in markers {
                    assert!(!raw.windows(marker.len()).any(|bytes| bytes == marker.as_bytes()));
                }
            }
        }
    }

    #[test]
    fn offline_non_host_encrypted_key_restore() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let pass = Uuid::new_v4().to_string();
        let generated = vault.generate_ssh_key_with_passphrase_storage(
            "fixture", KeyType::Ed25519, Some(&pass), true,
        ).ok().expect("isolated key generation failed");
        let verify = |v: &VaultRuntime| {
            let key = v.payload().keys.iter().find(|k| k.id == generated.key.id).unwrap();
            assert!(key.passphrase.is_none() && key.save_passphrase == Some(true));
            assert!(key.private_key == generated.key.private_key);
            let secret = v.load_secret(&format!("key:{}:passphrase", key.id)).unwrap();
            assert!(secret.as_ref() == Some(&pass));
            assert!(russh::keys::decode_secret_key(&key.private_key, None).is_err());
            assert!(russh::keys::decode_secret_key(&key.private_key, secret.as_deref()).is_ok());
            assert_private_files(dir.path(), std::slice::from_ref(&pass));
        };
        verify(&vault.reopen().unwrap());
        let backup = vault.create_local_backup("manual").unwrap().unwrap();
        let mut changed = vault.payload().clone();
        changed.keys.iter_mut().find(|k| k.id == generated.key.id).unwrap().label = "replacement".into();
        vault.replace_payload(changed).unwrap();
        assert!(vault.reopen().unwrap().payload().keys.iter().any(|k| k.label == "replacement"));
        vault.restore_local_backup(&backup).unwrap();
        let restored = vault.reopen().unwrap();
        assert!(restored.payload().keys.iter().any(|k| k.id == generated.key.id && k.label == "fixture"));
        verify(&restored);
    }

    #[test]
    fn local_backup_restore_protects_the_current_vault_and_rejects_unreadable_files() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let host = |id: &str| Host {
            id: id.into(),
            label: id.into(),
            hostname: format!("{id}.example.com"),
            username: "root".into(),
            ..Host::default()
        };
        vault.upsert_host(host("alpha")).unwrap();
        let alpha = vault.create_local_backup("manual").unwrap().unwrap();
        vault.upsert_host(host("beta")).unwrap();

        vault.restore_local_backup(&alpha).unwrap();
        assert_eq!(vault.reopen().unwrap().payload().hosts.len(), 1);
        let backups = vault.list_local_backups().unwrap();
        let protective = backups.iter().find(|b| b.reason == "before_restore").unwrap();
        assert_eq!(protective.host_count, 2);

        let before = vault.list_local_backups().unwrap().len();
        let garbage = vault.local_backups_dir().join("backup-1-before_restore.json");
        fs::write(&garbage, b"{not json").unwrap();
        assert!(vault.restore_local_backup(&garbage).is_err());
        assert_eq!(vault.reopen().unwrap().payload().hosts.len(), 1);
        assert_eq!(vault.list_local_backups().unwrap().len(), before + 1);
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn restore_exit_before_settings_refresh_keeps_authority_and_rollback() {
        use crate::runtime::settings_runtime::SettingsRuntime;
        use serde_json::json;
        const CHILD: &str = "NC_RESTORE_PREFS_CHILD";
        let child = std::env::var(CHILD).ok();
        let id = child.as_ref().map(|s| Uuid::parse_str(s).unwrap()).unwrap_or_else(Uuid::new_v4);
        let dir = std::env::temp_dir().join(format!("nc-restore-prefs-{id}"));
        if child.is_none() {
            fs::create_dir(&dir).unwrap();
        }
        let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let key = [19; 32];
        vault.store_secret(LOCAL_BACKUP_KEY_SECRET, &netcatty_domain::storage::encode_backup_key(&key)).unwrap();
        let path = vault.local_backups_dir().join("backup-1-manual.json");
        if child.is_some() {
            vault.restore_local_backup(&path).unwrap();
            std::process::exit(73);
        }
        vault.set_local_backup_retention(1).unwrap();
        // Tool authority belongs to local settings, not the portable vault snapshot.
        SettingsRuntime::open_in_dir(dir.clone()).unwrap().update_settings(|s| {
            s.ai.global_permission_mode = "observer".into();
            s.ai.command_blocklist = Some(vec!["blocked".into()]);
        }).unwrap();
        let snap = |settings| serde_json::from_value::<VaultSnapshot>(json!({"payload":{"settings":settings}})).unwrap();
        vault.store.save_snapshot(&snap(json!({"theme":"dark","noteFontSize":19,
            "ai":{"globalPermissionMode":"auto","commandBlocklist":[]}}))).unwrap();
        let src = vault.store.create_backup("manual", 10, &key).unwrap().unwrap();
        fs::rename(src, &path).unwrap();
        let bytes = fs::read(&path).unwrap();
        vault.store.save_snapshot(&snap(json!({"terminalFontSize":23}))).unwrap();
        let proof = dir.join("catty-summary-generations-v1");
        let old = fs::read(vault.store.vault_file_path()).unwrap();
        fs::write(&proof, b"blocked").unwrap();
        assert!(vault.restore_local_backup(&path).is_err());
        assert_eq!(fs::read(vault.store.vault_file_path()).unwrap(), old);
        fs::remove_file(&proof).unwrap();
        fs::create_dir(&proof).unwrap();
        fs::write(proof.join("generation"), [0; 16]).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact").arg(std::thread::current().name().unwrap())
            .env(CHILD, id.to_string()).status().unwrap();
        assert_eq!(status.code(), Some(73));
        assert!(!proof.exists());
        let cold = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
        assert_eq!(cold.settings().ai.global_permission_mode, "observer");
        assert_eq!(cold.settings().ai.command_blocklist.as_ref().unwrap(), &["blocked"]);
        assert_eq!(cold.settings().terminal_font_size, 23.);
        assert_eq!(cold.settings().theme, "dark");
        let saved = vault.store.list_backups().unwrap().remove(0);
        // Native retention can remove the source. Re-present the same encrypted bytes.
        fs::write(&path, bytes).unwrap();
        vault.reopen().unwrap().restore_local_backup(&path).unwrap();
        let rollback = vault.store.read_backup(&saved.path, &key).unwrap();
        let settings = rollback.payload.raw_settings_json.unwrap();
        assert_eq!(settings["terminalFontSize"], 23.0);
        assert!(settings["ai"].get("globalPermissionMode").is_none());
        assert!(settings["ai"].get("commandBlocklist").is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_backup_missing_slot_never_rekeys_existing_ciphertext() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        vault.upsert_host(Host {
            id: "original".into(), label: "original".into(), hostname: "original.invalid".into(),
            ..Host::default()
        }).unwrap();
        let path = vault.create_local_backup("manual").unwrap().unwrap();
        let original = fs::read(&path).unwrap();
        let slot = vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().unwrap();
        vault.delete_secret(LOCAL_BACKUP_KEY_SECRET).unwrap();
        assert!(vault.create_local_backup("manual").is_err());
        assert!(vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
        assert_eq!(vault.list_local_backups().unwrap().len(), 1);
        assert_eq!(fs::read(&path).unwrap(), original);
        vault.store_secret(LOCAL_BACKUP_KEY_SECRET, &slot).unwrap();
        vault.restore_local_backup(&path).unwrap();
    }

    #[test]
    fn local_backup_capability_does_not_create_or_replace_a_key() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        assert!(vault.local_backup_encryption_available());
        assert!(vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
        let source = vault.local_backups_dir().join("backup-1-before_restore.json");
        fs::create_dir_all(vault.local_backups_dir()).unwrap();
        fs::write(&source, b"{not json").unwrap();
        assert!(vault.restore_local_backup(&source).is_err());
        assert!(vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
        assert_eq!(fs::read(&source).unwrap(), b"{not json");
        vault.store_secret(LOCAL_BACKUP_KEY_SECRET, "invalid-test-data").unwrap();
        assert!(!vault.local_backup_encryption_available());
        assert_eq!(vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().as_deref(), Some("invalid-test-data"));
    }

    #[test]
    fn local_backup_version_change_runs_once_per_version() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        assert!(!vault.ensure_app_version_backup("1.0.0").unwrap());
        assert!(vault.list_local_backups().unwrap().is_empty());
        vault
            .upsert_host(Host {
                id: "gamma".into(),
                label: "gamma".into(),
                hostname: "gamma.example.com".into(),
                username: "root".into(),
                ..Host::default()
            })
            .unwrap();
        let dir = profile.path().join("checkpoints");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("sync-runtime-state.json"), r#"{"localVersion":12}"#).unwrap();
        vault.set_local_backup_retention(1).unwrap();
        let first = vault.create_local_backup("manual").unwrap().unwrap();
        let ciphertext = fs::read(&first).unwrap();
        let slot = vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().unwrap();
        vault.upsert_host(Host {
            id: "gamma".into(), label: "Edited".into(), hostname: "gamma.example.com".into(),
            username: "root".into(), ..Host::default()
        }).unwrap();
        let stamp = profile.path().join("local-vault-backup-last-app-version");
        let sibling = netcatty_domain::storage::encode_backup_key(&netcatty_domain::storage::generate_backup_key());
        vault.store_secret(LOCAL_BACKUP_KEY_SECRET, &sibling).unwrap();
        assert!(vault.create_local_backup("manual").is_err());
        assert!(vault.ensure_app_version_backup("1.1.0").is_err());
        assert_eq!(fs::read_to_string(&stamp).unwrap(), "1.0.0");
        assert_eq!(fs::read(&first).unwrap(), ciphertext);
        assert_eq!(vault.list_local_backups().unwrap().len(), 1);
        vault.delete_secret(LOCAL_BACKUP_KEY_SECRET).unwrap();
        assert!(vault.ensure_app_version_backup("1.1.0").is_err());
        assert_eq!(fs::read_to_string(&stamp).unwrap(), "1.0.0");
        assert_eq!(fs::read(&first).unwrap(), ciphertext);
        assert!(vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
        vault.store_secret(LOCAL_BACKUP_KEY_SECRET, &slot).unwrap();
        assert!(vault.ensure_app_version_backup("1.1.0").unwrap());
        assert_eq!(fs::read_to_string(&stamp).unwrap(), "1.1.0");
        assert!(!vault.ensure_app_version_backup("1.1.0").unwrap());
        let backups = vault.list_local_backups().unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].reason, "app_version_change");
        let versions = &backups[0].versions;
        assert_eq!(versions.source_app_version.as_deref(), Some("1.0.0"));
        assert_eq!(versions.target_app_version.as_deref(), Some("1.1.0"));
        assert_eq!(versions.sync_data_version, Some(12));
    }

    #[test]
    fn duplicate_note_id_repair_survives_reopen_restore_and_payload_replacement() {
        let dir = temp_dir("duplicate-note-ids");
        let store = FileVaultStore::with_dir(dir.clone());
        let mut snapshot = VaultSnapshot::default();
        snapshot.payload.notes = (0..3).map(|n| serde_json::from_value(serde_json::json!({
            "id": "note-3", "title": format!("Note {n}"), "content": format!("Body {n}"),
            "createdAt": 1 + n, "updatedAt": 3 + n, "order": 2 - n,
            "linkedHostIds": [format!("host-{n}")], "futureNote": [n]
        })).unwrap()).collect();
        let verify = |fixed: &[Note]| {
            assert_eq!(fixed.len(), snapshot.payload.notes.len());
            assert_eq!(fixed[0].id, "note-3");
            assert_ne!(fixed[1].id, fixed[2].id);
            for (index, (old, new)) in snapshot.payload.notes.iter().zip(fixed).enumerate() {
                if index != 0 { assert_eq!(Uuid::parse_str(&new.id).unwrap().get_version_num(), 4); }
                let mut expected = old.clone();
                expected.id.clone_from(&new.id);
                assert_eq!(&expected, new);
            }
        };
        store.save_snapshot(&snapshot).unwrap();
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        secrets.set_secret(LOCAL_BACKUP_KEY_SECRET, &netcatty_domain::storage::encode_backup_key(&[7u8; 32])).unwrap();
        let backup = store.create_backup("legacy-ids", 20, &[7u8; 32]).unwrap().unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let opens: Vec<_> = (0..2).map(|_| {
            let barrier = barrier.clone();
            let dir = dir.clone();
            let secrets = secrets.clone();
            std::thread::spawn(move || {
                barrier.wait();
                VaultRuntime::open_with_store(FileVaultStore::with_dir(dir), secrets.clone()).unwrap().payload().notes.clone()
            })
        }).collect();
        let repaired: Vec<_> = opens.into_iter().map(|open| open.join().unwrap()).collect();
        verify(&repaired[0]);
        assert_eq!(repaired[0], repaired[1]);
        let mut vault = VaultRuntime::open_with_store(FileVaultStore::with_dir(dir.clone()), secrets.clone()).unwrap();
        assert_eq!(vault.payload().notes, repaired[0]);
        vault.restore_local_backup(&backup).unwrap();
        verify(&vault.payload().notes);
        assert_eq!(vault.reopen().unwrap().payload().notes, vault.payload().notes);
        vault.replace_payload(snapshot.payload.clone()).unwrap();
        verify(&vault.payload().notes);
        assert_eq!(vault.reopen().unwrap().payload().notes, vault.payload().notes);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn removing_a_jump_also_cleans_references_created_in_another_window() {
        use netcatty_domain::models::{HostChainConfig,GroupConfig};
        let dir=temp_dir("delete-concurrent-jump");
        let mut first=VaultRuntime::open_in_dir(dir.clone(),true).unwrap();
        first.upsert_host(Host{id:"jump".into(),label:"jump".into(),hostname:"fixture.invalid".into(),..Default::default()}).unwrap();
        let mut second=first.reopen().unwrap();
        let chain=Some(HostChainConfig{host_ids:vec!["jump".into()],..Default::default()});
        let mut data=second.payload().clone();
        data.custom_groups.push("Ungrouped".into());
        data.group_configs.push(GroupConfig{path:"Ungrouped".into(),host_chain:chain.clone(),..Default::default()});
        data.hosts.push(Host{id:"other".into(),label:"other".into(),hostname:"fixture.invalid".into(),group:Some("Ungrouped".into()),host_chain:chain,..Default::default()});
        second.replace_payload(data).unwrap();
        first.delete_host("jump").unwrap();
        let current=first.reopen().unwrap();
        assert!(current.find_domain_host("jump").is_none());
        assert!(current.find_domain_host("other").unwrap().host_chain.as_ref().unwrap().host_ids.is_empty());
        assert!(current.payload().group_configs.iter().find(|g|g.path=="Ungrouped").unwrap().host_chain.as_ref().unwrap().host_ids.is_empty());
        assert!(current.to_ui_host_groups().iter().any(|g|g.path=="Ungrouped" && g.hosts.iter().any(|h|h.id=="other")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn host_removal_cleans_only_deleted_hosts_and_retries_a_locked_keychain_after_restart() {
        use std::sync::atomic::{AtomicBool,Ordering};
        #[derive(Default)]
        struct FixtureStore { entries:MemorySecretStore, locked:AtomicBool }
        impl SecretStore for FixtureStore {
            fn get_secret(&self,key:&str)->Result<Option<String>,DomainError> { self.entries.get_secret(key) }
            fn set_secret(&self,key:&str,value:&str)->Result<(),DomainError> { self.entries.set_secret(key,value) }
            fn delete_secret(&self,key:&str)->Result<(),DomainError> {
                if self.locked.load(Ordering::Relaxed) { return Err(DomainError::SecretStore("locked".into())); }
                self.entries.delete_secret(key)
            }
        }
        let dir=temp_dir("delete-host-password");
        let store=FileVaultStore::with_dir(dir.clone());
        let secrets=Arc::new(FixtureStore::default());
        let mut vault=VaultRuntime::open_with_store(store.clone(),secrets.clone()).unwrap();
        for id in ["one","two","three"] {
            vault.upsert_host(Host {id:id.into(),label:id.into(),hostname:format!("{id}.invalid"),..Default::default()}).unwrap();
            vault.store_secret(&format!("host:password:{id}"),"fixture").unwrap();
            vault.store_secret(&format!("host:proxy-password:{id}"),"fixture proxy").unwrap();
        }
        vault.delete_host("one").unwrap();
        assert!(vault.load_secret("host:password:one").unwrap().is_none());
        secrets.locked.store(true,Ordering::Relaxed);
        let retained=domain_host_to_ui(vault.find_domain_host("three").unwrap());
        let group=HostGroup{path:String::new(),name:String::new(),hosts:vec![retained]};
        assert!(vault.sync_from_ui_host_groups(&[group]).is_err());
        assert!(vault.find_domain_host("two").is_none());
        assert_eq!(vault.snapshot().pending_host_password_deletions,["two"]);
        drop(vault);
        secrets.locked.store(false,Ordering::Relaxed);
        let vault=VaultRuntime::open_with_store(store,secrets).unwrap();
        assert!(vault.load_secret("host:password:two").unwrap().is_none());
        assert!(vault.load_secret("host:proxy-password:two").unwrap().is_none());
        assert!(vault.load_secret("host:proxy-password:three").unwrap().is_some());
        assert_eq!(vault.load_secret("host:password:three").unwrap().as_deref(),Some("fixture"));
        assert!(vault.snapshot().pending_host_password_deletions.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deleting_a_snippet_preserves_unrelated_sparse_orders() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let payload = &mut vault.snapshot.payload;
        payload.snippets = serde_json::from_value(serde_json::json!([
            {"id":"s","label":"Remove","command":"pwd"}
        ])).unwrap();
        payload.notes = serde_json::from_value(serde_json::json!([
            {"id":"a","title":"A","content":"one","createdAt":10,"updatedAt":20},
            {"id":"b","title":"B","content":"two","createdAt":11,"updatedAt":21,"order":500}
        ])).unwrap();
        payload.port_forwarding_rules = serde_json::from_value(serde_json::json!([
            {"id":"p","label":"P","type":"dynamic","localPort":1080,"bindAddress":"127.0.0.1","createdAt":10},
            {"id":"q","label":"Q","type":"dynamic","localPort":1081,"bindAddress":"127.0.0.1","createdAt":11,"order":500}
        ])).unwrap();
        vault.save().unwrap();
        let before = vault.payload().clone();
        let mut pages = vault.to_ui_subpages();
        pages.snippets.items.clear();
        vault.sync_from_ui_subpages(&pages).unwrap();
        let reopened = vault.reopen().unwrap();
        assert!(reopened.payload().snippets.is_empty());
        assert_eq!(reopened.payload().port_forwarding_rules, before.port_forwarding_rules);
        assert_eq!(reopened.payload().notes, before.notes);
    }

    #[test]
    fn root_snippets_and_target_selection_round_trip_without_unrelated_changes() {
        let dir=temp_dir("root-snippet-targets");
        let mut vault=VaultRuntime::open_in_dir(dir.clone(),true).unwrap();
        let mut payload=vault.payload().clone();
        let minimal:Snippet=serde_json::from_value(serde_json::json!({"id":"s","label":"Root item","command":"pwd","future":"kept"})).unwrap();
        payload.snippets=vec![minimal.clone()];
        vault.replace_payload(payload).unwrap();
        let mut state=vault.to_ui_subpages();
        assert!(state.snippets.items[0].package_path.is_empty());
        state.notes.groups.push("new notes folder".into());
        vault.sync_from_ui_subpages(&state).unwrap();
        assert_eq!(vault.payload().snippets,[minimal]);
        let options=state.snippets.item_options.get_mut("s").unwrap();
        options.target_ids=vec!["workstation".into()];
        options.target_groups=Some(vec!["Development".into()]);
        vault.sync_from_ui_subpages(&state).unwrap();
        let restored=vault.reopen().unwrap().to_ui_subpages();
        assert_eq!(restored.snippets.item_options["s"].target_ids,["workstation"]);
        assert_eq!(restored.snippets.item_options["s"].target_groups.as_ref().unwrap(),&["Development"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saving_a_vault_page_preserves_note_dates_root_notes_and_empty_folders() {
        let dir=std::env::temp_dir().join(format!("netcatty-note-roundtrip-{}",uuid::Uuid::new_v4()));
        let mut vault=super::VaultRuntime::open_in_dir(dir.clone(),true).unwrap();
        let note:super::Note=serde_json::from_value(serde_json::json!({
            "id":"n","title":"notes","content":"initial","createdAt":101,"updatedAt":202,"order":17,"futureField":"kept"
        })).unwrap();
        vault.snapshot.payload.notes=vec![note.clone()];
        vault.snapshot.payload.note_groups=vec!["Empty".into()];
        let mut pages=vault.to_ui_subpages();
        assert_eq!(pages.notes.notes[0].group, "");
        assert_eq!(pages.notes.groups, ["Empty"]);
        vault.sync_from_ui_subpages(&pages).unwrap();
        assert_eq!(vault.snapshot.payload.notes[0], note);
        pages.notes.notes[0].markdown="edited".into();
        pages.notes.groups.push("Nested/Empty".into());
        vault.sync_from_ui_subpages(&pages).unwrap();
        drop(vault);
        let vault=super::VaultRuntime::open_in_dir(dir.clone(),true).unwrap();
        let saved=&vault.payload().notes[0];
        assert_eq!((saved.created_at,saved.order,saved.content.as_str()),(101,Some(17),"edited"));
        assert!(saved.updated_at>202);
        assert_eq!(saved.extras, note.extras);
        assert_eq!(vault.to_ui_subpages().notes.groups,["Empty","Nested/Empty"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn initial_snippets_appear_on_first_launch_and_stay_deleted_after_restart() {
        if super::should_seed_test_lab() { return; }
        let dir=std::env::temp_dir().join(format!("netcatty-initial-snippets-{}",uuid::Uuid::new_v4()));
        let mut vault=super::VaultRuntime::open_in_dir(dir.clone(),true).unwrap();
        assert!(vault.payload().hosts.is_empty());
        let labels:Vec<_>=vault.payload().snippets.iter().map(|s|s.label.as_str()).collect();
        assert_eq!(labels,["Check Disk Space","Tail System Log","Update Ubuntu"]);
        vault.snapshot.payload.snippets.clear();
        vault.save().unwrap();
        drop(vault);
        let reopened=super::VaultRuntime::open_in_dir(dir.clone(),true).unwrap();
        assert!(reopened.payload().snippets.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fresh_vault_starts_empty_and_opt_in_test_lab_roundtrips() {
        let dir = temp_dir("seed");
        // Without NETCATTY_GPUI_SEED_TEST_LAB=1, a brand-new vault starts completely empty.
        let mut rt = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        assert!(rt.payload().hosts.is_empty());
        assert!(rt.to_ui_host_groups().is_empty());

        // Opt-in Test Lab snapshot has ONLY the 3 local test lab hosts and zero demo fixtures.
        let lab = build_test_lab_snapshot();
        assert_eq!(lab.payload.hosts.len(), 3);
        assert!(lab
            .payload
            .hosts
            .iter()
            .any(|h| h.hostname == "127.0.0.1" && h.port == Some(22222)));
        assert!(lab
            .payload
            .hosts
            .iter()
            .any(|h| h.hostname == "127.0.0.1" && h.port == Some(22223)));
        assert!(lab
            .payload
            .hosts
            .iter()
            .any(|h| h.hostname == "127.0.0.1" && h.port == Some(15900)));

        rt.replace_payload(lab.payload).unwrap();
        let mut groups_mut = rt.to_ui_host_groups();
        groups_mut[0].hosts[0].label = "Renamed Lab Host".into();
        rt.sync_from_ui_host_groups(&groups_mut).unwrap();

        // Reload from disk and verify persistence
        let reloaded = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let re_groups = reloaded.to_ui_host_groups();
        assert!(re_groups
            .iter()
            .any(|g| g.hosts.iter().any(|h| h.label == "Renamed Lab Host")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generated_rsa_and_ecdsa_use_the_requested_size() {
        if Command::new("ssh-keygen").arg("-V").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        for (algorithm, expected) in [(KeyType::Rsa, 2048), (KeyType::Ecdsa, 384)] {
            let generated = vault.generate_ssh_key_with_options(
                "size fixture",
                algorithm,
                None,
                SshKeyGenerationOptions { bits: Some(expected), ..Default::default() },
            ).unwrap();
            let public_file = dir.path().join("fixture.pub");
            fs::write(&public_file, generated.key.public_key.as_ref().unwrap()).unwrap();
            let output = Command::new("ssh-keygen").args(["-l", "-f"]).arg(public_file).output().unwrap();
            assert!(output.status.success());
            let fingerprint = String::from_utf8(output.stdout).unwrap();
            assert_eq!(fingerprint.split_whitespace().next().unwrap().parse::<u32>().unwrap(), expected);
            assert_eq!(generated.key.key_size, Some(expected));
        }
    }

    #[test]
    fn generated_key_passphrase_is_remembered_only_when_requested() {
        if Command::new("ssh-keygen").arg("-V").output().is_err() { return; }
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        for remember in [false, true] {
            let password = "fixture-generation-passphrase";
            let key = vault.generate_ssh_key_with_passphrase_storage(
                "fixture", KeyType::Ed25519, Some(password), remember
            ).unwrap().key;
            assert_eq!(key.save_passphrase, Some(remember));
            let reopened = vault.reopen().unwrap();
            assert_eq!(reopened.load_secret(&format!("key:{}:passphrase", key.id)).unwrap().as_deref(), remember.then_some(password));
            assert!(key.passphrase.is_none());
            assert!(!fs::read_to_string(dir.path().join("vault.json")).unwrap().contains(password));
            let path = dir.path().join("generated.key");
            fs::write(&path, key.private_key).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            }
            let unlock = |pass: &str| Command::new("ssh-keygen").args(["-y", "-P", pass, "-f"]).arg(&path).output().unwrap().status.success();
            assert!(!unlock(""));
            assert!(unlock(password));
        }
        let legacy = vault.generate_ssh_key("legacy caller", KeyType::Ed25519, Some("fixture-legacy")).unwrap().key;
        assert_eq!(vault.load_secret(&format!("key:{}:passphrase", legacy.id)).unwrap().as_deref(), Some("fixture-legacy"));
    }

    #[test]
    fn failed_key_changes_restore_secrets_links_and_prior_commits() {
        use std::sync::Mutex;
        #[derive(Default)]
        struct RecordedSecrets(Mutex<BTreeMap<String, String>>, std::sync::atomic::AtomicBool);
        impl SecretStore for RecordedSecrets {
            fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
                Ok(self.0.lock().unwrap().get(key).cloned())
            }
            fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
                if self.1.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(DomainError::SecretStore("Fixture storage is locked.".into()));
                }
                self.0.lock().unwrap().insert(key.into(), value.into()); Ok(())
            }
            fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
                self.0.lock().unwrap().remove(key); Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(RecordedSecrets::default());
        let mut vault = VaultRuntime::open_with_store(FileVaultStore::with_dir(dir.path().into()), secrets.clone()).unwrap();
        let mut peer = vault.reopen().unwrap();
        // Reusing the same key would return the existing entry before testing either write.
        let import = |v: &mut VaultRuntime, label: &str| {
            v.import_ssh_key_full(label, &format!("fixture-private-{label}"), None, None, None, Some("fixture-secret"), true)
        };
        let key = import(&mut vault, "Kept key").unwrap();
        let mut identity: netcatty_domain::models::Identity = serde_json::from_value(serde_json::json!({
            "id":"owner","label":"Account","username":"account","authMethod":"key","created":1
        })).unwrap();
        identity.key_id = Some(key.id.clone());
        vault.edit_identity("owner", Some(identity), None).unwrap();
        vault.upsert_host(Host {
            id: "uses-key".into(), label: "Owner".into(), hostname: "localhost".into(),
            identity_file_id: Some(key.id.clone()), ..Default::default()
        }).unwrap();
        let secret_key = format!("key:{}:passphrase", key.id);
        let old = vault.snapshot.clone();
        let file = dir.path().join("vault.json");
        let bytes = fs::read(&file).unwrap();
        secrets.1.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(import(&mut vault, "Secret failure").is_err());
        assert_eq!(vault.snapshot, old);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        secrets.1.store(false, std::sync::atomic::Ordering::Relaxed);

        let lock = dir.path().join("vault.lock");
        fs::rename(&lock, dir.path().join("held")).unwrap();
        fs::create_dir(&lock).unwrap();
        assert!(import(&mut vault, "Import failure").is_err());
        assert!(vault.import_ssh_key("Legacy import", "fixture PRIVATE KEY material", None, None).is_err());
        assert!(vault.import_certificate("Signed", "Fixture", "account", "fixture-certificate").is_err());
        assert!(vault.update_ssh_key(&key.id, "Edited", "replacement", "", "", "fixture-replacement", true).is_err());
        assert!(vault.delete_ssh_key(&key.id).is_err());
        if Command::new("ssh-keygen").arg("-V").output().is_ok() {
            assert!(vault.generate_ssh_key("Failed generation", KeyType::Ed25519, Some("temporary-fixture")).is_err());
        }
        assert_eq!(vault.snapshot, old);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(secrets.0.lock().unwrap().len(), 2);
        assert_eq!(vault.load_secret(&secret_key).unwrap().as_deref(), Some("fixture-secret"));
        assert!(vault.load_secret(&secret_seal::key_private_key_slot(&key.id)).unwrap().is_some());
        fs::remove_dir(&lock).unwrap();
        fs::rename(dir.path().join("held"), &lock).unwrap();

        let other = import(&mut peer, "Other window").unwrap();
        vault.update_ssh_key(&key.id, "Retried", "replacement", "", "", "fixture-replacement", true).unwrap();
        assert_eq!(vault.load_secret(&secret_key).unwrap().as_deref(), Some("fixture-replacement"));
        let disk = vault.reopen().unwrap();
        assert_eq!(disk.payload().keys.len(), 2);
        assert!(disk.payload().keys.iter().any(|k| k.id == other.id));
        assert_eq!(disk.payload().identities[0].key_id.as_ref(), Some(&key.id));
        assert!(vault.delete_ssh_key(&key.id).unwrap());
        let disk = vault.reopen().unwrap();
        assert_eq!(disk.payload().keys.len(), 1);
        assert_eq!(disk.payload().keys[0].id, other.id);
        assert!(disk.payload().hosts[0].identity_file_id.is_none());
        assert!(disk.payload().identities[0].key_id.is_none());
        assert_eq!(disk.load_secret(&secret_key).unwrap(), None);
    }

    #[test]
    fn additive_host_imports_leave_existing_identity_passwords_intact() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        vault.replace_payload(serde_json::from_value(serde_json::json!({
            "identities":[{"id":"i","label":"saved","username":"ops","authMethod":"password",
                "created":1,"password":"fixture"}]
        })).unwrap()).unwrap();

        vault.import_from_str(ImportFormat::Csv, "Label,Hostname\nFirst,one.invalid\n").unwrap();
        let mut reopened = vault.reopen().unwrap();
        assert_eq!(reopened.identity_password(&reopened.payload().identities[0]).unwrap().as_deref(), Some("fixture"));
        reopened.agent_import_hosts(ImportFormat::Csv, "Label,Hostname\nSecond,two.invalid\n", true, false).unwrap();
        let mut saved = reopened.reopen().unwrap();
        assert_eq!(saved.payload().hosts.len(), 2);
        assert_eq!(saved.identity_password(&saved.payload().identities[0]).unwrap().as_deref(), Some("fixture"));

        saved.replace_payload(SyncPayload::default()).unwrap();
        assert_eq!(saved.load_secret("identity:password:i").unwrap(), None);
    }

    #[test]
    fn import_export_known_hosts_and_real_keygen() {
        let dir = temp_dir("ops");
        let mut rt = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();

        let csv = "label,hostname,port,username,protocol,group,tags\nAPI,10.5.0.1,2222,ops,ssh,Cloud,api;prod\n";
        let res = rt.import_from_str(ImportFormat::Csv, csv).unwrap();
        assert_eq!(res.hosts.len(), 1);
        let ssh_export = rt.export_hosts(ExportFormat::OpenSshConfig).unwrap();
        assert!(ssh_export.contains("Host API"));

        // Known hosts import & dedup
        let kh = "[127.0.0.1]:22222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n";
        let mut another_window = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let key = kh.split_whitespace().nth(2).unwrap();
        let source = format!("{kh}@revoked revoked.test ssh-ed25519 {key}\n@cert-authority *.test ssh-ed25519 {key}\ngithub.com ssh-ed25519 {key}\n");
        assert_eq!(rt.import_known_hosts_str(&source).unwrap(), 1);
        assert_eq!(another_window.import_known_hosts_str(kh).unwrap(), 0);
        let before = rt.payload().known_hosts.clone();
        let alternate = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
        assert_eq!(rt.import_known_hosts_str(&format!("[127.0.0.1]:22222 {alternate}")).unwrap(), 0);
        assert_eq!(rt.payload().known_hosts, before);
        let sub = rt.to_ui_subpages();
        assert_eq!(sub.known_hosts.ssh_hosts.len(), 1);
        let public_key = format!("ssh-ed25519 {key}");
        assert_eq!(before[0].public_key, public_key);
        let fp = netcatty_domain::credentials::fingerprint_from_public_key(Some(&public_key));
        assert_eq!(sub.known_hosts.ssh_hosts[0].fingerprint, fp);
        // Checked against the Electron domain/knownHosts.ts implementation for this public key.
        assert_eq!(fp, "+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU");
        let mut legacy = rt.payload().clone();
        legacy.known_hosts[0].public_key = key.into();
        legacy.known_hosts[0].fingerprint = Some(key.into());
        rt.replace_payload(legacy).unwrap();
        let refreshed = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        assert_eq!(refreshed.payload().known_hosts[0].fingerprint.as_deref(), Some(fp.as_str()));
        assert_eq!(refreshed.payload().known_hosts[0].public_key, public_key);
        assert_eq!(refreshed.store.load_snapshot().unwrap().payload.known_hosts, before);

        // Real ssh-keygen Ed25519 test (when ssh-keygen is installed on macOS/Linux)
        if Command::new("ssh-keygen").arg("-V").output().is_ok() {
            let gen = rt.generate_ssh_key("unit-test-ed25519", KeyType::Ed25519, None).unwrap();
            assert_eq!(gen.key.label, "unit-test-ed25519");
            assert!(gen.key.public_key.as_deref().unwrap().trim_end().ends_with(" unit-test-ed25519@netcatty"));
            assert!(gen.key.private_key.contains("BEGIN OPENSSH PRIVATE KEY"));
            assert!(gen.fingerprint.starts_with("SHA256:"));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rd_cert_add_delete_clear_and_metadata_survive_reopen() {
        use crate::chrome::vault::known_hosts::KnownHostsAction;

        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();

        let existing = RemoteDesktopCert {
            id: "rdc-existing".into(),
            hostname: "win-prod.local".into(),
            port: 3389,
            protocol: "rdp".into(),
            subject: "CN=win-prod.local".into(),
            fingerprint_sha256: "AA:BB:CC:DD:EE:FF".into(),
            trusted_at: 123_456_789,
            expires_at: Some(1_893_456_000_000),
            extras: BTreeMap::from([("issuer".into(), serde_json::json!("CN=Corp CA"))]),
        };
        let mut payload = vault.payload().clone();
        payload.remote_desktop_certs = vec![existing.clone()];
        vault.replace_payload(payload).unwrap();

        let mut ui = vault.to_ui_subpages();
        assert_eq!(ui.known_hosts.rd_certs.len(), 1);
        ui.known_hosts.rd_certs.push(RdCertItem {
            id: "rdc-vnc".into(),
            hostname: "mac-mini.local".into(),
            port: 5900,
            subject: "CN=mac-mini.local".into(),
            sha256: "11:22:33:44".into(),
            expires: "Pinned".into(),
            details: Default::default(),
        });
        vault.sync_from_ui_subpages(&ui).unwrap();

        let mut reopened = vault.reopen().unwrap();
        assert_eq!(reopened.payload().remote_desktop_certs.len(), 2);
        assert_eq!(reopened.payload().remote_desktop_certs[0], existing);
        assert_eq!(reopened.payload().remote_desktop_certs[1].protocol, "vnc");
        assert_eq!(reopened.payload().remote_desktop_certs[1].expires_at, None);

        let mut ui = reopened.to_ui_subpages();
        ui.known_hosts.apply(KnownHostsAction::DeleteRdCert("rdc-existing".into()));
        reopened.sync_from_ui_subpages(&ui).unwrap();
        let mut reopened_after_del = reopened.reopen().unwrap();
        assert_eq!(reopened_after_del.payload().remote_desktop_certs.len(), 1);
        assert_eq!(reopened_after_del.payload().remote_desktop_certs[0].id, "rdc-vnc");

        let mut ui = reopened_after_del.to_ui_subpages();
        ui.known_hosts.apply(KnownHostsAction::ClearAllRdCerts);
        reopened_after_del.sync_from_ui_subpages(&ui).unwrap();
        let reopened_after_clear = reopened_after_del.reopen().unwrap();
        assert!(reopened_after_clear.payload().remote_desktop_certs.is_empty());
        assert!(reopened_after_clear.to_ui_subpages().known_hosts.rd_certs.is_empty());
    }

    #[test]
    fn convert_known_host_to_host_assigns_uuid_and_persists_backlink() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let mut payload = vault.payload().clone();
        payload.known_hosts.push(netcatty_domain::models::KnownHost {
            id: "kh-convert-1".into(),
            hostname: "bastion.example.com".into(),
            port: 2222,
            key_type: "ssh-ed25519".into(),
            public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl".into(),
            fingerprint: Some("+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU".into()),
            discovered_at: 1000,
            last_seen: Some(1000),
            converted_to_host_id: None,
            order: None,
            extras: BTreeMap::new(),
        });
        vault.replace_payload(payload).unwrap();

        let created = vault
            .convert_known_host_to_host("kh-convert-1")
            .unwrap()
            .expect("host created");
        let parsed = Uuid::parse_str(&created.id).expect("real UUID");
        assert_eq!(parsed.get_version(), Some(uuid::Version::Random));
        assert!(!created.id.starts_with("host-kh-"));
        assert_eq!(created.hostname, "bastion.example.com");
        assert_eq!(created.port, Some(2222));
        assert_eq!(created.ssh_input_compatibility, Some(false));
        assert_eq!(
            vault.payload().known_hosts[0].converted_to_host_id.as_deref(),
            Some(created.id.as_str())
        );

        // Idempotent while the converted host still exists.
        assert!(vault.convert_known_host_to_host("kh-convert-1").unwrap().is_none());
        assert_eq!(vault.payload().hosts.len(), 1);

        // Survives reopen.
        let mut reopened = vault.reopen().unwrap();
        let sub = reopened.to_ui_subpages();
        assert_eq!(
            sub.known_hosts.ssh_hosts[0].converted_to_host_id.as_deref(),
            Some(created.id.as_str())
        );
        assert!(sub.known_hosts.is_converted(&sub.known_hosts.ssh_hosts[0]));

        // Deleting the converted host re-enables conversion.
        assert!(reopened.delete_host(&created.id).unwrap());
        let sub_after_del = reopened.to_ui_subpages();
        assert!(!sub_after_del.known_hosts.is_converted(&sub_after_del.known_hosts.ssh_hosts[0]));
        let recreated = reopened
            .convert_known_host_to_host("kh-convert-1")
            .unwrap()
            .expect("host recreated after previous host deletion");
        assert_ne!(recreated.id, created.id);
    }

    #[test]
    fn export_netcatty_json_includes_all_vault_collections() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        vault
            .save_host_form_with_password(
                Host {
                    id: "host-json-1".into(),
                    label: "Web".into(),
                    hostname: "web.internal".into(),
                    group: Some("Prod".into()),
                    ..Host::default()
                },
                Some("host-secret".into()),
            )
            .unwrap();
        vault
            .import_ssh_key_full("Prod Key", "priv-pem", None, None, None, None, false)
            .unwrap();
        let mut ui = vault.to_ui_subpages();
        ui.notes.groups.push("Runbooks".into());
        vault.sync_from_ui_subpages(&ui).unwrap();

        let json_str = vault.export_hosts(ExportFormat::NetcattyJson).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed["hosts"][0]["id"], "host-json-1");
        assert_eq!(parsed["hosts"][0]["password"], "host-secret");
        assert_eq!(parsed["keys"][0]["label"], "Prod Key");
        assert_eq!(parsed["customGroups"][0], "Prod");
        assert_eq!(parsed["noteGroups"][0], "Runbooks");
        assert!(parsed.get("snippets").is_some());
        assert!(parsed.get("knownHosts").is_some());
    }
}

#[cfg(test)]
mod host_form_secret_tests{
    use super::*;
    #[test]
    fn serial_blank_password_survives_portable_backup_and_import() {
        let root = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.path().join("source"), true).unwrap();
        let mut payload = vault.payload().clone();
        for (id, protocol, password) in [
            ("empty-serial", BuiltInHostProtocol::Serial, Some("")),
            ("absent-serial", BuiltInHostProtocol::Serial, None),
            ("empty-ssh", BuiltInHostProtocol::Ssh, Some("")),
        ] {
            payload.hosts.push(Host {
                id: id.into(),
                hostname: id.into(),
                protocol: Some(DomainProto::BuiltIn(protocol)),
                password: password.map(str::to_owned),
                save_password: Some(false),
                ..Host::default()
            });
        }
        vault.replace_payload(payload).unwrap();
        let portable = vault.portable_payload().unwrap();
        let password = |id| portable.hosts.iter().find(|host| host.id == id).unwrap().password.as_deref();
        assert_eq!(password("empty-serial"), Some(""));
        assert_eq!(password("absent-serial"), None);
        assert_eq!(password("empty-ssh"), None);

        let mut restored = VaultRuntime::open_in_dir(root.path().join("restored"), true).unwrap();
        restored.replace_payload(portable).unwrap();
        let restored = restored.reopen().unwrap();
        let empty = restored.find_domain_host("empty-serial").unwrap();
        let absent = restored.find_domain_host("absent-serial").unwrap();
        assert!(empty.password.is_none());
        assert_eq!(empty.extras["gpuiHostPassword"], true);
        assert_eq!(restored.host_serial_password(empty).unwrap().as_deref(), Some(""));
        assert_eq!(restored.host_serial_password(absent).unwrap(), None);
        assert!(!absent.extras.contains_key("gpuiHostPassword"));
    }

    #[test]
    fn failed_writer_cannot_undo_another_windows_saved_credentials() {
        use std::sync::{Barrier, mpsc};
        struct DelayedFailure {
            inner: MemorySecretStore,
            started: Barrier,
            resume: Barrier,
        }
        impl SecretStore for DelayedFailure {
            fn get_secret(&self,k:&str)->Result<Option<String>,DomainError>{self.inner.get_secret(k)}
            fn delete_secret(&self,k:&str)->Result<(),DomainError>{self.inner.delete_secret(k)}
            fn set_secret(&self,k:&str,v:&str)->Result<(),DomainError>{
                if v=="fail-this-proxy-write" {
                    self.started.wait();
                    self.resume.wait();
                    return Err(DomainError::SecretStore("fixture unavailable".into()));
                }
                self.inner.set_secret(k,v)
            }
        }
        let root=std::env::temp_dir().join(format!("netcatty-credential-overlap-{}",Uuid::new_v4()));
        let secrets=Arc::new(DelayedFailure{inner:MemorySecretStore::default(),started:Barrier::new(2),resume:Barrier::new(2)});
        let mut failed=VaultRuntime::open_with_store(FileVaultStore::with_dir(root.clone()),secrets.clone()).unwrap();
        let host=|label,proxy|Host{id:"a".into(),label,hostname:"a.invalid".into(),proxy_config:Some(serde_json::from_value(serde_json::json!({"type":"http","host":"proxy.invalid","port":443,"password":proxy})).unwrap()),..Default::default()};
        failed.save_host_form_with_password(host("A".into(),"initial-proxy"),Some("initial-ssh".into())).unwrap();
        let mut winning=failed.reopen().unwrap();
        let stale=failed.find_domain_host("a").unwrap().clone();
        let mut unrelated=failed.reopen().unwrap();
        let a=std::thread::spawn(move||failed.save_host_form_with_password(host("failed".into(),"fail-this-proxy-write"),Some("intermediate".into())));
        secrets.started.wait();
        let (signal,result)=mpsc::channel();
        let b=std::thread::spawn(move||{
            winning.save_host_form_with_password(host("winning".into(),"winning-proxy"),Some("winning-ssh".into())).unwrap();
            signal.send(()).unwrap();
        });
        let was_blocked=result.recv_timeout(std::time::Duration::from_millis(100)).is_err();
        secrets.resume.wait();
        assert!(a.join().unwrap().is_err());b.join().unwrap();
        assert!(was_blocked);
        let mut note=stale;note.notes=Some("second window".into());
        unrelated.save_edited_host(note,None).unwrap();
        let latest=unrelated.portable_payload().unwrap();
        let saved=&latest.hosts[0];
        assert_eq!(saved.password.as_deref(),Some("winning-ssh"));
        assert_eq!(saved.proxy_config.as_ref().unwrap().password.as_deref(),Some("winning-proxy"));
        assert_eq!(saved.label,"winning");
        assert_eq!(saved.notes.as_deref(),Some("second window"));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn importing_changed_destinations_drops_private_password_references() {
        let root=std::env::temp_dir().join(format!("netcatty-host-import-{}",Uuid::new_v4()));
        let store=FileVaultStore::with_dir(root.clone());
        let mut vault=VaultRuntime::open_with_store(store,Arc::new(MemorySecretStore::default())).unwrap();
        let mut host=Host{id:"a".into(),hostname:"a.invalid".into(),..Default::default()};
        host.proxy_config=Some(serde_json::from_value(serde_json::json!({"type":"http","host":"proxy.invalid","port":443,"password":"fixture-proxy"})).unwrap());
        vault.save_host_form_with_password(host,Some("fixture-ssh".into())).unwrap();
        let mut copy=vault.payload().clone();
        vault.replace_payload(copy.clone()).unwrap();
        assert_eq!(vault.portable_payload().unwrap().hosts[0].password.as_deref(),Some("fixture-ssh"));
        copy.hosts[0].hostname="other.invalid".into();
        copy.hosts[0].proxy_config.as_mut().unwrap().username=Some("other".into());
        vault.replace_payload(copy).unwrap();
        let exported=vault.portable_payload().unwrap();
        assert!(exported.hosts[0].password.is_none());
        assert!(exported.hosts[0].proxy_config.as_ref().unwrap().password.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn failed_form_write_restores_both_service_passwords_and_previous_host(){
        let root=std::env::temp_dir().join(format!("netcatty-host-rollback-{}",Uuid::new_v4()));
        let store=FileVaultStore::with_dir(root.clone());
        let mut vault=VaultRuntime::open_with_store(store.clone(),Arc::new(MemorySecretStore::default())).unwrap();
        let mut host=Host{id:"a".into(),label:"A".into(),hostname:"a.invalid".into(),..Default::default()};
        host.proxy_config=Some(serde_json::from_value(serde_json::json!({"type":"http","host":"proxy.invalid","port":443,"password":"fixture-before-proxy"})).unwrap());
        vault.save_host_form_with_password(host.clone(),Some("fixture-before-ssh".into())).unwrap();
        let saved=vault.find_domain_host("a").unwrap().clone();
        std::fs::remove_file(store.vault_file_path()).unwrap();std::fs::create_dir(store.vault_file_path()).unwrap();
        host.label="B".into();host.proxy_config.as_mut().unwrap().password=Some("fixture-after-proxy".into());
        assert!(vault.save_host_form_with_password(host,Some("fixture-after-ssh".into())).is_err());
        assert_eq!(vault.find_domain_host("a"),Some(&saved));
        assert_eq!(vault.load_secret("host:password:a").unwrap().as_deref(),Some("fixture-before-ssh"));
        assert_eq!(vault.host_proxy_password("a",saved.proxy_config.as_ref().unwrap()).unwrap().as_deref(),Some("fixture-before-proxy"));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod companion_desktop_tests {
    use super::*;

    #[test]
    fn companion_badges_skip_the_standalone_protocol_and_non_network_hosts() {
        assert_eq!(companion_desktops(HostProtocol::Ssh, true, true), (true, true));
        assert_eq!(companion_desktops(HostProtocol::Rdp, true, true), (false, true));
        assert_eq!(companion_desktops(HostProtocol::Vnc, true, true), (true, false));
        assert_eq!(companion_desktops(HostProtocol::Ssh, false, false), (false, false));
        assert_eq!(companion_desktops(HostProtocol::Serial, true, true), (false, false));
        assert_eq!(companion_desktops(HostProtocol::Local, true, true), (false, false));
    }
}


#[cfg(test)]
mod import_sources_tests {
    use super::*;

    fn vault() -> (tempfile::TempDir, VaultRuntime) {
        let dir = tempfile::tempdir().unwrap();
        let vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        (dir, vault)
    }

    #[test]
    fn named_sources_prefix_their_issues_with_the_file_name() {
        let (_dir, mut vault) = vault();
        let first = "Groups,Label,Hostname,Username,Port\nprod,Alpha,alpha.example.com,root,22\n,Broken,bad host name,root,22,\n";
        let second = "Groups,Label,Hostname,Username,Port\nprod,Beta,beta.example.com,root,22,\n";
        let sources = vec![
            ("first.csv".to_string(), first.to_string()),
            ("second.csv".to_string(), second.to_string()),
        ];
        let result = vault
            .import_named_texts_with(ImportFormat::Csv, &sources, None, None)
            .unwrap();
        assert_eq!(
            result.warnings,
            vec!["first.csv: CSV row 3: invalid hostname value \"bad host name\".".to_string()]
        );
        assert_eq!(result.stats.skipped, 1);
    }

    #[test]
    fn ssh_import_counts_source_patterns_before_merging_inline_jumps() {
        let (_dir, mut vault) = vault();
        let sources = vec![
            ("a.conf".to_string(), "Host alpha\n ProxyJump edge\n".to_string()),
            ("b.conf".to_string(), "Host beta\n ProxyJump edge\n".to_string()),
        ];
        let result = vault
            .import_named_texts_with(ImportFormat::OpenSshConfig, &sources, None, None)
            .unwrap();
        assert_eq!(result.stats.parsed, 2);
        assert_eq!(result.stats.imported, 3);
        assert_eq!(result.stats.duplicates, 1);
        let edge = result.hosts.iter().find(|h| h.hostname == "edge").unwrap();
        for host in result.hosts.iter().filter(|h| h.hostname != "edge") {
            assert_eq!(host.host_chain.as_ref().unwrap().host_ids, [edge.id.clone()]);
        }
    }

    #[test]
    fn duplicates_across_files_are_merged_and_counted() {
        let (_dir, mut vault) = vault();
        let first = "Groups,Label,Hostname,Username,Port,Tags\nprod,Alpha,alpha.example.com,root,22,one\n";
        let second = "Groups,Label,Hostname,Username,Port,Tags\nprod,Alpha again,alpha.example.com,root,22,two\nprod,Beta,beta.example.com,root,22,\n";
        let sources = vec![
            ("first.csv".to_string(), first.to_string()),
            ("second.csv".to_string(), second.to_string()),
        ];
        let result = vault
            .import_named_texts_with(ImportFormat::Csv, &sources, None, None)
            .unwrap();
        assert_eq!(result.stats.parsed, 3);
        assert_eq!(result.stats.skipped, 0);
        assert_eq!(result.stats.duplicates, 1);
        assert_eq!(result.stats.imported, 2);
        assert_eq!(result.hosts.len(), 2);
        let alpha = result
            .hosts
            .iter()
            .find(|host| host.hostname == "alpha.example.com")
            .unwrap();
        assert_eq!(alpha.tags, vec!["one".to_string(), "two".to_string()]);
    }

    #[test]
    fn finalshell_keeps_every_profile_across_files() {
        let (_dir, mut vault) = vault();
        let sources = vec![
            (
                "a.json".to_string(),
                r#"{"host":"one.invalid","name":"one","conection_type":100}"#.to_string(),
            ),
            (
                "b.json".to_string(),
                r#"{"host":"one.invalid","name":"two","conection_type":100}"#.to_string(),
            ),
        ];
        let result = vault
            .import_named_texts_with(ImportFormat::FinalShell, &sources, None, None)
            .unwrap();
        assert_eq!(result.hosts.len(), 2);
        assert_eq!(result.stats.duplicates, 0);
        assert_eq!(result.stats.imported, 2);
    }

    #[test]
    fn ppk_import_and_dedup_reuses_existing_key() {
        let (_dir, mut vault) = vault();
        let ppk_v3 = "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\nComment: test\nPublic-Lines: 1\nAAAAC3NzaC1lZDI1NTE5AAAA\nPrivate-Lines: 1\nAAAA\n";
        let first = vault
            .import_or_reuse_ssh_key("My PPK", ppk_v3, None, Some("/keys/id.ppk".into()))
            .unwrap();
        assert_eq!(first.key_type, KeyType::Ed25519);
        let reused_by_key = vault
            .import_or_reuse_ssh_key("Duplicate", ppk_v3, None, None)
            .unwrap();
        assert_eq!(reused_by_key.id, first.id);
        let reused_by_path = vault
            .import_or_reuse_ssh_key(
                "Duplicate Path",
                "PuTTY-User-Key-File-2: ssh-rsa\n",
                None,
                Some("/keys/id.ppk".into()),
            )
            .unwrap();
        assert_eq!(reused_by_path.id, first.id);
        assert_eq!(vault.payload().keys.len(), 1);
    }

    #[test]
    fn import_ssh_key_full_detects_ppk_and_deduplicates() {
        let (_dir, mut vault) = vault();
        let ppk_v3 = "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\nComment: test\nPublic-Lines: 1\nAAAAC3NzaC1lZDI1NTE5AAAA\nPrivate-Lines: 1\nAAAA\n";
        let first = vault
            .import_ssh_key_full(
                "Keychain PPK",
                ppk_v3,
                None,
                None,
                Some("/keys/keychain.ppk".into()),
                None,
                false,
            )
            .unwrap();
        assert_eq!(first.key_type, KeyType::Ed25519);
        let reused_by_key = vault
            .import_ssh_key_full("Dup", ppk_v3, None, None, None, None, false)
            .unwrap();
        assert_eq!(reused_by_key.id, first.id);
        let reused_by_path = vault
            .import_ssh_key_full(
                "Dup Path",
                "PuTTY-User-Key-File-2: ssh-rsa\n",
                None,
                None,
                Some("/keys/keychain.ppk".into()),
                None,
                false,
            )
            .unwrap();
        assert_eq!(reused_by_path.id, first.id);
        assert_eq!(vault.payload().keys.len(), 1);
    }
}

#[test]
fn host_reference_commit_reuses_peer_key_and_rolls_back_invalid_path() {
    use super::*;
    let root = tempfile::tempdir().unwrap();
    let mut first = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut peer = first.reopen().unwrap();
    let path = r"C:\Synthetic\My Key";
    let host = |id:&str| Host {id:id.into(),label:id.into(),hostname:format!("{id}.invalid"),..Default::default()};
    first.save_host_with_scripts(host("first"), None, vec![], None, Some(path)).unwrap();
    let initial=first.payload().keys[0].clone();
    assert_eq!(initial.label,"My Key");
    assert_eq!(initial.source,KeySource::Reference);
    peer.save_host_with_scripts(host("peer"), None, vec![], None, Some(path)).unwrap();
    let saved = first.reopen().unwrap();
    assert_eq!(saved.payload().keys,vec![initial.clone()]);
    assert_eq!(saved.payload().hosts.len(),2);
    for item in &saved.payload().hosts {
        assert_eq!(item.identity_file_id.as_deref(),Some(initial.id.as_str()));
        assert_eq!(item.identity_file_paths.as_deref(),Some([path.to_string()].as_slice()));
    }
    assert!(first.save_host_with_scripts(host("invalid"),Some(Some("fixture".into())),vec![],None,Some("illegal\npath")).is_err());
    assert!(first.load_secret("host:password:invalid").unwrap().is_none());
    let saved = first.reopen().unwrap();
    assert_eq!(saved.payload().keys.len(),1);
    assert_eq!(saved.payload().hosts.len(),2);
}

#[test]
fn folder_changes_preserve_note_times_but_moving_a_note_marks_it_modified() {
    use crate::chrome::vault::notes::{DropAt, NotesAction, TreeItem};
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.notes = serde_json::from_value(serde_json::json!([
        {"id":"a","title":"A","content":"test","group":"Work/Sub","createdAt":10,"updatedAt":20,"order":1},
        {"id":"b","title":"B","content":"old","group":"Work/Sub","createdAt":11,"updatedAt":21,"order":2}
    ])).unwrap();
    payload.note_groups = vec!["Work".into(), "Work/Sub".into(), "Team".into()];
    vault.replace_payload(payload).unwrap();
    let mut pages = vault.to_ui_subpages();
    pages.notes.apply(NotesAction::RenameGroup { old_path: "Work".into(), new_name: "Lab".into() });
    vault.sync_from_ui_subpages(&pages).unwrap();
    assert_eq!(vault.payload().notes[0].updated_at, 20);
    pages.notes.notes[1].markdown = "edited".into();
    pages.notes.apply(NotesAction::MoveTreeItem(
        TreeItem::Folder("Lab".into()), TreeItem::Folder("Team".into()), DropAt::Inside,
    ));
    vault.sync_from_ui_subpages(&pages).unwrap();
    drop(vault);
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    assert_eq!(vault.payload().notes[0].group.as_deref(), Some("Team/Lab/Sub"));
    assert_eq!(vault.payload().notes[0].updated_at, 20);
    assert!(vault.payload().notes[1].updated_at > 21);
    pages.notes.apply(NotesAction::MoveTreeItem(
        TreeItem::Note("a".into()), TreeItem::Root, DropAt::Inside,
    ));
    vault.sync_from_ui_subpages(&pages).unwrap();
    assert_eq!(vault.payload().notes[0].group, None);
    assert!(vault.payload().notes[0].updated_at > 20);
}

#[test]
fn shared_snapshot_preserves_rollback_and_rejoins_identical_data() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    let shared = |v: &VaultRuntime| std::sync::Arc::ptr_eq(&v.snapshot.0, &v.last_saved.lock().0);
    assert!(shared(&vault));
    let old = vault.snapshot.payload.synced_at;
    vault.snapshot.payload.synced_at = old + 1;
    vault.share_saved_snapshot();
    assert!(!shared(&vault));
    assert_eq!(vault.last_saved.lock().payload.synced_at, old);
    vault.snapshot.payload.synced_at = old;
    vault.share_saved_snapshot();
    assert!(shared(&vault));
    vault.snapshot.payload.synced_at += 1;
    vault.save().unwrap();
    assert!(shared(&vault));
}
