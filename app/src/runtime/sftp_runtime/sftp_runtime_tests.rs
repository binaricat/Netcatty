use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn entry_with_owner(owner: Option<&str>, group: Option<&str>) -> TransportSftpEntry {
        TransportSftpEntry {
            name: "a.txt".into(),
            kind: TransportEntryKind::File,
            size: 1,
            modified_ms: 0,
            mode: 0o644,
            permissions: "rw-r--r--".into(),
            owner: owner.map(str::to_owned),
            group: group.map(str::to_owned),
            link_target: None,
            hidden: false,
        }
    }

    #[tokio::test]
    async fn reconnect_listing_falls_back_to_home_and_never_redirects_to_a_replaced_session() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("home.txt"), b"hello").unwrap();
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        let register = || ctrl.register_ssh_filesystem(
            "remote", "lab".into(), Arc::new(LocalFsSession::new(None)), ActiveFileProtocol::Sftp,
        );
        register();
        let original = ctrl.session("remote").unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let missing = root.path().join("gone").to_string_lossy().into_owned();
        let (path, entries, replaced_home) = ctrl.list_initial_directory(
            "remote", original.clone(), missing.clone(), home.clone(), "alice",
        ).await.unwrap();
        assert_eq!(path, home);
        assert!(!replaced_home);
        assert!(entries.iter().any(|entry| entry.name == "home.txt"));
        register();
        assert!(matches!(
            ctrl.list_initial_directory("remote", original, missing, home, "alice").await,
            Err(TransportError::Cancelled)
        ));
    }

    #[test]
    fn sftp_conflict_does_not_infer_file_from_missing_type_bits() {
        let root = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        ctrl.register_ssh_filesystem("remote", "lab".into(), Arc::new(LocalFsSession::new(None)), ActiveFileProtocol::Sftp);
        let mut target = entry_with_owner(None, None);
        assert_eq!(ctrl.conflict_target_type(LOCAL_FS_KEY, &target), Some(SftpConflictExistingType::File));
        for mode in [0, 0o644] {
            target.mode = mode;
            assert_eq!(ctrl.conflict_target_type("remote", &target), None);
        }
        target.mode = 0o100644;
        assert_eq!(ctrl.conflict_target_type("remote", &target), Some(SftpConflictExistingType::File));
    }

    #[test]
    fn missing_owner_and_group_display_as_placeholder_not_uid() {
        let missing = convert_entry(entry_with_owner(None, None));
        assert_eq!(missing.owner_label(), "--");
        assert_eq!(missing.group, "--");
        let named = convert_entry(entry_with_owner(Some("alice"), Some("staff")));
        assert_eq!(named.owner, "alice");
        assert_eq!(named.group, "staff");
    }

    #[test]
    fn listing_sort_preserves_milliseconds_missing_owners_and_directory_groups() {
        use crate::chrome::sftp::state::{format_conflict_modified, sort_entries, SftpSortField, SftpSortOrder};
        let row = |name: &str, owner: Option<&str>, ms: i64, kind| {
            let mut entry = entry_with_owner(owner, None);
            entry.name = name.into();
            entry.modified_ms = ms;
            entry.kind = kind;
            convert_entry(entry)
        };
        let mut rows = [
            row("new.log", Some("root"), 1_700_000_000_950, TransportEntryKind::File),
            row("old.zip", Some("--"), 1_700_000_000_100, TransportEntryKind::File),
            row("missing", None, 1_700_000_000_100, TransportEntryKind::File),
            row("docs", Some("www"), 1_700_000_000_200, TransportEntryKind::Directory),
        ];
        let expected = DateTime::from_timestamp(1_700_000_000, 0).unwrap().with_timezone(&Local);
        assert_eq!(format_conflict_modified(rows[0].modified_ts), expected.format("%-m/%-d/%Y, %-I:%M:%S %p").to_string());
        let names = |items: &[SftpFileEntry]| items.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        sort_entries(&mut rows, SftpSortField::Modified, SftpSortOrder::Asc, true);
        assert_eq!(names(&rows), ["docs", "old.zip", "missing", "new.log"]);
        sort_entries(&mut rows, SftpSortField::Modified, SftpSortOrder::Desc, false);
        assert_eq!(names(&rows), ["new.log", "docs", "old.zip", "missing"]);
        sort_entries(&mut rows, SftpSortField::Owner, SftpSortOrder::Asc, true);
        assert_eq!(names(&rows), ["docs", "missing", "old.zip", "new.log"]);
        sort_entries(&mut rows, SftpSortField::Owner, SftpSortOrder::Desc, false);
        assert_eq!(names(&rows), ["docs", "new.log", "old.zip", "missing"]);
    }

    #[test]
    fn resumed_endpoint_keeps_the_connection_key_across_successive_restarts() {
        let endpoint = format!("host:server#sftp={}", "1".repeat(64));
        let scoped = format!("dedicated-resume:folder-abcd:{endpoint}");
        assert_eq!(retry::durable_endpoint(&scoped), endpoint);
        assert_eq!(transfer_host_id(&scoped).as_deref(), Some("server"));
        assert_eq!(retry::durable_endpoint(&endpoint), endpoint);
        assert_eq!(retry::durable_endpoint("local"), "local");
    }

    #[test]
    fn older_transfer_keys_resolve_only_the_original_connected_endpoints() {
        let one=format!("host:server#sftp={}", "1".repeat(64));
        let other=format!("host:server#sftp={}", "2".repeat(64));
        let peer=format!("host:peer#sftp={}", "3".repeat(64));
        let mut known=HashMap::from([(one.clone(),"u@first:22".to_string()),(other.clone(),"u@second:22".to_string()),(peer.clone(),"p@peer:22".to_string()),("local".into(),"local".into())]);
        assert_eq!(recover_connection_keys(&known,"host:server","local","u@first:22").unwrap(),(one.clone(),"local".into()));
        assert_eq!(recover_connection_keys(&known,"host:server","host:peer","u@second:22 → p@peer:22").unwrap(),(other.clone(),peer));
        assert!(recover_connection_keys(&known,"host:server","local","x@previous:22").is_err());
        known.insert(other,"u@first:22".into());
        assert!(recover_connection_keys(&known,"host:server","local","u@first:22").is_err());
        assert_eq!(recover_connection_keys(&known,&one,"local","u@first:22").unwrap(),(one,"local".into()));
    }

    // The live handshake can report several progress lines before a
    // challenge. Keep the original deadline across the entire handshake.
    async fn apply_next_challenge(
        state: &mut SftpWorkspaceState,
        events: &async_channel::Receiver<SftpRuntimeEvent>,
        seconds: u64,
    ) {
        tokio::time::timeout(std::time::Duration::from_secs(seconds), async {
            loop {
                let event = events.recv().await.unwrap();
                let progress = matches!(&event, SftpRuntimeEvent::ConnectionProgress { .. });
                LiveSftpController::apply_runtime_event(state, event);
                if !progress {
                    break;
                }
            }
        }).await.expect("SSH challenge did not arrive");
    }

    /// Uses the disposable SSH/SFTP service created by scripts/test-lab/setup.sh.
    #[tokio::test]
    #[ignore = "requires the local Netcatty SSH/SFTP test lab"]
    async fn file_browser_unlocked_key_and_password_reach_real_sftp_directory() {
        use crate::chrome::sftp::{state::{SftpAction,SftpModalState},credentials::Answers};
        use netcatty_transport::types::{HostKeyPolicy,SshKeyMaterial,SshAuthMethod};
        for key in [false,true] {
            let controller=Arc::new(LiveSftpController::new(Arc::new(InMemoryHostKeyStore::new())));
            let events=controller.runtime_events();
            let mut cfg=SshConnectConfig{session_id:"sftp-auth-lab".into(),hostname:"127.0.0.1".into(),port:std::env::var("NETCATTY_SSH_TEST_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(22222),username:"testuser".into(),
                auth_method:if key{SshAuthMethod::Key}else{SshAuthMethod::Password},use_ssh_agent:false,host_key_policy:HostKeyPolicy::AcceptAll,..Default::default()};
            if key{
                cfg.keys.push(SshKeyMaterial{key_id:None,label:"fixture key".into(),private_key_path:Some(std::env::var_os("NETCATTY_SSH_TEST_LOCKED_KEY").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../evidence/test-lab/id_ed25519_pass"))),private_key_pem:None,certificate_openssh:None,passphrase:None});
            }
            let c=controller.clone();
            let task=tokio::spawn(async move{c.connect_ssh_host(SftpPaneSide::Right,"host:lab",&cfg,SftpEncoding::Utf8).await});
            let mut state = SftpWorkspaceState::default();
            apply_next_challenge(&mut state, &events, 8).await;
            let Some(SftpModalState::Credentials{request,fields,..})=state.visible_modal() else {panic!("expected SSH credential input")};
            assert_eq!(fields.len(),1);assert!(!fields[0].1);
            state.apply(SftpAction::AnswerCredentials{request:*request,values:Answers(Some(vec![if key {
                std::env::var("NETCATTY_SSH_TEST_KEY_PHRASE").unwrap_or_else(|_| "key-passphrase-123".into())
            } else {
                std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap_or_else(|_| "netcatty-test-pw".into())
            }]))});
            let path=tokio::time::timeout(std::time::Duration::from_secs(8),task).await.unwrap().unwrap().unwrap();
            assert!(!controller.list_dir("host:lab",&path).await.unwrap().is_empty());
            assert!(state.visible_modal().is_none());
        }
    }

    #[tokio::test]
    #[ignore = "requires the local Netcatty SSH test lab"]
    async fn file_browser_verifies_a_real_host_before_listing_files() {
        use crate::chrome::sftp::state::{SftpAction, SftpModalState};
        use netcatty_transport::types::{SshAuthMethod, SshKeyMaterial};
        let store = Arc::new(InMemoryHostKeyStore::new());
        let controller = Arc::new(LiveSftpController::new(store.clone()));
        let events = controller.runtime_events();
        let config = SshConnectConfig {
            session_id: "verify-sftp-ui".into(),
            hostname: "127.0.0.1".into(),
            port: std::env::var("NETCATTY_SSH_TEST_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(22222),
            username: "testuser".into(),
            auth_method: SshAuthMethod::Key,
            use_ssh_agent: false,
            keys: vec![SshKeyMaterial {
                key_id: None,
                label: "local test fixture".into(),
                private_key_pem: None,
                private_key_path: Some(
                    std::env::var_os("NETCATTY_SSH_TEST_KEY").map(PathBuf::from)
                        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../evidence/test-lab/id_ed25519")),
                ),
                certificate_openssh: None,
                passphrase: None,
            }],
            ..Default::default()
        };
        let mut state = SftpWorkspaceState::default();
        let mut key_type = String::new();
        let mut current_fingerprint = String::new();
        for (accept, changed) in [(false, false), (true, false), (false, true), (true, true)] {
            if changed {
                let mut saved = store.lookup(&config.hostname, config.port, &key_type).unwrap();
                saved.fingerprint_sha256 = "previous test fingerprint".to_owned();
                store.save(saved);
            }
            let connect = {
                let c = Arc::clone(&controller);
                let config = config.clone();
                tokio::spawn(async move {
                    c.connect_ssh_host(SftpPaneSide::Right, "host:lab", &config, SftpEncoding::Utf8)
                        .await
                })
            };
            apply_next_challenge(&mut state, &events, 10).await;
            let Some(SftpModalState::HostKeyVerification {
                request,
                fingerprint,
                key_type: presented_key_type,
                previous_fingerprint,
                hostname,
                progress_logs,
                ..
            }) = state.visible_modal()
            else {
                panic!("expected an actual host key prompt")
            };
            key_type.clone_from(presented_key_type);
            current_fingerprint.clone_from(fingerprint);
            assert_eq!(previous_fingerprint.as_deref(), changed.then_some("SHA256:previous test fingerprint"));
            assert_eq!(hostname, "127.0.0.1");
            assert!(!fingerprint.is_empty());
            if let Ok(expected) = std::env::var("NETCATTY_LAB_SERVER_FP") {
                assert_eq!(fingerprint, &expected);
            }
            assert!(!progress_logs.is_empty());
            state.apply(SftpAction::ResolveHostKeyVerification {
                request: *request,
                accept,
                save: accept,
            });
            let result = tokio::time::timeout(std::time::Duration::from_secs(10), connect)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(result.is_ok(), accept, "{result:?}");
            if let Ok(home) = result {
                let entries = controller.list_dir("host:lab", &home).await.unwrap();
                assert!(entries.iter().any(|entry| entry.name == "sftp-fixtures"));
            }
        }
        assert_eq!(store.lookup(&config.hostname, config.port, &key_type).unwrap().fingerprint_sha256, current_fingerprint);
        // A saved fingerprint must allow another SSH handshake without another prompt.
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            controller.connect_ssh_host(
                SftpPaneSide::Left,
                "host:lab",
                &config,
                SftpEncoding::Utf8,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        while let Ok(event) = events.try_recv() {
            assert!(matches!(&event, SftpRuntimeEvent::ConnectionProgress { .. }),
                "saved host received an unexpected event beyond handshake progress");
            LiveSftpController::apply_runtime_event(&mut state, event);
        }
        assert!(state.visible_modal().is_none());
        let path = format!(
            "/home/testuser/sftp-fixtures/editor-{}.txt",
            uuid::Uuid::new_v4()
        );
        controller
            .write_text_file("host:lab", &path, "first\r\n")
            .await
            .unwrap();
        controller.chmod("host:lab", &path, 0o751).await.unwrap();
        let mut editor = CodeEditorState::default();
        controller
            .open_in_editor("host:lab", "test host", &path, &mut editor)
            .await
            .unwrap();
        let tab = editor.active_tab().unwrap();
        assert_eq!(tab.content, "first\n");
        editor.apply(crate::chrome::editor::EditorAction::UpdateContent {
            tab_id: tab.id.clone(),
            content: "保存\r\n".into(),
        });
        // A valid UTF-8 save succeeds and preserves mode. A later encoding
        // failure must leave that published content intact and the draft dirty.
        controller.save_active_editor_tab("host:lab", &mut editor).await.unwrap();
        assert!(!editor.active_tab().unwrap().is_dirty());
        let tab = editor.active_tab_mut().unwrap();
        tab.encoding = "ISO-8859-1".into();
        let tab_id = tab.id.clone();
        editor.apply(crate::chrome::editor::EditorAction::UpdateContent {
            tab_id,
            content: "未保存".into(),
        });
        controller
            .save_active_editor_tab("host:lab", &mut editor)
            .await
            .unwrap_err();
        assert!(editor.active_tab().unwrap().is_dirty());
        let roundtrip = controller
            .read_text_file_for_editor("host:lab", &path)
            .await;
        assert_eq!(
            controller
                .session("host:lab")
                .unwrap()
                .stat(&path)
                .await
                .unwrap()
                .mode
                & 0o7777,
            0o751
        );
        controller.delete("host:lab", &path, false).await.unwrap();
        assert_eq!(roundtrip.unwrap(), "保存\n");
        let scratch = format!(
            "/home/testuser/sftp-fixtures/archive-{}",
            uuid::Uuid::new_v4()
        );
        controller.mkdir("host:lab", &scratch).await.unwrap();
        use futures::FutureExt;
        let result = std::panic::AssertUnwindSafe(async {
            check_archive_roundtrip(&controller, "host:lab", &scratch).await;
            let local = TempDirGuard::new();
            let fixtures = TempDirGuard::new();
            let archives = make_extract_fixtures(fixtures.path());
            for (key, dest) in [
                (LOCAL_FS_KEY, local.path().to_str().unwrap()),
                ("host:lab", scratch.as_str()),
            ] {
                let session = controller.session(key).unwrap();
                let out = format!("{dest}/extract-all");
                controller.mkdir(key, &out).await.unwrap();
                for (name, bytes) in &archives {
                    let path = format!("{dest}/{name}");
                    let (send, recv) = async_channel::bounded(1);
                    send.send(Bytes::copy_from_slice(bytes)).await.unwrap();
                    drop(send);
                    session
                        .write_stream(&path, 0, recv, CancellationToken::new())
                        .await
                        .unwrap();
                    controller
                        .extract_archive(key, &path, &out)
                        .await
                        .unwrap_or_else(|e| panic!("extract {key} {name}: {e}"));
                    let extracted = format!("{out}/payload");
                    assert_eq!(
                        controller
                            .read_text_file_for_editor(key, &extracted)
                            .await
                            .unwrap(),
                        "sample"
                    );
                    controller.delete(key, &extracted, false).await.unwrap();
                }
                controller
                    .write_text_file(key, &format!("{dest}/payload.gz"), "invalid stream")
                    .await
                    .unwrap();
                controller
                    .write_text_file(key, &format!("{out}/payload"), "preserve me")
                    .await
                    .unwrap();
                assert!(controller
                    .extract_archive(key, &format!("{dest}/payload.gz"), &out)
                    .await
                    .is_err());
                assert_eq!(
                    controller
                        .read_text_file_for_editor(key, &format!("{out}/payload"))
                        .await
                        .unwrap(),
                    "preserve me"
                );
            }
        })
        .catch_unwind()
        .await;
        controller.delete("host:lab", &scratch, true).await.unwrap();
        if let Err(failure) = result {
            std::panic::resume_unwind(failure);
        }
    }

    // The lab test uses the same external archive tools required by the desktop app.
    fn make_extract_fixtures(dir: &Path) -> Vec<(String, Vec<u8>)> {
        use std::process::Command;
        std::fs::write(dir.join("payload"), b"sample").unwrap();
        let mut archives = Vec::new();
        for (suffix, flag) in [
            ("tar", None),
            ("tar.bz2", Some("-j")),
            ("tar.xz", Some("-J")),
            ("tar.zst", Some("--zstd")),
        ] {
            let mut cmd = Command::new("tar");
            cmd.current_dir(dir);
            if let Some(flag) = flag {
                cmd.arg(flag);
            }
            let name = format!("bundle.{suffix}");
            let data = cmd.args(["-cf", &name, "payload"]).output().unwrap();
            assert!(
                data.status.success(),
                "{}",
                String::from_utf8_lossy(&data.stderr)
            );
            let bytes = std::fs::read(dir.join(&name)).unwrap();
            archives.push((name, bytes));
        }
        for (suffix, program) in [("gz", "gzip"), ("bz2", "bzip2"), ("xz", "xz")] {
            let data = Command::new(program)
                .args(["-c", "payload"])
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(data.status.success());
            archives.push((format!("payload.{suffix}"), data.stdout));
        }
        archives
    }

    async fn check_archive_roundtrip(ctrl: &LiveSftpController, key: &str, root: &str) {
        use netcatty_transport::scp_protocol::{
            ArchiveCreateFormat, ArchiveCreateOptions, ArchiveCreateResult,
        };
        let server = ctrl.session(key).unwrap();
        for dir in ["left", "right", "out"] {
            ctrl.mkdir(key, &format!("{root}/{dir}")).await.unwrap();
        }
        for (dir, data) in [("left", "L"), ("right", "R")] {
            ctrl.write_text_file(key, &format!("{root}/{dir}/notes.txt"), data)
                .await
                .unwrap();
        }
        for (format, suffix) in [
            (ArchiveCreateFormat::TarGz, "tar.gz"),
            (ArchiveCreateFormat::Zip, "zip"),
        ] {
            let name = format!("collected.{suffix}");
            let path = format!("{root}/{name}");
            ctrl.write_text_file(key, &path, "preserve on collision")
                .await
                .unwrap();
            let mut opts = ArchiveCreateOptions {
                directory: root.into(),
                paths: vec!["left/notes.txt".into(), "right/notes.txt".into()],
                archive_name: name.clone(),
                format,
                overwrite: false,
            };
            assert_eq!(
                server.create_archive_checked(&opts).await.unwrap(),
                ArchiveCreateResult::AlreadyExists
            );
            assert_eq!(
                ctrl.read_text_file_for_editor(key, &path).await.unwrap(),
                "preserve on collision"
            );
            opts.overwrite = true;
            assert_eq!(
                server.create_archive_checked(&opts).await.unwrap(),
                ArchiveCreateResult::Created
            );
            let out = format!("{root}/out/{suffix}");
            ctrl.mkdir(key, &out).await.unwrap();
            ctrl.extract_archive(key, &path, &out).await.unwrap();
            for (dir, data) in [("left", "L"), ("right", "R")] {
                assert_eq!(
                    ctrl.read_text_file_for_editor(key, &format!("{out}/{dir}/notes.txt"))
                        .await
                        .unwrap(),
                    data
                );
            }
            let prior = server.stat(&path).await.unwrap().size;
            opts.paths = vec!["missing.txt".into()];
            assert!(server.create_archive_checked(&opts).await.is_err());
            assert_eq!(server.stat(&path).await.unwrap().size, prior);
            opts.paths = vec![name.clone()];
            assert!(server.create_archive_checked(&opts).await.is_err());
            assert!(ctrl
                .extract_archive(key, &format!("{root}/missing.{suffix}"), &out)
                .await
                .is_err());
        }
    }

    #[tokio::test]
    async fn local_archive_conflicts_and_relative_paths_roundtrip() {
        let dir = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(dir.path().into());
        check_archive_roundtrip(&ctrl, LOCAL_FS_KEY, dir.path().to_str().unwrap()).await;
    }

    struct TempDirGuard(PathBuf);
    impl TempDirGuard {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("netcatty-sftp-rt-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn retry_without_checkpoint_preserves_a_new_destination_and_requires_original_endpoints() {
        let root = tempfile::tempdir().unwrap();
        let controller = LiveSftpController::with_local_home(root.path().into());
        let source = root.path().join("source");
        let target = root.path().join("result");
        let src = source.to_str().unwrap();
        let dst = target.to_str().unwrap();
        let session = || Arc::new(LocalFsSession::new(Some(root.path().to_owned())));
        controller.register_session("host:retry", "original", session());

        assert!(controller.transfer_file(
            "retry".into(), LOCAL_FS_KEY, "host:retry", src, dst, "local", "remote", None,
        ).await.is_err());
        assert!(!target.exists());
        std::fs::write(&source, b"ready now").unwrap();
        std::fs::write(&target, b"separate document").unwrap();
        let events = controller.runtime_events();
        let (retry, ()) = tokio::join!(controller.retry_transfer("retry"), async {
            let SftpRuntimeEvent::ConflictDetected { item, reply } = events.recv().await.unwrap()
                else { panic!("missing conflict for failed row") };
            assert_eq!(item.transfer_id, "retry");
            assert_eq!(item.file_name, "result");
            assert_eq!(item.target_path, dst);
            assert_eq!(item.new_size, 9);
            // A second click while the question is open must not open another writer or question.
            controller.retry_transfer("retry").await.unwrap();
            assert!(events.try_recv().is_err());
            std::fs::write(&target, b"changed after the question").unwrap();
            reply.send((SftpConflictResolution::Overwrite, false)).await.unwrap();
        });
        assert!(retry.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"changed after the question");
        std::fs::remove_file(&target).unwrap();

        controller.register_session("host:retry", "different", session());
        assert!(controller.retry_transfer("retry").await.is_err());
        assert!(!target.exists());
        controller.register_session("host:retry", "original", session());
        controller.retry_transfer("retry").await.unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"ready now");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn folder_selection_replaces_only_the_confirmed_link() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        ctrl.register_session("source", "test", Arc::new(LocalFsSession::new(None)));
        let src = root.path().join("03-link");
        let dst = root.path().join("dst");
        let link = dst.join("03-link");
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&dst).unwrap();
        std::fs::write(src.join("new.txt"), b"incoming").unwrap();
        std::fs::write(dst.join("guard"), b"keep-guard").unwrap();
        symlink("guard", &link).unwrap();
        let events = ctrl.runtime_events();
        let updates = ctrl.progress_events();
        for changed in [true, false] {
            let mut batch = SftpBatchConflicts::default();
            let copy = ctrl.copy_or_move_to_directory(
                "source", LOCAL_FS_KEY, src.to_str().unwrap(), dst.to_str().unwrap(),
                false, SftpPaneSide::Left, &mut batch,
            );
            let (result, id) = tokio::join!(copy, async {
                let SftpRuntimeEvent::ConflictDetected { item, reply } = events.recv().await.unwrap()
                    else { panic!("expected a link conflict") };
                assert_eq!(item.existing_type, Some(SftpConflictExistingType::Symlink));
                if changed {
                    std::fs::remove_file(&link).unwrap();
                    symlink("./guard", &link).unwrap();
                }
                reply.send((SftpConflictResolution::Overwrite, false)).await.unwrap();
                item.transfer_id
            });
            let mut last = None;
            while let Ok(update) = updates.try_recv() {
                if update.progress.transfer_id == id { last = Some(update.progress); }
            }
            assert_eq!(std::fs::read(dst.join("guard")).unwrap(), b"keep-guard");
            if changed {
                assert!(result.is_err());
                assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("./guard"));
                let failed = last.unwrap();
                assert_eq!(failed.state, TransferState::Failed);
                assert!(failed.error.unwrap().contains("Destination changed"));
            } else {
                assert!(result.unwrap());
                assert!(!link.is_symlink());
                assert_eq!(std::fs::read(link.join("new.txt")).unwrap(), b"incoming");
                assert_eq!(last.unwrap().state, TransferState::Completed);
            }
        }
    }

    #[tokio::test]
    async fn folder_conflict_finishes_the_prompt_row_for_merge_and_duplicate() {
        use crate::chrome::sftp::state::SftpAction;
        let root = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        ctrl.register_session("source", "test", Arc::new(LocalFsSession::new(None)));
        let dst = root.path().join("dst");
        std::fs::create_dir_all(dst.join("merge")).unwrap();
        std::fs::write(dst.join("copy"), b"original").unwrap();
        let mut state = SftpWorkspaceState::seeded_for_test();
        state.transfers.truncate(2);
        state.transfers[0].status = SftpTransferStatus::Active;
        state.transfers[1].status = SftpTransferStatus::Failed;
        let events = ctrl.runtime_events();
        let updates = ctrl.progress_events();
        let mut batch = SftpBatchConflicts::default();
        for (name, choice, target) in [
            ("merge", SftpConflictResolution::Merge, "merge"),
            ("copy", SftpConflictResolution::Rename, "copy (copy)"),
        ] {
            let src = root.path().join(name);
            std::fs::create_dir(&src).unwrap();
            std::fs::write(src.join("new.txt"), b"incoming").unwrap();
            let copy = ctrl.copy_or_move_to_directory(
                "source", LOCAL_FS_KEY, src.to_str().unwrap(), dst.to_str().unwrap(),
                false, SftpPaneSide::Left, &mut batch,
            );
            let (result, id) = tokio::join!(copy, async {
                loop {
                    let event = events.recv().await.unwrap();
                    if let SftpRuntimeEvent::ConflictDetected { item, reply } = event {
                        let id = item.transfer_id.clone();
                        state.request_transfer_conflict(item, reply);
                        state.apply(SftpAction::ResolveConflict(choice));
                        return id;
                    }
                }
            });
            assert!(result.unwrap());
            while let Ok(update) = updates.try_recv() {
                LiveSftpController::apply_transfer_progress_to_workspace(
                    &mut state, &update.progress, &update.source_label, &update.target_label, update.details,
                );
            }
            assert_eq!(std::fs::read(dst.join(target).join("new.txt")).unwrap(), b"incoming");
            let parent = state.transfers.iter().find(|row| row.id == id).unwrap();
            assert_eq!(parent.status, SftpTransferStatus::Completed);
            assert_eq!(parent.file_name, target);
            assert_eq!(parent.direction, SftpTransferDirection::Download);
            assert_eq!(parent.source_label, "source");
            assert_eq!(parent.target_label, LOCAL_FS_KEY);
            assert!(state.transfers.iter().any(|row| row.details.parent_id.as_deref() == Some(&id)));
            assert_eq!(state.queue_active_count(), 1);
        }
        state.apply(SftpAction::ClearCompletedTransfers);
        assert_eq!(state.transfers.len(), 2);
        assert_eq!(state.transfers[0].status, SftpTransferStatus::Active);
        assert_eq!(state.transfers[1].status, SftpTransferStatus::Failed);
    }

    #[tokio::test]
    async fn conflict_selection_cancel_one_then_stop_or_skip_all_preserves_other_work() {
        use crate::chrome::sftp::{global_center::Command, state::SftpAction};
        let root = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        ctrl.register_session("target", "test", Arc::new(LocalFsSession::new(None)));
        let dst = root.path().join("dst");
        std::fs::create_dir(&dst).unwrap();
        let paths: Vec<_> = ["aa", "bb", "cc"].map(|name| {
            let path = root.path().join(name);
            std::fs::write(&path, b"incoming").unwrap();
            std::fs::write(dst.join(name), b"original").unwrap();
            path.to_string_lossy().into_owned()
        }).into();
        let dest = dst.to_str().unwrap();
        let events = ctrl.runtime_events();
        let updates = ctrl.progress_events();
        for skip_all in [false, true] {
            let mut state = SftpWorkspaceState::seeded_for_test();
            state.transfers.truncate(1);
            state.transfers[0].status = SftpTransferStatus::Paused;
            let mut batch = ctrl.prepare_batch_conflicts(LOCAL_FS_KEY, "target", dest, &paths, false).await;
            for (i, path) in paths.iter().enumerate() {
                let copy = ctrl.copy_or_move_to_directory(
                    LOCAL_FS_KEY, "target", path, dest, true, SftpPaneSide::Right, &mut batch,
                );
                let (result, ()) = tokio::join!(copy, async {
                    if skip_all && i > 0 { return; }
                    let event = tokio::time::timeout(std::time::Duration::from_secs(3), events.recv())
                        .await.unwrap().unwrap();
                    LiveSftpController::apply_runtime_event(&mut state, event);
                    let row = &state.transfers[0];
                    assert_eq!(state.inline_conflict(&row.id).unwrap().apply_to_all_count, Some(3 - i));
                    if skip_all {
                        state.apply(SftpAction::ToggleConflictApplyAll);
                        state.apply(SftpAction::ResolveConflict(SftpConflictResolution::Skip));
                    } else {
                        let cmd = if i == 0 { Command::Cancel } else { Command::CancelAll };
                        state.apply(cmd.action(row, true).unwrap());
                    }
                });
                while let Ok(update) = updates.try_recv() {
                    LiveSftpController::apply_transfer_progress_to_workspace(
                        &mut state, &update.progress, &update.source_label, &update.target_label, update.details,
                    );
                }
                if !skip_all && i == 1 {
                    assert!(matches!(result, Err(TransportError::Cancelled)));
                    break;
                }
                assert!(!result.unwrap());
            }
            assert_eq!(state.queue_active_count(), 0);
            assert_eq!(state.transfers.len(), 4);
            assert_eq!(state.transfers.last().unwrap().status, SftpTransferStatus::Paused);
            assert!(state.visible_modal().is_none());
            for path in &paths {
                let row = state.transfers.iter().find(|row| row.source_path == *path).unwrap();
                assert_eq!(row.status, SftpTransferStatus::Cancelled);
                assert_eq!(row.total_bytes, 8);
                assert_eq!(std::fs::read(path).unwrap(), b"incoming");
                assert_eq!(std::fs::read(&row.target_path).unwrap(), b"original");
            }
        }
    }

    #[tokio::test]
    async fn failed_writer_reports_destination_error_and_no_uncommitted_bytes() {
        let root = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        let src = root.path().join("large");
        std::fs::write(&src, vec![1; 4 * 1024 * 1024]).unwrap();
        let dest = root.path().join("missing/result");
        let updates = ctrl.progress_events();
        let err = ctrl.transfer_file(
            "failed-writer".into(), LOCAL_FS_KEY, LOCAL_FS_KEY, src.to_str().unwrap(),
            dest.to_str().unwrap(), "local", "local", None,
        ).await.unwrap_err();
        assert!(!err.to_string().contains("writer aborted"));
        let mut last = updates.try_recv().unwrap();
        while let Ok(next) = updates.try_recv() { last = next; }
        assert_eq!(last.progress.state, TransferState::Failed);
        assert_eq!(last.progress.bytes_transferred, 0);
        assert!(last.progress.checkpoint.is_none());
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn stopping_one_pending_batch_leaves_another_conflict_untouched() {
        use crate::chrome::sftp::state::{SftpAction, SftpTransferStatus};
        let tmp = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        ctrl.register_session("target", "test", Arc::new(LocalFsSession::new(None)));
        let src = tmp.path().join("source");
        let dst = tmp.path().join("destination");
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&dst).unwrap();
        for name in ["first", "second"] {
            std::fs::write(src.join(name), format!("incoming-{name}")).unwrap();
            std::fs::write(dst.join(name), format!("original-{name}")).unwrap();
        }
        let first = src.join("first");
        let second = src.join("second");
        let mut first_batch = SftpBatchConflicts::default();
        let mut second_batch = SftpBatchConflicts::default();
        let events = ctrl.runtime_events();
        let mut state = SftpWorkspaceState::default();
        let first_action = ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY, "target", first.to_str().unwrap(), dst.to_str().unwrap(),
            false, SftpPaneSide::Right, &mut first_batch,
        );
        let second_action = ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY, "target", second.to_str().unwrap(), dst.to_str().unwrap(),
            false, SftpPaneSide::Right, &mut second_batch,
        );
        let (first_result, second_result, ()) = tokio::join!(first_action, second_action, async {
            let mut ids = HashMap::new();
            for _ in 0..2 {
                let event = tokio::time::timeout(std::time::Duration::from_secs(3), events.recv())
                    .await.unwrap().unwrap();
                let SftpRuntimeEvent::ConflictDetected { ref item, .. } = event else {
                    panic!("expected conflict")
                };
                ids.insert(item.file_name.clone(), item.transfer_id.clone());
                LiveSftpController::apply_runtime_event(&mut state, event);
            }
            state.apply(SftpAction::ResolveTransferConflict {
                id: ids["first"].clone(), resolution: SftpConflictResolution::Stop, apply_to_all: false,
            });
            assert_eq!(state.transfers.iter().find(|row| row.id == ids["first"]).unwrap().status, SftpTransferStatus::Cancelled);
            assert_eq!(state.transfers.iter().find(|row| row.id == ids["second"]).unwrap().status, SftpTransferStatus::Attention);
            assert!(state.inline_conflict(&ids["second"]).is_some());
            state.apply(SftpAction::ResolveTransferConflict {
                id: ids["second"].clone(), resolution: SftpConflictResolution::Rename, apply_to_all: false,
            });
        });
        assert!(matches!(first_result, Err(TransportError::Cancelled)));
        assert!(second_result.unwrap());
        assert_eq!(std::fs::read(dst.join("first")).unwrap(), b"original-first");
        assert_eq!(std::fs::read(dst.join("second")).unwrap(), b"original-second");
        assert_eq!(std::fs::read(dst.join("second (copy)")).unwrap(), b"incoming-second");
    }

    #[tokio::test]
    async fn clipboard_and_picker_transfers_preserve_sources_through_conflicts() {
        use crate::chrome::sftp::state::{SftpAction, SftpModalState};
        let tmp = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        ctrl.register_session("target", "test", Arc::new(LocalFsSession::new(None)));
        let src = tmp.path().join("source");
        let dst = tmp.path().join("destination");
        std::fs::create_dir_all(src.join("docs/deep")).unwrap();
        std::fs::create_dir(&dst).unwrap();
        std::fs::write(src.join("docs/deep/note"), b"contents").unwrap();
        let file = src.join("note");
        std::fs::write(&file, b"incoming").unwrap();
        std::fs::write(dst.join("note"), b"original").unwrap();
        let mut state = SftpWorkspaceState::default();
        let mut decisions = SftpBatchConflicts::default();
        let events = ctrl.runtime_events();
        for (choice, cut) in [
            (SftpConflictResolution::Skip, true),
            (SftpConflictResolution::Stop, true),
            (SftpConflictResolution::Rename, true),
        ] {
            let action = ctrl.copy_or_move_to_directory(
                LOCAL_FS_KEY,
                "target",
                file.to_str().unwrap(),
                dst.to_str().unwrap(),
                cut,
                SftpPaneSide::Right,
                &mut decisions,
            );
            let (result, ()) = tokio::join!(action, async {
                let event = tokio::time::timeout(std::time::Duration::from_secs(3), events.recv())
                    .await
                    .unwrap()
                    .unwrap();
                LiveSftpController::apply_runtime_event(&mut state, event);
                assert!(matches!(
                    state.visible_modal(),
                    Some(SftpModalState::Conflict { .. })
                ));
                assert_eq!(std::fs::read(&file).unwrap(), b"incoming");
                assert_eq!(std::fs::read(dst.join("note")).unwrap(), b"original");
                // The destination and source cannot be redirected by a pane/tab change while waiting.
                state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
                state.apply(SftpAction::ResolveConflict(choice));
            });
            match choice {
                SftpConflictResolution::Stop => {
                    assert!(matches!(result, Err(TransportError::Cancelled)));
                    // A new paste after Stop starts a distinct selection, with fresh decisions.
                    decisions = SftpBatchConflicts::default();
                }
                SftpConflictResolution::Skip => assert!(!result.unwrap()),
                _ => assert!(result.unwrap()),
            }
            assert_eq!(file.exists(), choice != SftpConflictResolution::Rename);
        }
        let renamed = "note (copy)";
        assert_eq!(std::fs::read(dst.join(renamed)).unwrap(), b"incoming");
        assert_eq!(std::fs::read(dst.join("note")).unwrap(), b"original");
        let folder = src.join("docs");
        let request = ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY,
            "target",
            folder.to_str().unwrap(),
            dst.to_str().unwrap(),
            false,
            SftpPaneSide::Right,
            &mut decisions,
        );
        assert!(request.await.unwrap());
        assert_eq!(
            std::fs::read(dst.join("docs/deep/note")).unwrap(),
            b"contents"
        );
        let invalid = ctrl
            .copy_or_move_to_directory(
                LOCAL_FS_KEY,
                LOCAL_FS_KEY,
                folder.to_str().unwrap(),
                folder.join("deep").to_str().unwrap(),
                false,
                SftpPaneSide::Right,
                &mut decisions,
            )
            .await;
        assert!(invalid.is_err());
        assert!(!folder.join("deep/docs").exists());
    }

    #[tokio::test]
    async fn editor_scp_direct_save_normalizes_crlf_preserves_mode_and_retains_dirty_on_error() {
        let tmp = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        let file = tmp.path().join("remote-scp.sh");
        std::fs::write(&file, b"original\r\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).unwrap();
        }
        // Writable backing store without SFTP pipelined writer, exercising SCP fallback path.
        ctrl.register_ssh_filesystem(
            "scp",
            "lab".into(),
            Arc::new(LocalFsSession::new(None)),
            ActiveFileProtocol::Scp,
        );
        let mut editor = CodeEditorState::default();
        ctrl.open_in_editor("scp", "lab", file.to_str().unwrap(), &mut editor)
            .await
            .unwrap();
        let tab = editor.active_tab().unwrap();
        editor.apply(crate::chrome::editor::EditorAction::UpdateContent {
            tab_id: tab.id.clone(),
            content: "#!/bin/sh\r\necho ok\r\n".into(),
        });
        ctrl.save_active_editor_tab("scp", &mut editor)
            .await
            .unwrap();
        let tab = editor.active_tab().unwrap();
        assert!(!tab.is_dirty() && tab.save_error.is_none());
        assert_eq!(std::fs::read(&file).unwrap(), b"#!/bin/sh\necho ok\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777;
            assert_eq!(mode, 0o750);
        }

        // Error path: unencodable draft must fail without modifying the remote file or clearing dirty.
        let tab_id = editor.active_tab().unwrap().id.clone();
        editor.active_tab_mut().unwrap().encoding = "ISO-8859-1".into();
        editor.apply(crate::chrome::editor::EditorAction::UpdateContent {
            tab_id,
            content: "北京".into(),
        });
        let err = ctrl.save_active_editor_tab("scp", &mut editor).await;
        assert!(err.is_err());
        let tab = editor.active_tab().unwrap();
        assert!(tab.is_dirty() && tab.save_error.is_some());
        assert_eq!(tab.content, "北京");
        assert_eq!(std::fs::read(&file).unwrap(), b"#!/bin/sh\necho ok\n");
    }

    #[tokio::test]
    async fn editor_sftp_direct_save_atomic_preserves_mode_symlink_and_dirty_on_error() {
        let tmp = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        let file = tmp.path().join("remote-sftp.sh");
        std::fs::write(&file, b"old\r\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).unwrap();
        }
        let fs = Arc::new(LocalFsSession::new(None));
        let endpoint = "sftp-lab".to_string();
        let dest_key = format!(
            "overwrite:{endpoint}:{}",
            file.canonicalize().unwrap().to_string_lossy()
        );
        // Exercise the exact SFTP atomic publish path directly.
        let written = ctrl
            .publish_editor_bytes(
                fs.as_ref(),
                Bytes::from_static(b"#!/bin/sh\necho sftp\n"),
                file.to_str().unwrap(),
                dest_key.clone(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(written, b"#!/bin/sh\necho sftp\n".len() as u64);
        assert_eq!(std::fs::read(&file).unwrap(), b"#!/bin/sh\necho sftp\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777;
            assert_eq!(mode, 0o750);
        }
        // No leftover staged .part or .bak files in parent directory.
        let leftovers: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with(".netcatty-"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

        // Symlink target must be written in-place without replacing the symlink itself.
        #[cfg(unix)]
        {
            let target = tmp.path().join("real-target.txt");
            let link = tmp.path().join("link-target.txt");
            std::fs::write(&target, b"before\n").unwrap();
            std::os::unix::fs::symlink(&target, &link).unwrap();
            ctrl.publish_editor_bytes(
                fs.as_ref(),
                Bytes::from_static(b"after-link\n"),
                link.to_str().unwrap(),
                format!("overwrite:{endpoint}:link"),
                CancellationToken::new(),
            )
            .await
            .unwrap();
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "symlink must be preserved"
            );
            assert_eq!(std::fs::read(&target).unwrap(), b"after-link\n");
        }

        // Directory path must fail safely without corrupting anything.
        let dir = tmp.path().join("subdir");
        std::fs::create_dir(&dir).unwrap();
        let err = ctrl
            .publish_editor_bytes(
                fs.as_ref(),
                Bytes::from_static(b"nope"),
                dir.to_str().unwrap(),
                format!("overwrite:{endpoint}:dir"),
                CancellationToken::new(),
            )
            .await;
        assert!(err.is_err());
    }

    #[tokio::test]
    async fn editor_io_preserves_large_files_encodings_and_original_bytes_on_error() {
        let tmp = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        let file = tmp.path().join("data.txt");
        let path = file.to_str().unwrap();
        let content = format!("{}END", "x".repeat(5 * 1024 * 1024));
        tokio::fs::write(&file, &content).await.unwrap();
        assert_eq!(
            ctrl.read_text_file_for_editor(LOCAL_FS_KEY, path)
                .await
                .unwrap(),
            content
        );
        assert!(ctrl.read_text_file(LOCAL_FS_KEY, path, 100).await.is_err());
        let f = tokio::fs::File::create(&file).await.unwrap();
        f.set_len(MAX_BUILTIN_SFTP_EDITOR_BYTES + 1).await.unwrap();
        drop(f);
        assert!(ctrl
            .read_text_file_for_editor(LOCAL_FS_KEY, path)
            .await
            .unwrap_err()
            .to_string()
            .contains("10 MB"));

        for (codec, text) in [
            ("UTF-8", "\u{feff}café\r\n"),
            ("GB18030", "北京"),
            ("Shift-JIS", "大阪"),
            ("ISO-8859-1", "München\u{80}"),
        ] {
            ctrl.write_editor_contents(LOCAL_FS_KEY, path, text, codec)
                .await
                .unwrap();
            assert_eq!(
                ctrl.read_editor_contents(LOCAL_FS_KEY, path, codec)
                    .await
                    .unwrap(),
                text
            );
        }
        let disk = tokio::fs::read(&file).await.unwrap();
        assert!(ctrl
            .write_editor_contents(LOCAL_FS_KEY, path, "北京", "ISO-8859-1")
            .await
            .is_err());
        assert_eq!(disk, tokio::fs::read(&file).await.unwrap());
        assert!(ctrl
            .read_editor_contents(LOCAL_FS_KEY, path, "UTF-8")
            .await
            .is_err());
        tokio::fs::remove_file(&file).await.unwrap();
        assert!(ctrl
            .read_text_file_for_editor(LOCAL_FS_KEY, path)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn live_sftp_controller_local_browse_transfer_editor_and_archive() {
        let tmp = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(tmp.path().to_path_buf());

        let subdir = tmp.path().join("docs");
        ctrl.mkdir(LOCAL_FS_KEY, subdir.to_str().unwrap())
            .await
            .unwrap();

        let src_file = subdir.join("notes.txt");
        ctrl.write_text_file(LOCAL_FS_KEY, src_file.to_str().unwrap(), "hello netcatty\n")
            .await
            .unwrap();

        let entries = ctrl
            .list_dir(LOCAL_FS_KEY, subdir.to_str().unwrap())
            .await
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "notes.txt");

        // Open in built-in CodeEditorState, modify, and save back
        let mut editor = CodeEditorState::default();
        ctrl.open_in_editor(
            LOCAL_FS_KEY,
            "Local",
            src_file.to_str().unwrap(),
            &mut editor,
        )
        .await
        .unwrap();
        assert_eq!(editor.active_tab().unwrap().content, "hello netcatty\n");
        let tab_id = editor.active_tab().unwrap().id.clone();
        editor.apply(crate::chrome::editor::EditorAction::UpdateContent {
            tab_id,
            content: "updated via editor\n".into(),
        });
        ctrl.save_active_editor_tab(LOCAL_FS_KEY, &mut editor)
            .await
            .unwrap();
        assert_eq!(
            tokio::fs::read_to_string(&src_file).await.unwrap(),
            "updated via editor\n"
        );

        // Cross-pane streaming transfer + workspace state sync
        let dst_file = tmp.path().join("notes-copy.txt");
        let done = ctrl
            .transfer_file(
                "tx-1".into(),
                LOCAL_FS_KEY,
                LOCAL_FS_KEY,
                src_file.to_str().unwrap(),
                dst_file.to_str().unwrap(),
                "Local",
                "Local",
                None,
            )
            .await
            .unwrap();
        assert_eq!(done.state, TransferState::Completed);

        let mut ws = SftpWorkspaceState::default();
        LiveSftpController::apply_transfer_progress_to_workspace(&mut ws, &done, "Local", "Local", Default::default());
        assert!(ws
            .transfers
            .iter()
            .any(|t| t.id == "tx-1" && t.status == SftpTransferStatus::Completed));

        // Archive create + extract
        let arch = tmp.path().join("docs.tar.gz");
        let out_dir = tmp.path().join("unpacked");
        ctrl.create_archive(
            LOCAL_FS_KEY,
            &[src_file.to_string_lossy().into_owned()],
            arch.to_str().unwrap(),
        )
        .await
        .unwrap();
        ctrl.extract_archive(
            LOCAL_FS_KEY,
            arch.to_str().unwrap(),
            out_dir.to_str().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            tokio::fs::read_to_string(out_dir.join("notes.txt"))
                .await
                .unwrap(),
            "updated via editor\n"
        );
    }

    #[test]
    fn partial_delete_localizes_empty_errors_and_preserves_server_text() {
        for (locale, delete, refresh, denied) in [
            ("en", "Delete failed", "Failed to refresh directory", "Permission denied"),
            ("zh-CN", "删除失败", "刷新目录失败", "权限不足"),
        ] {
            let m = crate::chrome::i18n::Messages::for_locale(locale);
            for reason in ["", " \t\n"] {
                let error = TransportError::PermissionDenied(reason.into());
                assert_eq!(DeleteError::Delete(error).message(m), format!("{delete}: {denied}"));
                assert_eq!(DeleteError::Delete(TransportError::Io(reason.into())).message(m), delete);
                assert_eq!(DeleteError::Refresh(TransportError::Io(reason.into())).message(m), refresh);
            }
            let error = TransportError::PermissionDenied(" fixture B ".into());
            assert_eq!(DeleteError::Delete(error).message(m), format!("{delete}:  fixture B "));
        }
    }

    #[tokio::test]
    async fn partial_delete_refreshes_successes_and_retries_only_outstanding_paths() {
        let dir = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(dir.path().to_path_buf());
        let first = dir.path().join("first");
        let blocked = dir.path().join("blocked");
        let second = blocked.join("second");
        let last = blocked.join("last");
        std::fs::write(&first, "first").unwrap();
        std::fs::write(&blocked, "not a directory").unwrap();
        let paths: Vec<_> = [&first, &second, &last].map(|path| path.display().to_string()).into();
        let result = ctrl.delete_paths(LOCAL_FS_KEY, &paths).await.unwrap();
        assert!(!first.exists());
        assert!(!result.errors.is_empty());
        assert_eq!(result.remaining, paths[1..]);
        assert_eq!(result.listings.len(), 1);
        assert!(result.listings[0].1.iter().all(|entry| entry.name != "first"));

        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir(&blocked).unwrap();
        std::fs::write(&first, "new file at previous path").unwrap();
        std::fs::write(&second, "second").unwrap();
        std::fs::write(&last, "last").unwrap();
        let retry = ctrl.delete_paths(LOCAL_FS_KEY, &result.remaining).await.unwrap();
        assert!(retry.errors.is_empty() && retry.remaining.is_empty());
        assert!(first.exists() && !second.exists() && !last.exists());
    }

    #[tokio::test]
    async fn live_delete_paths_move_copy_conflict_resolution_and_10mb_guard() {
        let tmp = TempDirGuard::new();
        let ctrl = LiveSftpController::with_local_home(tmp.path().to_path_buf());

        let src_dir = tmp.path().join("src");
        let dst_dir = tmp.path().join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        // 1. Real multi-path delete across directories
        let del_a = src_dir.join("del_a.txt");
        let del_b = dst_dir.join("del_b.txt");
        std::fs::write(&del_a, "a").unwrap();
        std::fs::write(&del_b, "b").unwrap();
        let refreshed = ctrl
            .delete_paths(
                LOCAL_FS_KEY,
                &[
                    del_a.to_string_lossy().into_owned(),
                    del_b.to_string_lossy().into_owned(),
                ],
            )
            .await
            .unwrap();
        assert!(refreshed.errors.is_empty());
        assert!(refreshed.remaining.is_empty());
        assert_eq!(refreshed.listings.len(), 2);
        assert!(!del_a.exists());
        assert!(!del_b.exists());

        // 2. Real Move & Copy
        let f1 = src_dir.join("alpha.txt");
        std::fs::write(&f1, "alpha-body").unwrap();
        ctrl.move_or_copy_entries(
            LOCAL_FS_KEY,
            src_dir.to_str().unwrap(),
            &["alpha.txt".into()],
            dst_dir.to_str().unwrap(),
            true, // copy
        )
        .await
        .unwrap();
        assert!(f1.exists());
        assert_eq!(
            std::fs::read_to_string(dst_dir.join("alpha.txt")).unwrap(),
            "alpha-body"
        );

        let f2 = src_dir.join("beta.txt");
        std::fs::write(&f2, "beta-body").unwrap();
        let occupied = dst_dir.join("beta.txt");
        std::fs::write(&occupied, "independent-content").unwrap();
        assert!(ctrl.move_or_copy_entries(
            LOCAL_FS_KEY,
            src_dir.to_str().unwrap(),
            &["beta.txt".into()],
            dst_dir.to_str().unwrap(),
            false,
        ).await.is_err());
        assert_eq!(std::fs::read(&f2).unwrap(), b"beta-body");
        assert_eq!(std::fs::read(&occupied).unwrap(), b"independent-content");
        std::fs::remove_file(&occupied).unwrap();
        ctrl.move_or_copy_entries(
            LOCAL_FS_KEY,
            src_dir.to_str().unwrap(),
            &["beta.txt".into()],
            dst_dir.to_str().unwrap(),
            false, // move
        )
        .await
        .unwrap();
        assert!(!f2.exists());
        assert_eq!(
            std::fs::read_to_string(dst_dir.join("beta.txt")).unwrap(),
            "beta-body"
        );

        // 3. Real Conflict Resolution: Rename, Overwrite, Merge, and Symlink-unlink safety
        let incoming = src_dir.join("dup.txt");
        let existing = dst_dir.join("dup.txt");
        std::fs::write(&incoming, "new-content").unwrap();
        std::fs::write(&existing, "old-content").unwrap();

        let item = SftpConflictItem {
            transfer_id: "tx-dup".into(),
            source_fs_key: LOCAL_FS_KEY.into(),
            target_fs_key: LOCAL_FS_KEY.into(),
            target_side: SftpPaneSide::Right,
            target_dir: dst_dir.to_string_lossy().into_owned(),
            file_name: "dup.txt".into(),
            source_path: incoming.to_string_lossy().into_owned(),
            target_path: existing.to_string_lossy().into_owned(),
            is_directory: false,
            existing_type: Some(SftpConflictExistingType::File),
            apply_to_all_count: None,
            existing_size: 11,
            new_size: 11,
            existing_modified: "--".into(),
            new_modified: "--".into(),
        };
        let renamed_path = ctrl
            .resolve_conflict_item(&item, SftpConflictResolution::Rename, "Local", "Local")
            .await
            .unwrap()
            .unwrap();
        assert!(renamed_path.ends_with("dup (copy).txt"));
        assert_eq!(std::fs::read_to_string(&renamed_path).unwrap(), "new-content");
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "old-content");

        ctrl.resolve_conflict_item(&item, SftpConflictResolution::Overwrite, "Local", "Local")
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "new-content");

        // Directory Merge preserves destination-only files
        let src_folder = src_dir.join("pkg");
        let dst_folder = dst_dir.join("pkg");
        std::fs::create_dir_all(&src_folder).unwrap();
        std::fs::create_dir_all(&dst_folder).unwrap();
        std::fs::write(src_folder.join("from_src.txt"), "src").unwrap();
        std::fs::write(dst_folder.join("only_dst.txt"), "keep-me").unwrap();
        let dir_item = SftpConflictItem {
            transfer_id: "tx-merge".into(),
            source_fs_key: LOCAL_FS_KEY.into(),
            target_fs_key: LOCAL_FS_KEY.into(),
            target_side: SftpPaneSide::Right,
            target_dir: dst_dir.to_string_lossy().into_owned(),
            file_name: "pkg".into(),
            source_path: src_folder.to_string_lossy().into_owned(),
            target_path: dst_folder.to_string_lossy().into_owned(),
            is_directory: true,
            existing_type: Some(SftpConflictExistingType::Directory),
            apply_to_all_count: None,
            existing_size: 0,
            new_size: 0,
            existing_modified: "--".into(),
            new_modified: "--".into(),
        };
        ctrl.resolve_conflict_item(&dir_item, SftpConflictResolution::Merge, "Local", "Local")
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dst_folder.join("from_src.txt")).unwrap(),
            "src"
        );
        assert_eq!(
            std::fs::read_to_string(dst_folder.join("only_dst.txt")).unwrap(),
            "keep-me"
        );

        // An unreadable source during Replace leaves the complete pre-existing directory intact.
        let mut failed = dir_item.clone();
        failed.source_path = src_dir.join("missing-source").to_string_lossy().into_owned();
        assert!(ctrl.resolve_conflict_item(&failed, SftpConflictResolution::Overwrite, "Local", "Local").await.is_err());
        assert_eq!(std::fs::read(dst_folder.join("only_dst.txt")).unwrap(), b"keep-me");
        assert!(!std::fs::read_dir(&dst_dir).unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().starts_with(".netcatty-")));

        // Symlink replace unlinks link itself without overwriting target
        #[cfg(unix)]
        {
            let real_target = tmp.path().join("protected.txt");
            let sym_path = dst_dir.join("link.txt");
            std::fs::write(&real_target, "do-not-clobber").unwrap();
            std::os::unix::fs::symlink(&real_target, &sym_path).unwrap();
            let sym_item = SftpConflictItem {
                transfer_id: "tx-sym".into(),
                source_fs_key: LOCAL_FS_KEY.into(),
                target_fs_key: LOCAL_FS_KEY.into(),
                target_side: SftpPaneSide::Right,
                target_dir: dst_dir.to_string_lossy().into_owned(),
                file_name: "link.txt".into(),
                source_path: incoming.to_string_lossy().into_owned(),
                target_path: sym_path.to_string_lossy().into_owned(),
                is_directory: false,
                existing_type: Some(SftpConflictExistingType::Symlink),
                apply_to_all_count: None,
                existing_size: 0,
                new_size: 11,
                existing_modified: "--".into(),
                new_modified: "--".into(),
            };
            ctrl.resolve_conflict_item(&sym_item, SftpConflictResolution::Overwrite, "Local", "Local")
                .await
                .unwrap();
            assert_eq!(
                std::fs::read_to_string(&real_target).unwrap(),
                "do-not-clobber"
            );
            assert_eq!(std::fs::read_to_string(&sym_path).unwrap(), "new-content");
        }

        // 4. Built-in editor 10 MB pre-read rejection
        let huge = tmp.path().join("too-big.log");
        let f = std::fs::File::create(&huge).unwrap();
        f.set_len(MAX_BUILTIN_SFTP_EDITOR_BYTES + 1).unwrap();
        let err = ctrl
            .read_text_file_for_editor(LOCAL_FS_KEY, huge.to_str().unwrap())
            .await
            .expect_err("must reject >10MB before reading");
        assert!(err.to_string().contains("10 MB"));
    }

    #[tokio::test]
    async fn disconnect_session_soft_closes_while_transfer_lease_held_and_hard_closes_on_release() {
        let tmp = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(tmp.path().to_path_buf());
        let remote_key = "host:demo-lease#sftp=test";
        ctrl.register_session(
            remote_key,
            "demo-fp",
            Arc::new(LocalFsSession::new(Some(tmp.path().to_path_buf()))),
        );
        assert!(ctrl.session(remote_key).is_ok());

        // Acquire a transfer lease, then call disconnect_session -> must soft-close and KEEP session alive
        let leased = ctrl.acquire_transfer_leases("tx-lease-1", remote_key, LOCAL_FS_KEY);
        assert_eq!(leased.len(), 1);
        assert_eq!(leased[0].key, remote_key);
        ctrl.disconnect_session(remote_key).await.unwrap();
        assert!(
            ctrl.session_leases().is_soft_closed(remote_key),
            "disconnect_session must mark soft-closed while transfer holds lease"
        );
        assert!(
            ctrl.session(remote_key).is_ok(),
            "session must remain usable until transfer lease releases"
        );

        // Releasing the final lease must commit hard-close and remove the session
        ctrl.release_transfer_leases("tx-lease-1", &leased).await;
        assert!(
            ctrl.session(remote_key).is_err(),
            "session must be hard-closed once last transfer lease releases"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn external_edit_atomic_save_survives_other_owner_disconnect() {
        let root = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        let edits = root.path().join("Netcatty");
        let mut owners = Vec::new();
        for key in ["host:a#sftp=1", "host:b#sftp=2"] {
            let home = root.path().join(key);
            std::fs::create_dir(&home).unwrap();
            let source = home.join("same.bin");
            std::fs::write(&source, key).unwrap();
            ctrl.register_session(key, key, Arc::new(LocalFsSession::new(Some(home))));
            let path = ctrl.prepare_external_edit(key, source.to_str().unwrap(), &edits).await.unwrap();
            let rx = ctrl.watch_external_edit(&path).unwrap().unwrap();
            owners.push((key, source, path, rx));
        }
        let (b, source_b, path_b, rx_b) = owners.pop().unwrap();
        let (a, source_a, path_a, rx_a) = owners.pop().unwrap();
        let timeout = std::time::Duration::from_secs(5);
        // FSEvents may deliver the initial downloads after registration.
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        while rx_a.try_recv().is_ok() {}
        while rx_b.try_recv().is_ok() {}
        let replacement = edits.join("replacement");
        std::fs::write(&replacement, [0, 255, 42]).unwrap();
        std::fs::rename(&replacement, &path_b).unwrap();
        let changed = tokio::time::timeout(timeout, rx_b.recv()).await.unwrap().unwrap();
        assert_eq!(changed, path_b);
        assert!(rx_a.is_empty());
        ctrl.disconnect_session(a).await.unwrap();
        assert!(!path_a.exists());
        assert!(tokio::time::timeout(timeout, rx_a.recv()).await.unwrap().is_err());
        assert_eq!(ctrl.sync_external_edit(&path_a).await.unwrap(), None);
        assert_eq!(ctrl.sync_external_edit(&changed).await.unwrap(), Some(3));
        assert_eq!(std::fs::read(&source_b).unwrap(), [0, 255, 42]);
        assert_eq!(std::fs::read_to_string(source_a).unwrap(), a);
        ctrl.disconnect_session(b).await.unwrap();
        assert!(std::fs::read_dir(edits).unwrap().next().is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn external_edit_streams_binary_sync_and_cleans_up_on_disconnect() {
        let tmp = tempfile::tempdir().unwrap();
        let remote_dir = tmp.path().join("remote");
        let edit_temp = tmp.path().join("Netcatty");
        std::fs::create_dir_all(&remote_dir).unwrap();
        let remote_file = remote_dir.join("image.bin");
        let original = vec![0x00, 0xFF, 0x89, b'P', b'N', b'G', 0xFE, 0xED];
        std::fs::write(&remote_file, &original).unwrap();

        let ctrl = LiveSftpController::with_local_home(tmp.path().to_path_buf());
        let remote_key = "host:ext-edit#sftp=test";
        ctrl.register_session(
            remote_key,
            "ext-fp",
            Arc::new(LocalFsSession::new(Some(remote_dir.clone()))),
        );

        let local_temp = ctrl
            .prepare_external_edit(remote_key, remote_file.to_str().unwrap(), &edit_temp)
            .await
            .expect("prepare_external_edit");
        assert!(ctrl.watch_external_edit(&local_temp).unwrap().is_some());
        assert!(ctrl.watch_external_edit(&local_temp).unwrap().is_none());

        let failed_launch = ctrl
            .prepare_external_edit(remote_key, remote_file.to_str().unwrap(), &edit_temp)
            .await
            .unwrap();
        assert_ne!(failed_launch, local_temp);
        ctrl.stop_external_edit(&failed_launch);
        assert!(!failed_launch.exists());
        assert_eq!(std::fs::read(&local_temp).unwrap(), original);

        let updated = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x01, 0x02];
        std::fs::write(&local_temp, &updated).unwrap();
        let written = ctrl
            .sync_external_edit(&local_temp)
            .await
            .expect("sync_external_edit streams binary bytes");
        assert_eq!(written, Some(updated.len() as u64));
        assert_eq!(std::fs::read(&remote_file).unwrap(), updated);

        ctrl.disconnect_session(remote_key).await.unwrap();
        assert!(
            !local_temp.exists(),
            "disconnect_session must stop watchers and unlink temp files"
        );
    }

    #[tokio::test]
    async fn sftp03_concurrency_gate_enforces_limit_and_cancels_queued() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let gate = Arc::new(TransferConcurrencyGate::new(2));
        assert_eq!(gate.limit(), 2);
        gate.set_limit(99);
        assert_eq!(gate.limit(), 6);
        gate.set_limit(0);
        assert_eq!(gate.limit(), 6);
        gate.set_limit(2);

        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let queued_cancel = CancellationToken::new();

        // Hold 2 slots initially so a 3rd item sits in Queued and can be cancelled cleanly.
        let g1 = gate.acquire(&CancellationToken::new()).await.unwrap();
        let g2 = gate.acquire(&CancellationToken::new()).await.unwrap();
        let gate_c = Arc::clone(&gate);
        let cancel_c = queued_cancel.clone();
        let waiting = tokio::spawn(async move { gate_c.acquire(&cancel_c).await });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        queued_cancel.cancel();
        assert!(matches!(
            waiting.await.unwrap(),
            Err(TransportError::Cancelled)
        ));
        drop((g1, g2));

        // Run 5 concurrent acquisitions under limit=2 and assert max_active == 2.
        let mut tasks = Vec::new();
        for _ in 0..5 {
            let gate = Arc::clone(&gate);
            let active = Arc::clone(&active);
            let max_active = Arc::clone(&max_active);
            tasks.push(tokio::spawn(async move {
                let _guard = gate.acquire(&CancellationToken::new()).await.unwrap();
                let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                max_active.fetch_max(cur, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                active.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
        assert_eq!(max_active.load(Ordering::SeqCst), 2);
    }
}

#[tokio::test]
async fn directory_readers_share_one_listing_and_release_it_after_the_last_paint() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("row.txt"), "test").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let dir = root.path().to_str().unwrap();
    let old = ctrl.list_dir(LOCAL_FS_KEY, dir).await.unwrap();
    let entries = ctrl.list_dir(LOCAL_FS_KEY, dir).await.unwrap();
    assert!(!ctrl.listing_is_current(LOCAL_FS_KEY, dir, &old));
    assert!(Arc::ptr_eq(&ctrl.cached_entries(LOCAL_FS_KEY, dir), &entries));
    let weak = Arc::downgrade(&entries);
    let mut state = SftpWorkspaceState::seeded_for_test();
    state.set_directory_entries(LOCAL_FS_KEY, dir, entries);
    let tab = state.left.active_tab().unwrap();
    let rows = state.visible_entries_for_tab(tab, dir);
    assert!(std::ptr::eq(&*rows[0], &state.raw_entries(LOCAL_FS_KEY, dir)[0]));
    drop(state);
    assert_eq!(rows[0].name, "row.txt");
    drop(rows);
    assert!(weak.upgrade().is_none());
    assert!(ctrl.cached_entries(LOCAL_FS_KEY, dir).is_empty());
}

#[tokio::test]
async fn old_remote_directories_expire_without_invalidating_queued_replies() {
    let root = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    ctrl.register_session("remote", "test", Arc::new(LocalFsSession::new(None)));
    let dir = root.path().to_str().unwrap();
    let queued = ctrl.list_dir("remote", dir).await.unwrap();
    for i in 0..80 {
        let subdir = root.path().join(i.to_string());
        std::fs::create_dir(&subdir).unwrap();
        ctrl.list_dir("remote", subdir.to_str().unwrap()).await.unwrap();
    }
    assert!(ctrl.listing_is_current("remote", dir, &queued));
    assert!(ctrl.cached_dirs.read().len() <= 9);
    let weak = Arc::downgrade(&queued);
    drop(queued);
    assert!(weak.upgrade().is_none());
}

fn apply_directory_event(
    ui: &mut SftpWorkspaceState,
    state: TransferState,
    child: bool,
    warning: Option<&str>,
) {
    use crate::chrome::sftp::transfer_center::TransferControlKind;
    let progress = TransferProgress {
        transfer_id: if child { "late-child" } else { "folder" }.into(),
        direction: TransferDirection::Upload,
        state,
        source_path: "/source/docs".into(),
        dest_path: "/target/docs".into(),
        bytes_transferred: if state == TransferState::Completed { 100 } else { 5 },
        total_bytes: Some(100),
        bytes_per_sec: 0,
        error: (state == TransferState::Failed).then(|| "original error".into()),
        checkpoint: None,
    };
    LiveSftpController::apply_transfer_progress_to_workspace(ui, &progress, "local", "host", TransferDetails {
        parent_id: child.then(|| "folder".into()),
        control_kind: (!child).then_some(TransferControlKind::CompressedUpload),
        is_directory: !child,
        warning: warning.map(str::to_owned),
        ..Default::default()
    });
}

#[test]
fn sftp_late_progress_cannot_reopen_cancelled_directory_or_admit_its_children() {
    let mut ui = SftpWorkspaceState::default();
    apply_directory_event(&mut ui, TransferState::Running, false, None);
    apply_directory_event(&mut ui, TransferState::Cancelled, false, None);
    for child in [false, true] {
        for state in [TransferState::Queued, TransferState::Running, TransferState::Paused, TransferState::Completed] {
            apply_directory_event(&mut ui, state, child, Some("late warning"));
        }
    }
    assert_eq!(ui.transfers.len(), 1);
    assert_eq!(ui.transfers[0].status, SftpTransferStatus::Cancelled);
    assert!(ui.transfer_center.get_task("late-child").is_none());
    let parent = ui.transfer_center.get_task("folder").unwrap();
    assert_eq!(parent.status, SftpTransferStatus::Cancelled.to_task_status());
    assert!(parent.warning.is_none());
}

#[test]
fn sftp_late_progress_keeps_completion_and_warning_until_restart() {
    let mut ui = SftpWorkspaceState::default();
    apply_directory_event(&mut ui, TransferState::Running, false, None);
    apply_directory_event(&mut ui, TransferState::Completed, false, None);
    ui.transfer_center.update("folder", |task| task.end_time = Some(42));
    apply_directory_event(&mut ui, TransferState::Running, false, None);
    apply_directory_event(&mut ui, TransferState::Completed, false, Some("cleanup"));
    apply_directory_event(&mut ui, TransferState::Completed, false, None);
    assert_eq!(ui.transfers[0].status, SftpTransferStatus::Completed);
    assert_eq!(ui.transfers[0].details.warning.as_deref(), Some("cleanup"));
    let task = ui.transfer_center.get_task("folder").unwrap();
    assert_eq!(task.end_time, Some(42));
    assert_eq!(task.warning.as_deref(), Some("cleanup"));
    apply_directory_event(&mut ui, TransferState::Queued, false, None);
    let task = ui.transfer_center.get_task("folder").unwrap();
    assert!(task.end_time.is_none() && task.warning.is_none());
    apply_directory_event(&mut ui, TransferState::Failed, false, None);
    apply_directory_event(&mut ui, TransferState::Completed, false, Some("cleanup"));
    assert_eq!(ui.transfers[0].status, SftpTransferStatus::Failed);
    assert_eq!(ui.transfers[0].error.as_deref(), Some("original error"));
}
