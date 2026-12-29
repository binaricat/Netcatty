//! Apply only changes made by this window to the latest on-disk vault.
//! Callers may keep displaying an older view after another window writes.
use super::{chat_sessions, DomainError, VaultRuntime, VaultSnapshot};
pub(super) use crate::runtime::merge_fields::merge_field;

impl VaultRuntime {
    pub(super) fn persist_window(
        &self,
        proposed: &super::SharedSnapshot,
        import_chats: bool,
    ) -> Result<(), DomainError> {
        self.persist_window_checked(proposed, import_chats, |_| Ok(()))
    }

    pub(super) fn persist_window_checked(
        &self,
        proposed: &super::SharedSnapshot,
        import_chats: bool,
        validate: impl Fn(&VaultSnapshot) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        self.persist_window_checked_and_update(proposed, import_chats, validate, |_| {})
    }

    pub(super) fn persist_window_checked_and_update(
        &self,
        proposed: &super::SharedSnapshot,
        import_chats: bool,
        validate: impl Fn(&VaultSnapshot) -> Result<(), DomainError>,
        update_merged: impl FnOnce(&mut VaultSnapshot),
    ) -> Result<(), DomainError> {
        let mut previous = self.last_saved.lock();
        let native = !self.store.shares_desktop();
        let mut prune_logs = false;
        self.store.edit_snapshot(|latest| {
            let replace_chats = !native && import_chats && proposed.payload.ai_sessions.is_some();
            if replace_chats {
                self.store.attach_chats(&mut latest.payload)?;
            }
            validate(latest)?;
            let chats = if replace_chats {
                if latest.payload.ai_sessions != proposed.payload.ai_sessions {
                    super::chat_proof::forget_all(self.store.root_dir())?;
                }
                latest.payload.ai_sessions = None;
                latest.payload.sync_meta = None;
                proposed.payload.ai_sessions.clone()
            } else if native && import_chats {
                if proposed.payload.ai_sessions.is_some() || previous.payload.ai_sessions.is_some() {
                    super::chat_proof::forget_all(self.store.root_dir())?;
                }
                chat_sessions::apply_import(
                    latest.payload.ai_sessions.take(),
                    previous.payload.ai_sessions.as_deref(),
                    proposed.payload.ai_sessions.as_deref(),
                )
            } else {
                latest.payload.ai_sessions.take()
            };
            // ChatSessionStore has its own message-level merge and deletion rules.
            let mut before = VaultSnapshot::clone(&previous);
            before.payload.ai_sessions = None;
            if !native {
                before.payload.sync_meta = None;
            }
            // The shared desktop adapter decrypts privateKey and totp.uri on
            // read and encrypts them inline on write. Electron cannot resolve
            // native keychain markers. Merge all three snapshots in the same form.
            if native {
                super::secret_seal::project_secrets_for_disk(&mut before);
                super::secret_seal::project_connection_logs_for_disk(&mut before.connection_logs);
            }

            let mut local = VaultSnapshot::clone(proposed);
            local.payload.ai_sessions = None;
            if !native {
                local.payload.sync_meta = None;
            }
            if native {
                super::secret_seal::seal_snapshot_secrets_for_disk(&*self.secrets, &mut local)?;
                super::secret_seal::write_connection_log_blobs_and_project(
                    self.root_dir(), &mut local.connection_logs,
                )?;
            }
            prune_logs = local.connection_logs != before.connection_logs;

            if *latest == before {
                *latest = local;
            } else if local != before {
                let to_json = |s: &VaultSnapshot| serde_json::to_value(s).map_err(storage_error);
                let merged = merge_field(
                    "",
                    Some(&to_json(&before)?),
                    Some(&to_json(&local)?),
                    Some(&to_json(latest)?),
                )?;
                *latest = serde_json::from_value(merged.expect("vault root is present"))
                    .map_err(storage_error)?;
            }
            if !proposed.pending_host_password_deletions.is_empty(){
                let removed=proposed.pending_host_password_deletions.iter().filter(|id|!latest.payload.hosts.iter().any(|h|&h.id==*id)).cloned().collect();
                netcatty_domain::host_tree::prune_jump_references(&mut latest.payload,&removed);
            }
            latest.payload.ai_sessions = chats;
            if replace_chats {
                latest.payload.sync_meta.clone_from(&proposed.payload.sync_meta);
            }
            update_merged(latest);
            if native {
                super::secret_seal::seal_snapshot_secrets_for_disk(&*self.secrets, latest)?;
                prune_logs |= latest.connection_logs.iter().any(|log| log.terminal_data.is_some());
                super::secret_seal::write_connection_log_blobs_and_project(
                    self.root_dir(), &mut latest.connection_logs,
                )?;
            }
            Ok(())
        })?;
        // Keep this window's own projection as its comparison point. A later
        // write from this same view must not delete unseen rows from other windows.
        let hosts_changed=previous.payload.hosts!=proposed.payload.hosts
            || previous.payload.extras.get("managedSources")!=proposed.payload.extras.get("managedSources");
        let chats_changed=import_chats && previous.payload.ai_sessions!=proposed.payload.ai_sessions;
        previous.clone_from(proposed);
        // Taking a mutable reference would copy the whole vault even when
        // every recording is already stored separately.
        if native && proposed.connection_logs.iter().any(|log| log.terminal_data.is_some()) {
            super::secret_seal::project_connection_logs_for_disk(&mut previous.connection_logs);
        }
        drop(previous);
        if native && prune_logs {
            super::secret_seal::prune_committed_connection_log_blobs(&self.store);
        }
        if chats_changed {super::chat_mirror::schedule(self.root_dir());}
        if hosts_changed {
            self.flush_managed_changes();
        }
        Ok(())
    }
}

