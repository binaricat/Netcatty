use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_task(id: &str, status: TransferTaskStatus, start_time: u64) -> PersistedTransferTask {
        PersistedTransferTask {
            id: id.to_string(),
            file_name: format!("{id}.bin"),
            source_path: format!("/source/{id}.bin"),
            target_path: format!("/target/{id}.bin"),
            directory_checkpoint: None,
            directory_entry_index: None,
            directory_entry_identity: None,
            packed_target_paths: None,
            source_connection_id: "local".to_string(),
            target_connection_id: "remote-1".to_string(),
            target_is_local: Some(false),
            target_host_id: Some("host-1".to_string()),
            target_connection_key: None,
            direction: "upload".to_string(),
            status,
            total_bytes: 100,
            transferred_bytes: if status == TransferTaskStatus::Completed { 100 } else { 25 },
            speed: 0,
            error: None,
            warning: None,
            background: None,
            progress_mode: None,
            start_time,
            end_time: None,
            is_directory: false,
            parent_task_id: None,
            source_last_modified: None,
            preflight_stat_skipped: None,
            retryable: None,
            owner_id: None,
            source_host_id: None,
            source_host_label: None,
            target_host_label: None,
            phase: None,
            control_kind: None,
            resumable: Some(true),
            checkpoint_bytes: None,
            priority: None,
            updated_at: None,
            conflict: None,
            reconnect_required: None,
            lifecycle_epoch: None,
            dismissed_child: false,
            save_as_receipt: None,
        }
    }

    #[test]
    fn save_as_receipt_only_persists_for_an_unfinished_local_publication() {
        use TransferTaskStatus::*;
        let mut sample = sample_task("saveas-v2-example", Transferring, 1);
        sample.phase = Some("publishing".into());
        sample.direction = "download".into();
        sample.save_as_receipt = Some("ab".repeat(64));
        let raw = serialize_sftp_transfer_center(&[sample.clone()]);
        let row = deserialize_sftp_transfer_center(Some(&raw), false, None).tasks.remove(0);
        assert_eq!(row.save_as_receipt, sample.save_as_receipt);
        for reason in ["completed", "directory", "unknown", "unrelated", "invalid"] {
            let mut task = sample.clone();
            match reason {
                "completed" => task.status = Completed,
                "directory" => task.is_directory = true,
                "unknown" => task.id = "ordinary".into(),
                "unrelated" => task.phase = None,
                _ => task.save_as_receipt = Some("not a digest".into()),
            }
            assert!(!serialize_sftp_transfer_center(&[task]).contains("saveAsReceipt"));
        }
    }

    fn indexed_folder(n: usize) -> Vec<PersistedTransferTask> {
        let mut parent = sample_task("index", TransferTaskStatus::Paused, 1);
        parent.is_directory = true;
        parent.total_bytes = n as u64;
        parent.transferred_bytes = 0;
        let mut tasks = vec![parent];
        tasks.extend((0..n).map(|i| {
            let mut task = sample_task(&format!("f{i}"), TransferTaskStatus::Completed, i as u64 + 2);
            task.parent_task_id = Some("index".into());
            task.directory_entry_index = Some(i as u64);
            task.directory_entry_identity = Some(format!("{i:064x}"));
            task
        }));
        tasks
    }

    #[test]
    fn directory_checkpoint_upgrade_uses_the_same_order_for_export_prune_and_resume() {
        let mut rows = indexed_folder(18);
        let mut files = Vec::new();
        for (i, row) in rows[1..].iter_mut().enumerate() {
            let name = if i == 0 { "Z.txt".to_owned() } else { format!("a{i}.txt") };
            row.source_path = format!("/src/{name}");
            row.target_path = format!("/dst/{name}");
            row.directory_entry_index = None;
            row.directory_entry_identity = None;
            row.source_last_modified = Some(101);
            row.total_bytes = 10;
            row.transferred_bytes = 10;
            files.push((row.source_path.clone(), row.target_path.clone(), 10, 101));
        }
        let export: Value = serde_json::from_str(&serialize_sftp_transfer_center(&rows)).unwrap();
        let pruned = prune_sftp_transfer_history(&rows, 100);
        assert_eq!(pruned.len(), 1);
        let cp = pruned[0].directory_checkpoint.as_ref().unwrap();
        assert_eq!(export["tasks"][0]["directoryResumeCheckpoint"]["manifestHash"], cp.manifest);
        assert!(cp.verify_prefix(&mut files));
        assert_eq!(files[0].0, "/src/a1.txt");
        assert_eq!(files[1].0, "/src/a10.txt");
        assert_eq!(files.last().unwrap().0, "/src/Z.txt");
    }

    #[test]
    fn indexed_snapshot_appends_after_a_gap_and_keeps_cleanup_paths() {
        let mut tasks = indexed_folder(4);
        tasks[1].status = TransferTaskStatus::Paused;
        tasks[3].warning = Some("cleanup".into());
        let later = tasks.remove(2);
        let first = prune_sftp_transfer_history(&tasks, 10);
        let cp = first[0].directory_checkpoint.as_ref().unwrap();
        assert_eq!((cp.covered, cp.completed), (1, 0));
        assert_eq!(first.len(), 4);
        let mut restored = deserialize_sftp_transfer_center(
            Some(&serialize_sftp_transfer_center(&first)), false, None
        ).tasks;
        restored.push(later);
        let next = prune_sftp_transfer_history(&restored, 11);
        let cp = next[0].directory_checkpoint.as_ref().unwrap();
        assert_eq!((cp.covered, cp.completed), (4, 2));
        assert_eq!(cp.manifest, "119df8c84e88a0de9df16fa82142c9fcab3234b1f5c977a2814919a0e794f45a");
        assert_eq!(next[0].transferred_bytes, 2);
        assert_eq!(next.len(), 3);
        assert_eq!(next[1].status, TransferTaskStatus::Paused);
        assert_eq!(next[2].warning.as_deref(), Some("cleanup"));
        assert_eq!(prune_sftp_transfer_history(&next, 12), next);
        let mut done = next;
        done[1].status = TransferTaskStatus::Completed;
        let last = prune_sftp_transfer_history(&done, 13);
        assert_eq!(last[0].directory_checkpoint.as_ref().unwrap().completed, 3);
        assert_eq!(last.len(), 2);
    }

    #[test]
    fn indexed_snapshot_compacts_50000_children_like_electron() {
        let tasks = indexed_folder(50_000);
        let start = std::time::Instant::now();
        let pruned = prune_sftp_transfer_history(&tasks, 50001);
        assert_eq!(pruned.len(), 1);
        let cp = pruned[0].directory_checkpoint.as_ref().unwrap();
        assert_eq!((cp.covered, cp.completed), (50000, 50000));
        assert_eq!(cp.manifest, "0efe8021ada37a2c6c698dbb717415e3ae1bf415b70a2dfb66007d20f5ef4ac9");
        let raw = serialize_sftp_transfer_center(&pruned);
        eprintln!("PASS snapshot 50000 files {} bytes {:?}", raw.len(), start.elapsed());
        assert!(raw.len() < 10_000);
        assert_eq!(deserialize_sftp_transfer_center(Some(&raw), false, None).tasks, pruned);
    }

    #[test]
    fn indexed_snapshot_groups_independent_parents_without_rescanning() {
        let mut tasks = Vec::new();
        for i in 0..20_000 {
            let mut pair = indexed_folder(1);
            pair[0].id = format!("parent-{i}");
            pair[1].parent_task_id = Some(pair[0].id.clone());
            pair[1].id = format!("child-{i}");
            tasks.extend(pair);
        }
        let start = std::time::Instant::now();
        let pruned = prune_sftp_transfer_history(&tasks, 10);
        assert_eq!(pruned.len(), 20_000);
        assert!(pruned.iter().all(|p| p.directory_checkpoint.as_ref().unwrap().completed == 1));
        eprintln!("PASS snapshot 20000 parents {:?}", start.elapsed());
    }

    #[test]
    fn directory_manifest_compacts_a_verified_prefix_and_keeps_exceptions() {
        use TransferTaskStatus::*;
        let mut parent = sample_task("parent", Paused, 1);
        parent.is_directory = true;
        let mut tasks = vec![parent];
        for i in 0..100 {
            let mut child = sample_task(&format!("f{i:03}"), Completed, i + 1);
            child.parent_task_id = Some("parent".into());
            child.source_last_modified = Some(500 + i);
            if i == 98 { child.warning = Some("backup remains".into()); }
            if i == 99 { child.status = Failed; }
            tasks.push(child);
        }
        let raw = serialize_sftp_transfer_center(&tasks);
        let mut data: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(data["tasks"].as_array().unwrap().len(), 3);
        assert_eq!(data["tasks"][0]["directoryResumeCheckpoint"]["coveredEntries"],98);
        let mut restored = deserialize_sftp_transfer_center(Some(&raw), false, None).tasks;
        for i in 98..=99 {
            let child = &mut restored[i + 1];
            assert_eq!(child.directory_entry_index.take(), Some(i as u64));
            assert_eq!(child.directory_entry_identity.take().unwrap().len(), 64);
        }
        assert_eq!(restored, tasks);
        data["tasks"][0]["directoryResumeCheckpoint"]["manifestHash"] = json!("invalid");
        let invalid = deserialize_sftp_transfer_center(Some(&data.to_string()),false,None);
        assert_eq!(invalid.tasks.len(),3);
        assert_eq!(invalid.tasks[1].warning.as_deref(), Some("backup remains"));
        tasks[0].status = Failed;
        assert!(!serialize_sftp_transfer_center(&tasks).contains("directoryResumeCheckpoint"));
    }

    // --- sftpEditorFileLimits.test.ts ---
    #[test]
    fn builtin_editor_limit_accepts_10mb_and_rejects_over_10mb() {
        assert!(assert_sftp_file_fits_builtin_editor(None).is_ok());
        assert!(assert_sftp_file_fits_builtin_editor(Some(0)).is_ok());
        assert!(assert_sftp_file_fits_builtin_editor(Some(MAX_BUILTIN_SFTP_EDITOR_BYTES)).is_ok());
        let err = assert_sftp_file_fits_builtin_editor(Some(MAX_BUILTIN_SFTP_EDITOR_BYTES + 1))
            .expect_err("must reject 10MB + 1");
        assert!(err.to_ascii_lowercase().contains("too large"));
        assert!(err.contains("10 MB"));
    }

    // --- SftpPaneDialogs.tsx delete target derivation ---
    #[test]
    fn delete_confirm_derives_single_same_parent_and_multi_parent_displays() {
        let single = derive_delete_confirm_display(&["/srv/app/config.toml".into()], Some("/srv/app"));
        assert!(single.is_single_target);
        assert_eq!(single.delete_path.as_deref(), Some("/srv/app/config.toml"));
        assert!(!single.show_delete_list);
        assert!(single.delete_list_items.is_empty());

        let same_parent = derive_delete_confirm_display(
            &["/srv/app/a.txt".into(), "/srv/app/b.txt".into()],
            Some("/srv/app"),
        );
        assert!(!same_parent.is_single_target);
        assert_eq!(same_parent.delete_path.as_deref(), Some("/srv/app"));
        assert!(same_parent.show_delete_list);
        assert_eq!(same_parent.delete_list_items, vec!["a.txt", "b.txt"]);

        let multi_parent = derive_delete_confirm_display(
            &["/srv/a/x.txt".into(), "/srv/b/y.txt".into()],
            Some("/srv"),
        );
        assert_eq!(multi_parent.delete_path.as_deref(), Some("Multiple locations"));
        assert!(multi_parent.show_delete_list);
        assert_eq!(
            multi_parent.delete_list_items,
            vec!["/srv/a/x.txt", "/srv/b/y.txt"]
        );
    }

    // --- domain/sftpConflict.test.ts + SftpConflictDialog.test.ts ---
    #[test]
    fn conflict_type_compatibility_matrix_and_unlink_rules() {
        use SftpConflictExistingType::*;
        assert!(!can_replace_sftp_conflict(false, Some(Directory)));
        assert!(!can_replace_sftp_conflict(true, Some(File)));
        assert!(can_replace_sftp_conflict(false, Some(File)));
        assert!(can_replace_sftp_conflict(true, Some(Directory)));
        assert!(can_replace_sftp_conflict(true, Some(Symlink)));
        assert!(can_replace_sftp_conflict(false, Some(Symlink)));
        assert!(!can_replace_sftp_conflict(true, None));
        assert!(can_replace_sftp_conflict(false, None));

        assert!(should_unlink_sftp_conflict_before_replace(Some(Symlink)));
        assert!(!should_unlink_sftp_conflict_before_replace(Some(File)));
        assert!(!should_unlink_sftp_conflict_before_replace(Some(Directory)));
        assert!(!should_unlink_sftp_conflict_before_replace(None));

        for (kind, name) in [(None, "unknown"), (Some(File), "file"),
            (Some(Directory), "directory"), (Some(Symlink), "symlink")] {
            assert_eq!(get_sftp_conflict_type_key(false, kind), format!("file:{name}"));
            assert_eq!(get_sftp_conflict_type_key(true, kind), format!("directory:{name}"));
        }
        assert_eq!(sftp_replace_type_mismatch(false, Some(Directory), "/out/name"),
            "Cannot replace existing directory with file: /out/name");
        for kind in [None, Some(File)] {
            assert_eq!(sftp_replace_type_mismatch(true, kind, "/out/name"),
                "Cannot replace existing file with directory: /out/name");
        }
    }

    #[test]
    fn conflict_dialog_presentation_matches_official_spec() {
        use SftpConflictExistingType::*;
        let folder_vs_folder = get_sftp_conflict_dialog_presentation(true, Some(Directory));
        assert_eq!(folder_vs_folder.title_key, "sftp.conflict.folderTitle");
        assert_eq!(folder_vs_folder.description_key, "sftp.conflict.folderDesc");
        assert!(!folder_vs_folder.show_file_metadata);
        assert!(folder_vs_folder.show_directory_replace_warning);
        assert_eq!(folder_vs_folder.merge_variant, SftpConflictButtonVariant::Default);
        assert_eq!(folder_vs_folder.replace_variant, SftpConflictButtonVariant::Outline);
        assert_eq!(
            preferred_conflict_action(true, Some(Directory)),
            SftpConflictPreferredAction::Merge
        );

        let file_vs_file = get_sftp_conflict_dialog_presentation(false, Some(File));
        assert_eq!(file_vs_file.title_key, "sftp.conflict.title");
        assert_eq!(file_vs_file.description_key, "sftp.conflict.desc");
        assert!(file_vs_file.show_file_metadata);
        assert!(!file_vs_file.show_directory_replace_warning);
        assert_eq!(file_vs_file.merge_variant, SftpConflictButtonVariant::Outline);
        assert_eq!(file_vs_file.replace_variant, SftpConflictButtonVariant::Default);
        assert_eq!(
            preferred_conflict_action(false, Some(File)),
            SftpConflictPreferredAction::Replace
        );

        let folder_vs_symlink = get_sftp_conflict_dialog_presentation(true, Some(Symlink));
        assert_eq!(folder_vs_symlink.description_key, "sftp.conflict.folderSymlinkDesc");
        assert!(!folder_vs_symlink.show_directory_replace_warning);
        assert_eq!(folder_vs_symlink.replace_variant, SftpConflictButtonVariant::Default);

        let folder_vs_file = get_sftp_conflict_dialog_presentation(true, Some(File));
        assert_eq!(folder_vs_file.description_key, "sftp.conflict.folderFileDesc");
        assert!(!folder_vs_file.show_directory_replace_warning);
        assert_eq!(folder_vs_file.merge_variant, SftpConflictButtonVariant::Outline);
        assert_eq!(
            preferred_conflict_action(true, Some(File)),
            SftpConflictPreferredAction::Duplicate
        );

        let folder_unknown = get_sftp_conflict_dialog_presentation(true, None);
        assert_eq!(folder_unknown.description_key, "sftp.conflict.folderUnknownDesc");
        assert!(!folder_unknown.show_directory_replace_warning);
        assert_eq!(
            preferred_conflict_action(true, None),
            SftpConflictPreferredAction::Duplicate
        );
    }

    // --- domain/sftpTransferCenter.test.ts ---
    #[test]
    fn transfer_center_counts_pausing_children_and_schedules_only_top_level_rows() {
        let mut center = SftpTransferCenter::new(4);
        let mut pausing = sample_task("pausing", TransferTaskStatus::Pausing, 1);
        pausing.parent_task_id = Some("running".into());
        let mut child = sample_task("child", TransferTaskStatus::Queued, 2);
        child.parent_task_id = Some("running".into());
        let mut root = sample_task("root", TransferTaskStatus::Queued, 4);
        root.parent_task_id = Some(String::new());
        center.add("a", vec![
            sample_task("running", TransferTaskStatus::Transferring, 0),
            pausing,
            child,
            sample_task("later", TransferTaskStatus::Queued, 3),
            root,
        ]);
        center.add("b", vec![sample_task("other", TransferTaskStatus::Queued, 5)]);
        center.prioritize("root");
        let ids: Vec<_> = center.take_runnable().into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["root", "other"]);
        assert!(center.take_runnable().is_empty());
        center.pause("pausing");
        assert_eq!(center.take_runnable()[0].id, "later");
        assert_eq!(center.get_task("child").unwrap().status, TransferTaskStatus::Queued);
    }

    #[test]
    fn transfer_center_zero_slots_leaves_queue_untouched() {
        let mut center = SftpTransferCenter::new(0);
        center.add("panel", vec![sample_task("waiting", TransferTaskStatus::Queued, 1)]);
        assert!(center.take_runnable().is_empty());
        assert_eq!(center.get_task("waiting").unwrap().status, TransferTaskStatus::Queued);
    }

    #[test]
    fn transfer_center_fair_queue_prioritize_pause_resume() {
        let mut center = SftpTransferCenter::new(2);
        center.add(
            "panel-a",
            vec![
                sample_task("a", TransferTaskStatus::Queued, 1),
                sample_task("b", TransferTaskStatus::Queued, 2),
            ],
        );
        center.add("panel-b", vec![sample_task("c", TransferTaskStatus::Queued, 3)]);

        let taken: Vec<String> = center.take_runnable().into_iter().map(|t| t.id).collect();
        assert_eq!(taken, vec!["a", "c"]);

        center.prioritize("b");
        center.complete("a", 100);
        let next: Vec<String> = center.take_runnable().into_iter().map(|t| t.id).collect();
        assert_eq!(next, vec!["b"]);

        center.update("b", |t| {
            t.transferred_bytes = 48;
            t.checkpoint_bytes = Some(48);
        });
        center.pause("b");
        assert_eq!(center.get_task("b").unwrap().status, TransferTaskStatus::Paused);
        assert_eq!(center.get_task("b").unwrap().checkpoint_bytes, Some(48));

        center.resume("b");
        assert_eq!(center.get_task("b").unwrap().status, TransferTaskStatus::Queued);
        assert_eq!(center.get_task("b").unwrap().checkpoint_bytes, Some(48));
    }

    #[test]
    fn restart_preserves_receipts_but_never_reuses_a_previous_stream() {
        for status in ["pending", "queued", "transferring", "pausing", "paused", "interrupted"] {
            for local in [serde_json::json!(false), serde_json::json!(true), serde_json::json!("false")] {
                let raw = serde_json::json!({"version":1, "tasks":[{
                    "id":"old", "fileName":"a", "sourcePath":"/in/a", "targetPath":"/out/a",
                    "status":status, "speed":23, "phase":"transferring", "lifecycleEpoch":7,
                    "reconnectRequired":false, "targetIsLocal":local, "totalBytes":100,
                    "transferredBytes":40, "checkpointBytes":40, "preflightStatSkipped":true,
                    "password":"not-persisted", "privateKey":"not-persisted"
                }]}).to_string();
                let tasks = deserialize_sftp_transfer_center(Some(&raw), true, None).tasks;
                let task = &tasks[0];
                assert_eq!(task.status, TransferTaskStatus::Interrupted, "{status}");
                assert_eq!(task.reconnect_required, Some(true));
                assert_eq!((task.speed, task.lifecycle_epoch, task.phase.as_ref()), (0, None, None));
                let saved = serialize_sftp_transfer_center(&tasks);
                assert!(!saved.contains("not-persisted"));
                let parsed: serde_json::Value = serde_json::from_str(&saved).unwrap();
                let row = &parsed["tasks"][0];
                assert_eq!(row.get("targetIsLocal"), local.is_boolean().then_some(&local));
                assert_eq!(row["checkpointBytes"], 40);
                assert_eq!(row["preflightStatSkipped"], true);
            }
        }
    }

    #[test]
    fn transfer_center_restart_recovery_strips_secrets_and_conflicts() {
        let raw = r#"{
            "version": 1,
            "tasks": [
                {
                    "id": "live-1",
                    "fileName": "a.bin",
                    "sourcePath": "/s/a.bin",
                    "targetPath": "/t/a.bin",
                    "status": "transferring",
                    "phase": "transferring",
                    "lifecycleEpoch": 9,
                    "reconnectRequired": false,
                    "password": "must-not-survive",
                    "privateKey": "must-not-survive"
                },
                {
                    "id": "packed-1",
                    "fileName": "pack.tar",
                    "sourcePath": "/s",
                    "targetPath": "/t",
                    "status": "transferring",
                    "controlKind": "packed-download"
                },
                {
                    "id": "cancelled-with-conflict",
                    "fileName": "css",
                    "sourcePath": "/s/css",
                    "targetPath": "/t/css",
                    "status": "cancelled",
                    "conflict": {
                        "transferId": "cancelled-with-conflict",
                        "fileName": "css",
                        "sourcePath": "/s/css",
                        "targetPath": "/t/css",
                        "isDirectory": true
                    }
                },
                {
                    "id": "comp-att",
                    "fileName": "dir",
                    "sourcePath": "/s/dir",
                    "targetPath": "/t/dir",
                    "status": "attention",
                    "controlKind": "compressed-upload"
                }
            ]
        }"#;

        let mut packed_notified = Vec::new();
        let restored = deserialize_sftp_transfer_center(
            Some(raw),
            true,
            Some(&mut |id: &str| packed_notified.push(id.to_string())),
        );
        assert_eq!(packed_notified, vec!["packed-1"]);

        let live = restored.tasks.iter().find(|t| t.id == "live-1").unwrap();
        assert_eq!(live.status, TransferTaskStatus::Interrupted);
        assert_eq!(live.reconnect_required, Some(true));
        assert_eq!(live.phase, None);
        assert_eq!(live.lifecycle_epoch, None);
        assert_eq!(live.speed, 0);

        let serialized = serialize_sftp_transfer_center(&restored.tasks);
        assert!(!serialized.contains("must-not-survive"));

        let packed = restored.tasks.iter().find(|t| t.id == "packed-1").unwrap();
        assert_eq!(packed.status, TransferTaskStatus::Cancelled);
        assert_eq!(packed.retryable, Some(false));
        assert_eq!(packed.resumable, Some(false));

        let cancelled = restored
            .tasks
            .iter()
            .find(|t| t.id == "cancelled-with-conflict")
            .unwrap();
        assert!(cancelled.conflict.is_none());

        let comp = restored.tasks.iter().find(|t| t.id == "comp-att").unwrap();
        assert_eq!(comp.reconnect_required, Some(true));
    }

    #[test]
    fn browse_session_tracks_worker_and_retryable_history_separately() {
        use TransferTaskStatus::*;
        let mut center = SftpTransferCenter::new(1);
        center.tasks.push(sample_task("other", Paused, 1));
        assert!(!center.keeps_browse_session("job", false));
        assert!(center.keeps_browse_session("job", true));
        for status in [Pending, Queued, Transferring, Pausing, Paused, Interrupted, Attention, Failed] {
            center.tasks.push(sample_task("job", status, 2));
            assert!(center.keeps_browse_session("job", false), "{status:?}");
            center.tasks.pop();
        }
        for status in [Completed, Cancelled] {
            center.tasks.push(sample_task("job", status, 2));
            assert!(!center.keeps_browse_session("job", false), "{status:?}");
            assert!(center.keeps_browse_session("job", true), "{status:?}");
            center.tasks.pop();
        }
    }

    #[test]
    fn transfer_center_validates_version_and_structure_before_restart() {
        let task = sample_task("live", TransferTaskStatus::Transferring, 1);
        let raw = serialize_sftp_transfer_center(&[task]);
        let mut data: Value = serde_json::from_str(&raw).unwrap();
        data["version"] = json!(1.0);
        let live = deserialize_sftp_transfer_center(Some(&data.to_string()), false, None);
        assert_eq!(live.tasks[0].status, TransferTaskStatus::Transferring);
        let restored = deserialize_sftp_transfer_center(Some(&data.to_string()), true, None);
        assert_eq!(restored.tasks[0].status, TransferTaskStatus::Interrupted);
        for invalid in [json!("1"), json!(2), Value::Null] {
            data["version"] = invalid;
            assert!(deserialize_sftp_transfer_center(Some(&data.to_string()), true, None).tasks.is_empty());
        }
        for bad in [None, Some("{"), Some(r#"{"version":1,"tasks":{}}"#)] {
            let fallback = deserialize_sftp_transfer_center(bad, true, None);
            assert_eq!(fallback.version, 1);
            assert!(fallback.tasks.is_empty());
        }
    }

    #[test]
    fn directory_entry_fields_are_validated_independently_across_restart() {
        let identity = "0f".repeat(32);
        for (index, digest, expected_index, valid_digest) in [
            (json!(0.0), identity.clone(), Some(0), true),
            (json!(9_007_199_254_740_991u64), "F".repeat(64), Some(9_007_199_254_740_991), false),
            (json!(9_007_199_254_740_992u64), identity.clone(), None, true),
            (json!(-1), "z".repeat(64), None, false),
            (json!(1.5), "a".repeat(63), None, false),
        ] {
            let raw = json!({"version":1,"tasks":[{
                "id":"child", "fileName":"file", "sourcePath":"/src", "targetPath":"/dst",
                "parentTaskId":"parent", "status":"completed", "directoryEntryIndex":index,
                "directoryEntryIdentity":digest, "warning":" \u{feff}", "password":"secret"
            }]}).to_string();
            let center = deserialize_sftp_transfer_center(Some(&raw), true, None);
            let saved: Value = serde_json::from_str(&serialize_sftp_transfer_center(&center.tasks)).unwrap();
            let row = &saved["tasks"][0];
            assert_eq!(row["id"], "child");
            assert_eq!(row["directoryEntryIndex"].as_u64(), expected_index);
            assert_eq!(row["directoryEntryIdentity"].as_str(), valid_digest.then_some(identity.as_str()));
            assert!(row.get("warning").is_none());
            assert!(row.get("password").is_none());
        }
    }

    #[test]
    fn pruning_failed_directory_forgets_checkpoint_when_children_are_evicted() {
        let mut parent = sample_task("parent", TransferTaskStatus::Failed, 500);
        parent.is_directory = true;
        parent.directory_checkpoint = Some(DirectoryCheckpoint {
            version: 2,
            covered: 220,
            completed: 1,
            manifest: "a".repeat(64),
        });
        let mut tasks = vec![parent];
        for i in 1..220 {
            let mut child = sample_task(&format!("child{i}"), TransferTaskStatus::Failed, i);
            child.parent_task_id = Some("parent".into());
            tasks.push(child);
        }
        let kept = prune_sftp_transfer_history(&tasks, 501);
        assert_eq!(kept.len(), SFTP_TRANSFER_HISTORY_MAX);
        let parent = kept.iter().find(|task| task.id == "parent").unwrap();
        assert_eq!(parent.directory_checkpoint, None);
    }

    #[test]
    fn transfer_history_pruning_keeps_unfinished_and_caps_200_and_30d() {
        let now: u64 = 1_785_000_000_000;
        let old = now - 31 * 24 * 60 * 60 * 1000;
        let recent = now - 1000;
        let mut tasks = vec![
            sample_task("paused", TransferTaskStatus::Paused, old),
            sample_task("old", TransferTaskStatus::Completed, old),
        ];
        for i in 0..205u64 {
            tasks.push(sample_task(&format!("done-{i}"), TransferTaskStatus::Completed, recent + i));
        }

        let pruned = prune_sftp_transfer_history(&tasks, now);
        assert!(pruned.iter().any(|t| t.id == "paused"));
        assert!(!pruned.iter().any(|t| t.id == "old"));
        assert_eq!(
            pruned
                .iter()
                .filter(|t| t.status == TransferTaskStatus::Completed)
                .count(),
            SFTP_TRANSFER_HISTORY_MAX
        );
    }

    #[test]
    fn transfer_resume_source_validation_covers_growth_shrink_mtime_and_unknown_size() {
        assert_eq!(
            validate_transfer_resume_source(
                Some(100),
                Some(50),
                Some(60),
                ResumeSourceStat { size: 100, last_modified: Some(50), size_known: true },
                false,
            ),
            None
        );
        assert!(validate_transfer_resume_source(
            Some(100),
            Some(50),
            Some(60),
            ResumeSourceStat { size: 90, last_modified: Some(50), size_known: true },
            false,
        )
        .unwrap()
        .contains("size changed"));
        assert!(validate_transfer_resume_source(
            Some(100),
            Some(50),
            Some(60),
            ResumeSourceStat { size: 40, last_modified: Some(50), size_known: true },
            false,
        )
        .unwrap()
        .contains("checkpoint"));
        assert_eq!(
            validate_transfer_resume_source(
                Some(100),
                Some(50),
                Some(60),
                ResumeSourceStat { size: 120, last_modified: Some(51), size_known: true },
                true,
            ),
            None
        );
        assert_eq!(
            validate_transfer_resume_source(
                Some(100),
                Some(50),
                Some(60),
                ResumeSourceStat { size: 0, last_modified: Some(50), size_known: false },
                false,
            ),
            None
        );
    }

    // --- domain/sftpTransferConflicts.test.ts ---
    #[test]
    fn active_path_conflict_covers_local_endpoints_interrupted_and_directory_trees() {
        let mut active_local = sample_task("dual-pane", TransferTaskStatus::Transferring, 1);
        active_local.target_path = "/Users/me/Desktop/sing-box".into();
        active_local.target_connection_id = "right-1710000000".into();
        active_local.target_host_id = None;
        active_local.target_host_label = Some("Local".into());

        let mut interrupted = sample_task("dead", TransferTaskStatus::Interrupted, 2);
        interrupted.target_path = "/Users/me/Desktop/other".into();
        interrupted.target_connection_id = "local".into();
        interrupted.target_host_id = None;

        let mut active_dir = sample_task("dir-parent", TransferTaskStatus::Pending, 3);
        active_dir.target_path = "/Users/me/Desktop/bundle".into();
        active_dir.target_connection_id = "local".into();
        active_dir.target_host_id = None;
        active_dir.is_directory = true;

        let tasks = vec![active_local, interrupted, active_dir];

        // Ephemeral local pane and "local" sentinel collide
        let hit = find_active_path_conflict(
            &tasks,
            &TransferDestinationRef {
                id: "save-as",
                target_path: "/Users/me/Desktop/sing-box",
                target_connection_id: "local",
                target_host_id: None,
                target_connection_key: None,
                target_host_label: Some("Local"),
                is_directory: false,
            },
        );
        assert_eq!(hit.map(|t| t.id.as_str()), Some("dual-pane"));

        // Interrupted does NOT reserve destination path
        let no_hit = find_active_path_conflict(
            &tasks,
            &TransferDestinationRef {
                id: "resume",
                target_path: "/Users/me/Desktop/other",
                target_connection_id: "local",
                target_host_id: None,
                target_connection_key: None,
                target_host_label: Some("Local"),
                is_directory: false,
            },
        );
        assert!(no_hit.is_none());

        // Active directory reserves descendants, NOT sibling prefixes
        let child_hit = find_active_path_conflict(
            &tasks,
            &TransferDestinationRef {
                id: "child",
                target_path: "/Users/me/Desktop/bundle/out.bin",
                target_connection_id: "local",
                target_host_id: None,
                target_connection_key: None,
                target_host_label: Some("Local"),
                is_directory: false,
            },
        );
        assert_eq!(child_hit.map(|t| t.id.as_str()), Some("dir-parent"));

        let sibling_ok = find_active_path_conflict(
            &tasks,
            &TransferDestinationRef {
                id: "sibling",
                target_path: "/Users/me/Desktop/bundle-old/out.bin",
                target_connection_id: "local",
                target_host_id: None,
                target_connection_key: None,
                target_host_label: Some("Local"),
                is_directory: false,
            },
        );
        assert!(sibling_ok.is_none());

        // Incoming directory overlapping active descendant conflicts
        let parent_hit = find_active_path_conflict(
            &tasks,
            &TransferDestinationRef {
                id: "incoming-dir",
                target_path: "/Users/me/Desktop",
                target_connection_id: "local",
                target_host_id: None,
                target_connection_key: None,
                target_host_label: Some("Local"),
                is_directory: true,
            },
        );
        assert_eq!(parent_hit.map(|t| t.id.as_str()), Some("dual-pane"));

        assert_eq!(
            path_conflict_message("app.tar", TransferTaskStatus::Paused),
            "Another transfer for \"app.tar\" is paused. Resume or cancel it first."
        );
        assert_eq!(
            path_conflict_message("app.tar", TransferTaskStatus::Transferring),
            "Another transfer for \"app.tar\" is already in progress."
        );
    }

    // --- domain/sftpDedicatedLogin.test.ts ---
    #[test]
    fn dedicated_login_network_device_single_channel_and_vendor_banners() {
        assert!(sftp_requires_dedicated_login(Some("network"), None));
        assert!(sftp_requires_dedicated_login(Some("network"), Some("OpenSSH_9.6")));
        assert!(sftp_requires_dedicated_login(
            Some("network"),
            Some("SSH-2.0-OpenSSH_for_Windows_9.5")
        ));

        for banner in ["-", "SSH-2.0--", "SSH-1.99--", "RGOS_SSH", "SSH-2.0-RGOS_SSH"] {
            assert!(
                sftp_requires_dedicated_login(Some("general"), Some(banner)),
                "vendor banner {banner:?} must require dedicated login"
            );
        }
        assert!(!remote_software_requires_single_channel(Some("-")));
        assert!(!remote_software_requires_single_channel(Some("SSH-2.0--")));

        for banner in [
            "SSH-2.0-Cisco-1.25",
            "SSH-2.0-H3C-Comware-7.1.064",
            "SSH-2.0-ROSSSH",
        ] {
            assert!(
                sftp_requires_dedicated_login(Some("general"), Some(banner)),
                "network vendor {banner:?} must require dedicated login"
            );
        }

        for banner in [
            "BHostSSH_7.0",
            "SSH-2.0-TERM-SSHD",
            "CLOUDBILITY-4.14",
            "SSH-2.0-CloudLinker",
            "SSH-2.0-russh_0.45",
        ] {
            assert!(
                remote_software_requires_single_channel(Some(banner)),
                "single-channel bastion {banner:?}"
            );
            assert!(
                sftp_requires_dedicated_login(Some("general"), Some(banner)),
                "bastion {banner:?} must require dedicated login"
            );
        }

        assert!(!sftp_requires_dedicated_login(Some("general"), None));
        assert!(!sftp_requires_dedicated_login(None, None));
        for banner in ["OpenSSH_9.6", "SSH-2.0-OpenSSH_9.6", "JumpServer", ""] {
            assert!(
                !sftp_requires_dedicated_login(Some("general"), Some(banner)),
                "ordinary banner {banner:?} must keep shared transport"
            );
        }
    }

    // --- domain/sftpTerminalPath.test.ts:158-188 ---
    #[test]
    fn terminal_path_rejects_all_12_control_bytes_and_unicode_separators_across_shells() {
        let payloads = [
            "/tmp/evil\nrm -rf /",
            "/tmp/evil\rrm -rf /",
            "/tmp/evil\r\nwhoami",
            "/tmp/evil\0file",
            "/tmp/evil\tfile",
            "/tmp/evil\x03file",
            "/tmp/evil\x1b[31mfile",
            "/tmp/evil\x7ffile",
            "/tmp/evil\u{0085}file",
            "/tmp/evil\u{009b}31mfile",
            "/tmp/evil\u{2028}file",
            "/tmp/evil\u{2029}file",
        ];
        let shells = [
            SftpTerminalShellKind::Posix,
            SftpTerminalShellKind::Fish,
            SftpTerminalShellKind::PowerShell,
            SftpTerminalShellKind::Cmd,
        ];
        for payload in payloads {
            assert!(
                has_unsafe_terminal_control_chars(payload),
                "expected unsafe control char in {payload:?}"
            );
            for shell in shells {
                assert_eq!(
                    quote_sftp_path_for_shell(payload, shell),
                    None,
                    "{shell:?} quote must reject {payload:?}"
                );
                assert_eq!(
                    format_sftp_path_for_terminal_insert(Some(payload), shell),
                    None,
                    "{shell:?} insert must reject {payload:?}"
                );
                assert_eq!(
                    format_sftp_cd_command(Some(payload), shell),
                    None,
                    "{shell:?} cd must reject {payload:?}"
                );
            }
        }
        for blank in [Some(""), Some("   "), None] {
            assert_eq!(
                format_sftp_path_for_terminal_insert(blank, SftpTerminalShellKind::Posix),
                None
            );
            assert_eq!(format_sftp_cd_command(blank, SftpTerminalShellKind::Posix), None);
        }
    }
}

#[test]
fn windows_deletion_groups_and_dialog_use_the_same_parent(){
    let paths=vec![r"C:\work\one.txt".to_string(),r"C:\work\two.txt".to_string()];
    let display=derive_delete_confirm_display(&paths,None);
    assert_eq!(display.delete_path.as_deref(),Some(r"C:\work"));
    assert_eq!(display.delete_list_items,vec!["one.txt","two.txt"]);
    let mut targets=paths;
    targets.push(r"\\server\share\three.txt".into());
    targets.push(r"/home/ops/name\part".into());
    assert_eq!(group_paths_by_parent(&targets),vec![
        (r"C:\work".into(),vec!["one.txt".into(),"two.txt".into()]),
        (r"\\server\share".into(),vec!["three.txt".into()]),
        ("/home/ops".into(),vec![r"name\part".into()]),
    ]);
}