fn storage_error(error: serde_json::Error) -> DomainError {
    DomainError::Storage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn first_notes_in_a_partial_vault_survive_concurrent_windows_and_last_removal() {
        use crate::chrome::vault::notes::NotesAction;
        use serde_json::{json, Value};

        for explicit_notes in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("vault.json");
            let mut raw = json!({"schemaVersion": 1, "payload": {
                "hosts": [], "keys": [], "snippets": [], "syncedAt": 0,
                "future": {"preserve": true}
            }});
            if explicit_notes {
                raw["payload"]["notes"] = json!([]);
            }
            std::fs::write(&file, raw.to_string()).unwrap();
            let read = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap();
            let mut main = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
            let mut peer = main.reopen().unwrap();
            let mut main_ui = main.to_ui_subpages();
            let mut peer_ui = peer.to_ui_subpages();
            main_ui.notes.apply(NotesAction::CreateNote);
            main.sync_from_ui_subpages(&main_ui).unwrap();
            main_ui.notes.notes.clear();
            main.sync_from_ui_subpages(&main_ui).unwrap();
            assert_eq!(read()["payload"]["notes"], json!([]));

            main_ui.notes.apply(NotesAction::CreateNote);
            main_ui.notes.notes[0].markdown = "from main".into();
            main_ui.notes.groups.push("Work".into());
            main.sync_from_ui_subpages(&main_ui).unwrap();
            assert_eq!(read()["payload"]["notes"][0]["content"], "from main");
            assert_eq!(read()["payload"]["noteGroups"], json!(["Work"]));
            peer_ui.notes.apply(NotesAction::CreateNote);
            peer_ui.notes.notes[0].markdown = "from peer".into();
            peer.sync_from_ui_subpages(&peer_ui).unwrap();
            let mut reopened = main.reopen().unwrap();
            let mut ui = reopened.to_ui_subpages();
            assert_eq!(ui.notes.notes.len(), 2);
            assert!(ui.notes.notes.iter().any(|n| n.markdown == "from main"));
            assert!(ui.notes.notes.iter().any(|n| n.markdown == "from peer"));
            assert_eq!(ui.notes.groups, ["Work"]);
            ui.notes.notes.clear();
            ui.notes.groups.clear();
            reopened.sync_from_ui_subpages(&ui).unwrap();
            let raw = read();
            assert_eq!(raw["payload"]["notes"], json!([]));
            assert_eq!(raw["payload"]["noteGroups"], json!([]));
            assert!(raw["payload"].get("identities").is_none());
            assert_eq!(raw["payload"]["future"], json!({"preserve": true}));
        }
    }

    #[test]
    fn first_identity_from_keychain_or_group_can_be_edited_and_deleted_in_a_partial_vault() {
        use netcatty_domain::models::{CloudSyncPayloadEntityKey, Identity};
        use serde_json::{json, Value};

        for group in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("vault.json");
            let mut payload = json!({
                "hosts": [], "keys": [], "snippets": [], "syncedAt": 0
            });
            if group {
                payload["customGroups"] = json!(["Profile"]);
            }
            std::fs::write(&file, json!({"schemaVersion": 1, "payload": payload}).to_string()).unwrap();
            let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
            let mut peer = vault.reopen().unwrap();
            let identity: Identity = serde_json::from_value(json!({
                "id":"first","label":"Original","username":"user","authMethod":"password","created":1,
                "password":"test-only"
            })).unwrap();
            // Editing an unrelated group from a second window forces a three-way disk merge.
            peer.create_group("Peer").unwrap();
            if group {
                let config = serde_json::from_value(json!({
                    "path": "Profile", "vncConfig": {"enabled": true, "identityId": "first"}
                })).unwrap();
                vault.save_group_with_identities("Profile", "Profile", Some(config), vec![identity]).unwrap();
            } else {
                vault.edit_identity("first", Some(identity), Some(Some("test-only".into()))).unwrap();
            }
            let from_disk = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap();
            let created = from_disk();
            assert_eq!(created["payload"]["identities"][0]["label"], "Original");
            assert!(created["payload"]["identities"][0].get("password").is_none());
            if group {
                assert_eq!(created["payload"]["groupConfigs"][0]["vncConfig"]["identityId"], "first");
            }
            assert!(!vault.payload().is_optional_omitted(CloudSyncPayloadEntityKey::Identities));
            let mut edited = vault.payload().identities[0].clone();
            edited.label = "Edited".into();
            vault.edit_identity("first", Some(edited), None).unwrap();
            let again = vault.reopen().unwrap();
            assert_eq!(again.payload().identities[0].label, "Edited");
            assert_eq!(again.identity_password(&again.payload().identities[0]).unwrap().as_deref(), Some("test-only"));
            vault.edit_identity("first", None, None).unwrap();
            let raw = from_disk();
            assert_eq!(raw["payload"]["identities"], json!([]));
            assert!(raw["payload"]["customGroups"].as_array().unwrap().contains(&json!("Peer")));
            assert!(raw["payload"].get("proxyProfiles").is_none());
            assert!(vault.load_secret("identity:password:first").unwrap().is_none());
        }
    }

    #[test]
    fn identity_metadata_update_preserves_an_unavailable_secret_reference() {
        use netcatty_domain::models::Identity;
        use serde_json::json;

        let dir = tempfile::tempdir().unwrap();
        let mut owner = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let mut identity: Identity = serde_json::from_value(json!({
            "id": "shared", "label": "Original", "username": "account", "authMethod": "password", "created": 1
        })).unwrap();
        owner.edit_identity("shared", Some(identity.clone()), Some(Some("fixture secret".into()))).unwrap();

        let mut peer = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        assert!(peer.identity_password(&peer.payload().identities[0]).is_err());
        identity.label = "Peer metadata".into();
        peer.edit_identity("shared", Some(identity), None).unwrap();

        let reopened = owner.reopen().unwrap();
        let saved = &reopened.payload().identities[0];
        assert_eq!(saved.label, "Peer metadata");
        assert_eq!(reopened.identity_password(saved).unwrap().as_deref(), Some("fixture secret"));
    }

    #[test]
    fn deleting_a_key_clears_links_added_by_a_peer_window() {
        use netcatty_domain::models::{Host, Identity, KeyType};
        use serde_json::json;

        let dir = tempfile::tempdir().unwrap();
        let mut owner = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let key = owner.generate_ssh_key("Linked key", KeyType::Ed25519, None).unwrap().key;
        let mut peer = owner.reopen().unwrap();
        peer.upsert_host(Host {
            id: "peer-host".into(),
            label: "Peer host".into(),
            identity_file_id: Some(key.id.clone()),
            ..Default::default()
        }).unwrap();
        let identity: Identity = serde_json::from_value(json!({
            "id": "peer-identity", "label": "Peer identity", "username": "peer",
            "authMethod": "key", "created": 1, "keyId": key.id
        })).unwrap();
        peer.edit_identity("peer-identity", Some(identity), None).unwrap();

        assert!(owner.delete_ssh_key(&key.id).unwrap());
        let reopened = owner.reopen().unwrap();
        assert!(reopened.payload().keys.is_empty());
        assert_eq!(reopened.payload().hosts[0].label, "Peer host");
        assert!(reopened.payload().hosts[0].identity_file_id.is_none());
        assert_eq!(reopened.payload().identities[0].label, "Peer identity");
        assert!(reopened.payload().identities[0].key_id.is_none());
    }

    #[test]
    fn exported_key_updates_the_owning_login_record_and_preserves_other_changes() {
        use netcatty_domain::models::{HostAuthMethod, IdentityAuthMethod, KeyType};
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let generated = vault.generate_ssh_key("transfer fixture", KeyType::Ed25519, None).unwrap().key;
        let public = generated.public_key.as_deref().unwrap().trim();
        let mut data = vault.payload().clone();
        for (id, identity) in [("direct", ""), ("via", "shared")] {
            data.hosts.push(serde_json::from_value(serde_json::json!({
                "id":id,"hostname":"fixture.invalid","label":id,"identityId":identity,"authMethod":"password"
            })).unwrap());
        }
        data.identities.push(serde_json::from_value(serde_json::json!({
            "id":"shared","label":"Shared","username":"fixture","created":5,"authMethod":"password"
        })).unwrap());
        vault.replace_payload(data).unwrap();
        let mut other = vault.reopen().unwrap();
        let mut host = other.payload().hosts.iter().find(|h| h.id == "direct").unwrap().clone();
        host.notes = Some("edited by another window".into());
        other.upsert_host(host).unwrap();
        vault.attach_exported_key("direct",&generated.id,public,None).unwrap();
        vault.attach_exported_key("via",&generated.id,public,Some("shared")).unwrap();
        let mut reopened = vault.reopen().unwrap();
        let h = reopened.payload().hosts.iter().find(|h|h.id=="direct").unwrap();
        assert_eq!(h.identity_file_id.as_deref(),Some(generated.id.as_str()));
        assert_eq!(h.auth_method,Some(HostAuthMethod::Key));
        assert_eq!(h.notes.as_deref(),Some("edited by another window"));
        let h = reopened.payload().hosts.iter().find(|h|h.id=="via").unwrap();
        assert_eq!(h.identity_id.as_deref(),Some("shared"));
        assert!(h.identity_file_id.is_none());
        let identity = reopened.payload().identities.iter().find(|i| i.id=="shared").unwrap();
        assert_eq!(identity.key_id.as_deref(),Some(generated.id.as_str()));
        assert_eq!(identity.auth_method,IdentityAuthMethod::Key);
        let mut payload = reopened.payload().clone();
        payload.keys.retain(|k| k.id != generated.id);
        reopened.replace_payload(payload).unwrap();
        assert!(vault.attach_exported_key("direct",&generated.id,public,None).is_err());
        assert!(vault.reopen().unwrap().payload().keys.iter().all(|k| k.id!=generated.id));
    }

    #[test]
    fn two_windows_keep_each_others_groups_and_snippets() {
        let dir = std::env::temp_dir().join(format!("nct-window-save-{}", Uuid::new_v4()));
        let mut main = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let mut settings = main.reopen().unwrap();
        let initial = main.payload().snippets[0].clone();
        let mut script = initial.clone();
        script.id = "created-in-main".into();
        main.create_snippet(script.clone()).unwrap();
        settings
            .snapshot
            .payload
            .custom_groups
            .push("from-settings".into());
        settings.save().unwrap();
        main.snapshot.payload.snippets[0].label = "renamed in main".into();
        main.save().unwrap();
        let reopened = main.reopen().unwrap();
        assert!(reopened
            .payload()
            .custom_groups
            .contains(&"from-settings".into()));
        assert!(reopened.payload().snippets.contains(&script));
        assert_eq!(reopened.payload().snippets[0].label, "renamed in main");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn simultaneous_edits_to_one_label_report_a_conflict() {
        let dir = std::env::temp_dir().join(format!("nct-window-save-{}", Uuid::new_v4()));
        let mut first = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let mut second = first.reopen().unwrap();
        first.snapshot.payload.snippets[0].label = "saved first".into();
        second.snapshot.payload.snippets[0].label = "saved second".into();
        first.save().unwrap();
        assert!(second.save().is_err());
        assert_eq!(
            first.reopen().unwrap().payload().snippets[0].label,
            "saved first"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn separate_processes_keep_concurrent_inserts_and_edits() {
        const TEST: &str = "runtime::vault_runtime::window_saves::tests::separate_processes_keep_concurrent_inserts_and_edits";
        const FIXTURE: &str = "NCT_WINDOW_SAVE_TEST_FIXTURE";
        let wait_for = |path: &Path| {
            let start = std::time::Instant::now();
            while !path.exists() {
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(15),
                    "fixture handshake timed out"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        if let Some(directory) = std::env::var_os(FIXTURE) {
            let dir = PathBuf::from(directory);
            let writer = std::env::var("NCT_WINDOW_SAVE_TEST_WRITER").unwrap();
            let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
            fs::write(dir.join(format!("ready-{writer}")), []).unwrap();
            wait_for(&dir.join("go"));
            let mut script = vault.payload().snippets[0].clone();
            script.id = format!("new-{writer}");
            if writer == "a" {
                vault.snapshot.payload.snippets[0].label = "edited name".into();
            } else {
                vault.snapshot.payload.snippets[0].command = "edited body".into();
            }
            vault.create_snippet(script).unwrap();
            let mut settings=crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).unwrap();
            fs::write(dir.join(format!("settings-ready-{writer}")),[]).unwrap();
            wait_for(&dir.join("settings-go"));
            settings.update_settings(|s|{
                std::thread::sleep(std::time::Duration::from_millis(70));
                if writer=="a" {s.terminal_font_size=23.;} else {s.window_opacity=0.83;}
            }).unwrap();
            return;
        }
        let dir = std::env::temp_dir().join(format!("nct-window-process-{}", Uuid::new_v4()));
        let vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        // Cargo may relink the running test executable while another checkout
        // is compiling. Give the two child processes a stable executable path.
        let executable = std::env::current_exe().unwrap();
        let child_executable = dir.join(format!("worker{}", std::env::consts::EXE_SUFFIX));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(45);
        loop {
            match std::fs::hard_link(&executable, &child_executable) {
                Ok(())=>break,
                Err(_) => match std::fs::copy(&executable, &child_executable) {
                    Ok(_)=>break,
                    Err(error) if error.kind()==std::io::ErrorKind::NotFound && std::time::Instant::now()<deadline => {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    Err(error)=>panic!("Could not preserve {} for the independent writer processes: {error}",executable.display()),
                }
            }
        }
        let mut children = Vec::new();
        for writer in ["a", "b"] {
            children.push(
                Command::new(&child_executable)
                    .current_dir(&dir)
                    .args(["--exact", TEST])
                    .env(FIXTURE, &dir)
                    .env("NCT_WINDOW_SAVE_TEST_WRITER", writer)
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .unwrap(),
            );
        }
        for writer in ["a", "b"] {
            wait_for(&dir.join(format!("ready-{writer}")));
        }
        fs::write(dir.join("go"), []).unwrap();
        for writer in ["a","b"] {wait_for(&dir.join(format!("settings-ready-{writer}")));}
        fs::write(dir.join("settings-go"), []).unwrap();
        for mut child in children {
            assert!(child.wait().unwrap().success());
        }
        let settings=crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).unwrap();
        assert_eq!(settings.revision(),2);
        assert_eq!(settings.settings().terminal_font_size,23.);
        assert_eq!(settings.settings().window_opacity,0.83);
        let stored = vault.reopen().unwrap();
        assert_eq!(stored.payload().snippets[0].label, "edited name");
        assert_eq!(stored.payload().snippets[0].command, "edited body");
        assert!(["new-a", "new-b"].iter().all(|id| stored
            .payload()
            .snippets
            .iter()
            .any(|s| s.id == *id)));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_sequences_keep_insertions_in_place_and_reject_delete_against_edit() {
        use serde_json::json;
        let merge = |b, l, d| {
            super::merge_field("snippets", Some(&b), Some(&l), Some(&d)).map(Option::unwrap)
        };
        assert_eq!(
            merge(
                json!(["a", "b", "c"]),
                json!(["c", "a", "b"]),
                json!(["a", "extra", "b", "c"])
            )
            .unwrap(),
            json!(["c", "a", "extra", "b"])
        );
        assert_eq!(
            merge(
                json!(["a", "b", "c"]),
                json!(["a", "c"]),
                json!(["a", "b", "c", "d"])
            )
            .unwrap(),
            json!(["a", "c", "d"])
        );
        assert!(merge(
            json!([{"id":"1","name":"draft"}]),
            json!([]),
            json!([{"id":"1","name":"updated"}])
        )
        .is_err());
    }
}
