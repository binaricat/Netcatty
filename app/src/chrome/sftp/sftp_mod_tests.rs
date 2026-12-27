use super::*;

#[cfg(test)]
mod split_drag_tests {
    use super::compute_split_ratio_from_pointer;

    #[test]
    fn split_ratio_maps_and_clamps_pointer_drag_coordinates() {
        assert_eq!(compute_split_ratio_from_pointer(500.0, 0.0, 1000.0), Some(0.5));
        assert_eq!(compute_split_ratio_from_pointer(100.0, 0.0, 1000.0), Some(0.25));
        assert_eq!(compute_split_ratio_from_pointer(950.0, 0.0, 1000.0), Some(0.75));
        assert_eq!(compute_split_ratio_from_pointer(350.0, 100.0, 500.0), Some(0.5));
        assert_eq!(compute_split_ratio_from_pointer(10.0, 0.0, 0.0), None);
    }
}

#[cfg(test)]
mod tests {
    use super::state::*;
    use super::{global_center, transfer_center};

    fn parent_with_children() -> (SftpWorkspaceState, SftpTransferItem) {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let mut parent = state.transfers[0].clone();
        state.transfers.clear();
        parent.id = "parent".into();
        parent.details.parent_id = None;
        parent.status = SftpTransferStatus::Active;
        state.transfers.push(parent.clone());
        (state, parent)
    }

    fn child_of(parent: &SftpTransferItem, id: &str, start_time: u64, status: SftpTransferStatus) -> SftpTransferItem {
        let mut child = parent.clone();
        child.id = id.into();
        child.details.parent_id = Some(parent.id.clone());
        child.details.start_time = start_time;
        child.status = status;
        child
    }

    #[test]
    fn failed_folder_download_explains_only_parent_progress() {
        use super::parent_warning;
        let msg = crate::chrome::i18n::Messages::for_locale("zh-CN");
        let (_, mut row) = parent_with_children();
        row.direction = SftpTransferDirection::Download;
        row.details.is_directory = true;
        row.details.warning = None;
        row.status = SftpTransferStatus::Failed;
        row.transferred_bytes = 1;
        assert_eq!(parent_warning(&row, msg).as_deref(), Some("子项进度记录的是此前传输量，不代表当前文件已验证。"));
        let child = child_of(&row, "child", 1, SftpTransferStatus::Failed);
        assert_eq!(parent_warning(&child, msg), None);
        row.transferred_bytes = 0;
        assert_eq!(parent_warning(&row, msg), None);
        row.transferred_bytes = 1;
        row.details.is_directory = false;
        assert_eq!(parent_warning(&row, msg), None);
        row.details.is_directory = true;
        row.direction = SftpTransferDirection::Upload;
        assert_eq!(parent_warning(&row, msg), None);
        row.direction = SftpTransferDirection::Download;
        row.status = SftpTransferStatus::Completed;
        assert_eq!(parent_warning(&row, msg), None);
    }

    #[test]
    fn parent_file_progress_distinguishes_empty_unknown_and_inactive() {
        use super::file_progress_summary;
        let (_, mut row) = parent_with_children();
        row.transferred_bytes = 1280;
        row.total_bytes = 2560;
        row.speed_bytes_per_sec = 1280;
        assert_eq!(file_progress_summary(&row), "1.3 KB/s • 1.3 KB / 2.5 KB • 50%");
        row.total_bytes = 0;
        assert_eq!(file_progress_summary(&row), "1.3 KB/s • 1.3 KB");
        for status in [SftpTransferStatus::Paused, SftpTransferStatus::Interrupted] {
            row.status = status;
            assert_eq!(file_progress_summary(&row), "1.3 KB");
        }
        row.status = SftpTransferStatus::Active;
        row.speed_bytes_per_sec = 0;
        row.transferred_bytes = 0;
        assert_eq!(file_progress_summary(&row), "0 B");
        row.details.known_empty = true;
        assert_eq!(file_progress_summary(&row), "0 B / 0 B • 0%");
        row.total_bytes = 1 << 30;
        assert_eq!(file_progress_summary(&row), "0 B / 1.0 GB • 0%");
    }

    #[test]
    fn sidebar_queue_selects_both_directions_without_including_another_session_on_the_same_host() {
        let (mut state, mut row) = parent_with_children();
        let key = "host:alpha#sftp=abc#sidebar=one";
        row.details.target_host_id = Some("alpha".into());
        row.details.target_connection_id = Some(format!("{key}#drop=first"));
        row.source_label = "local".into();
        state.transfers[0] = row.clone();
        row.id = "another".into();
        row.details.target_connection_id = Some(format!("{key}more"));
        state.transfers.push(row.clone());
        row.id = "download".into();
        row.source_label = key.into();
        row.details.target_connection_id = Some("local".into());
        state.transfers.push(row.clone());
        state.transfers.push(child_of(&row, "child", 1, SftpTransferStatus::Active));
        let names: Vec<_> = state.sidebar_transfers(key).iter().map(|t| t.id.as_str()).collect();
        assert_eq!(names, ["parent", "download"]);
        assert!(state.sidebar_transfers("local").is_empty());
    }

    #[test]
    fn sidebar_queue_clears_older_completed_families_without_losing_other_sessions_or_resume_children() {
        let (mut state, mut row) = parent_with_children();
        let key = "host:alpha#sidebar=one";
        state.transfers.clear();
        row.details.target_connection_id = Some(key.into());
        for i in 0..7 {
            row.id = i.to_string();
            row.status = match i {
                0 => SftpTransferStatus::Failed,
                1 => SftpTransferStatus::Paused,
                2 => SftpTransferStatus::Cancelled,
                _ => SftpTransferStatus::Completed,
            };
            state.transfers.push(row.clone());
            state.transfers.push(child_of(&row, &format!("child-{i}"), 1, SftpTransferStatus::Completed));
        }
        row.id = "other".into();
        row.details.target_connection_id = Some("host:beta#sidebar=two".into());
        state.transfers.push(row);
        state.apply(SftpAction::ToggleTransferChildren("1".into()));
        super::queue_children::group(&state, &state.sidebar_transfers("host:beta#sidebar=two"));
        assert!(!state.transfer_children_expanded("1"));
        state.apply(SftpAction::ClearSidebarCompleted(key.into()));
        let remaining: Vec<_> = state.transfers.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(remaining, ["0", "child-0", "1", "child-1", "other"]);
    }

    #[test]
    fn queue_child_lists_default_expanded_remember_the_toggle_and_forget_it_without_children() {
        let (mut state, parent) = parent_with_children();
        state.transfers.push(child_of(&parent, "c1", 10, SftpTransferStatus::Active));
        state.transfers.push(child_of(&parent, "c2", 20, SftpTransferStatus::Completed));
        state.transfers.push(child_of(&parent, "c3", 30, SftpTransferStatus::Cancelled));
        super::queue_children::group(&state, &[&parent]);
        assert!(state.transfer_children_expanded("parent"));

        state.apply(SftpAction::ToggleTransferChildren("parent".into()));
        assert!(!state.transfer_children_expanded("parent"));
        assert_eq!(state.queue_active_count(), 1);
        super::queue_children::group(&state, &[&parent]);
        assert!(!state.transfer_children_expanded("parent"));

        state.transfers.retain(|t| t.details.parent_id.is_none());
        super::queue_children::group(&state, &[&parent]);
        assert!(state.collapsed_transfer_parents.borrow().is_empty());
        state.transfers.push(child_of(&parent, "c4", 40, SftpTransferStatus::Active));
        super::queue_children::group(&state, &[&parent]);
        assert!(state.transfer_children_expanded("parent"));

        state.transfers.retain(|t| t.details.parent_id.is_none());
        state.transfers.push(child_of(&parent, "c5", 50, SftpTransferStatus::Cancelled));
        super::queue_children::group(&state, &[&parent]);
        assert!(state.collapsed_transfer_parents.borrow().is_empty());
    }

    #[test]
    fn queue_children_group_by_parent_newest_first_and_skip_cancelled() {
        let (mut state, parent) = parent_with_children();
        state.transfers.push(child_of(&parent, "c1", 10, SftpTransferStatus::Active));
        state.transfers.push(child_of(&parent, "c2", 20, SftpTransferStatus::Completed));
        state.transfers.push(child_of(&parent, "c3", 30, SftpTransferStatus::Cancelled));
        let mut other = parent.clone();
        other.id = "other".into();
        state.transfers.push(other.clone());
        state.transfers.push(child_of(&other, "o1", 5, SftpTransferStatus::Paused));

        let children = super::queue_children::group(&state, &[&parent, &other]);
        let ids = |parent_id: &str| -> Vec<&str> {
            children.get(parent_id).unwrap().iter().map(|c| c.id.as_str()).collect()
        };
        assert_eq!(ids("parent"), vec!["c2", "c1"]);
        assert_eq!(ids("other"), vec!["o1"]);
        assert!(!children.contains_key("missing"));
    }

    #[test]
    fn queue_clear_keeps_failed_rows_and_unfinished_folder_history() {
        let (mut state, parent) = parent_with_children();
        let mut failed = parent.clone();
        failed.id = "failed".into();
        failed.status = SftpTransferStatus::Failed;
        let mut done = parent.clone();
        done.id = "done".into();
        done.status = SftpTransferStatus::Completed;
        state.transfers.extend([
            failed, done, child_of(&parent, "settled", 0, SftpTransferStatus::Completed),
        ]);
        assert_eq!(state.completed_transfer_ids(), ["done".to_string()].into_iter().collect());
        state.apply(SftpAction::ClearCompletedTransfers);
        assert_eq!(state.transfers.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["parent", "failed", "settled"]);
    }

    #[test]
    fn cancelled_stage_uses_only_the_current_attempt() {
        let (_, mut item) = parent_with_children();
        item.status = SftpTransferStatus::Cancelled;
        let first = "0123456789abcdef0123456789abcdef";
        let retry = "fedcba9876543210fedcba9876543210";
        for locale in ["en", "es", "ru", "zh-CN", "zh-TW"] {
            let msg = crate::chrome::i18n::Messages::for_locale(locale);
            for key in [super::UNKNOWN_EXTRACTION, super::UNPUBLISHED_STAGE] {
                for id in [first, retry] {
                    item.details.warning = Some(format!("{key}:{id}"));
                    let text = super::parent_warning(&item, msg).unwrap();
                    assert!(text.contains(&format!(".netcatty-compress-{id}.stage")));
                    assert_eq!(text.contains(first), id == first);
                }
                item.details.warning = Some(format!("{key}:../other"));
                assert!(super::parent_warning(&item, msg).is_none());
            }
        }
    }

    #[test]
    fn unknown_publication_warns_before_retry_with_the_same_attempt() {
        let (_, mut item) = parent_with_children();
        let id = "0123456789abcdef0123456789abcdef";
        item.details.warning = Some(format!("{}:{id}", super::PUBLICATION_UNKNOWN));
        for status in [SftpTransferStatus::Failed, SftpTransferStatus::Interrupted] {
            item.status = status;
            item.details.checkpoint_bytes = Some(42);
            assert!(!item.can_retry());
            for cmd in [global_center::Command::Resume, global_center::Command::Retry] {
                assert!(cmd.action(&item, false).is_none());
            }
            for (locale, expected) in [("en", "Publication outcome unknown"), ("zh-CN", "发布结果未知")] {
                let msg = crate::chrome::i18n::Messages::for_locale(locale);
                let text = super::parent_warning(&item, msg).unwrap();
                assert!(text.contains(expected) && text.contains(&format!(".netcatty-compress-{id}.stage")));
            }
        }
    }

    #[test]
    fn interrupted_extraction_names_only_the_recorded_attempt() {
        let (_, mut item) = parent_with_children();
        let msg = crate::chrome::i18n::Messages::for_locale("en");
        let id = "0123456789abcdef0123456789abcdef";
        item.details.warning = Some(format!("{}:{id}", super::INTERRUPTED_EXTRACTION));
        for status in [SftpTransferStatus::Failed, SftpTransferStatus::Interrupted] {
            item.status = status;
            assert!(super::parent_warning(&item, msg).unwrap().contains(&format!(".netcatty-compress-{id}.stage")));
        }
        item.status = SftpTransferStatus::Cancelled;
        assert!(super::parent_warning(&item, msg).is_none());
        item.status = SftpTransferStatus::Failed;
        item.details.warning = Some(format!("{}:../other", super::INTERRUPTED_EXTRACTION));
        assert!(super::parent_warning(&item, msg).is_none());
        item.status = SftpTransferStatus::Completed;
        item.details.warning = Some(format!("{}:{id}", super::RETAINED_STAGE));
        let text = super::parent_warning(&item, msg).unwrap();
        assert!(text.contains(&format!(".netcatty-compress-{id}.stage")));
        assert!(!text.contains("interrupted"));
    }

    #[test]
    fn queue_file_count_progress_hides_settled_children_but_keeps_warnings_and_history() {
        let (mut state, mut parent) = parent_with_children();
        parent.details.is_directory = true;
        parent.details.progress_mode = Some("files".into());
        let mut warning = child_of(&parent, "warning", 1, SftpTransferStatus::Completed);
        warning.details.warning = Some("cleanup".into());
        state.transfers.push(warning);
        state.transfers.push(child_of(&parent, "settled", 2, SftpTransferStatus::Completed));
        let groups = super::queue_children::group(&state, &[&parent]);
        let children = &groups["parent"];
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].id, "warning");
        assert_eq!(super::TransferChildrenState::new(children, false).cleanup_warnings, 1);
        assert_eq!(state.transfers.len(), 3);
    }

    #[test]
    fn child_name_column_width_clamps_to_the_electron_range() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        assert_eq!(state.transfer_child_name_width, 260.0);
        state.apply(SftpAction::SetTransferChildNameWidth(100.0));
        assert_eq!(state.transfer_child_name_width, 160.0);
        state.apply(SftpAction::SetTransferChildNameWidth(900.0));
        assert_eq!(state.transfer_child_name_width, 480.0);
        state.apply(SftpAction::SetTransferChildNameWidth(300.0));
        assert_eq!(state.transfer_child_name_width, 300.0);
        state.apply(SftpAction::SetTransferChildNameWidth(f32::NAN));
        assert_eq!(state.transfer_child_name_width, 300.0);
    }

    #[test]
    fn pausing_a_folder_pauses_children_and_survives_stale_progress() {
        use crate::runtime::sftp_runtime::LiveSftpController;
        use netcatty_transport::types::{TransferDirection, TransferProgress, TransferState};
        let mut state = SftpWorkspaceState::seeded_for_test();
        let parent_id = state.transfers[0].id.clone();
        state.transfers[0].details.confirm_pause = true;
        state.transfers[0].details.is_directory = true;
        let mut child = state.transfers[0].clone();
        child.id = "child-1".into();
        child.details.parent_id = Some(parent_id.clone());
        state.transfers.push(child);
        for row in state.transfers.iter_mut().filter(|row| {
            row.id == parent_id || row.details.parent_id.as_deref() == Some(&parent_id)
        }) {
            row.status = SftpTransferStatus::Active;
            row.speed_bytes_per_sec = 9;
        }
        state.apply(SftpAction::PauseTransfer(parent_id.clone()));
        let status = |state: &SftpWorkspaceState, id: &str| {
            state.transfers.iter().find(|row| row.id == id).unwrap().status
        };
        assert_eq!(status(&state, &parent_id), SftpTransferStatus::Pausing);
        assert_eq!(status(&state, "child-1"), SftpTransferStatus::Pausing);
        let stale = TransferProgress {
            transfer_id: parent_id.clone(),
            direction: TransferDirection::Upload,
            state: TransferState::Running,
            source_path: "/src".into(),
            dest_path: "/dst".into(),
            bytes_transferred: 10,
            total_bytes: Some(100),
            bytes_per_sec: 5,
            error: None,
            checkpoint: None,
        };
        LiveSftpController::apply_transfer_progress_to_workspace(
            &mut state,
            &stale,
            "src",
            "dst",
            TransferDetails { confirm_pause: true, is_directory: true, ..Default::default() },
        );
        assert_eq!(status(&state, &parent_id), SftpTransferStatus::Pausing);
        assert_eq!(
            state.transfers.iter().find(|row| row.id == parent_id).unwrap().speed_bytes_per_sec,
            0
        );
        let paused = TransferProgress { state: TransferState::Paused, ..stale };
        let confirm = |state: &mut SftpWorkspaceState| LiveSftpController::apply_transfer_progress_to_workspace(
            state, &paused, "src", "dst",
            TransferDetails { confirm_pause: true, is_directory: true, ..Default::default() },
        );
        confirm(&mut state);
        assert_eq!(status(&state, &parent_id), SftpTransferStatus::Paused);
        assert_eq!(status(&state, "child-1"), SftpTransferStatus::Paused);
        state.apply(SftpAction::ResumeTransfer(parent_id.clone()));
        confirm(&mut state);
        assert_eq!(status(&state, &parent_id), SftpTransferStatus::Queued);
        assert_eq!(status(&state, "child-1"), SftpTransferStatus::Queued);
    }

    #[test]
    fn paused_parent_survives_late_child_admission_and_running_ticks() {
        use crate::runtime::sftp_runtime::LiveSftpController;
        use netcatty_transport::types::{TransferDirection, TransferProgress, TransferState};
        let (mut state, parent) = parent_with_children();
        state.apply(SftpAction::PauseTransfer(parent.id.clone()));
        for phase in [TransferState::Queued, TransferState::Running, TransferState::Completed] {
            let progress = TransferProgress {
                transfer_id: "new-child".into(), direction: TransferDirection::Upload, state: phase,
                source_path: "/a".into(), dest_path: "/b".into(), bytes_transferred: 1,
                total_bytes: Some(2), bytes_per_sec: 10, error: None, checkpoint: None,
            };
            LiveSftpController::apply_transfer_progress_to_workspace(
                &mut state, &progress, "src", "dst",
                TransferDetails { parent_id: Some(parent.id.clone()), ..Default::default() },
            );
            let child = &state.transfers[0];
            assert_eq!(child.id, "new-child");
            if matches!(progress.state, TransferState::Completed) {
                assert_eq!(child.status, SftpTransferStatus::Completed);
            } else {
                assert_eq!(child.status, SftpTransferStatus::Paused);
                assert_eq!(child.speed_bytes_per_sec, 0);
            }
        }
    }

    #[test]
    fn completed_copy_path_requires_a_concrete_target() {
        let state = SftpWorkspaceState::seeded_for_test();
        let mut task = state.transfers[0].clone();
        task.status = SftpTransferStatus::Completed;
        task.target_path = "/tmp/result".into();
        assert!(task.can_copy_target_path());
        task.target_path = " (temp) ".into();
        assert!(!task.can_copy_target_path());
        task.target_path = "  ".into();
        assert!(!task.can_copy_target_path());
        task.target_path = "/tmp/result".into();
        task.status = SftpTransferStatus::Active;
        assert!(!task.can_copy_target_path());
    }

    #[test]
    fn default_workspace_starts_clean_without_fake_remote_fixtures() {
        let state = SftpWorkspaceState::default();
        assert_eq!(state.focused_side, SftpPaneSide::Left);
        assert!((state.split_ratio - 0.5).abs() < 1e-6);
        assert!(state.left.active_tab().is_some_and(|t| t.is_local));
        assert!(state.right.tabs.is_empty());
        assert!(state.transfers.is_empty());
        assert!(state.left.bookmarks.is_empty());
        assert!(state.right.bookmarks.is_empty());
    }

    #[test]
    fn default_seed_has_local_remote_cjk_symlinks_bookmarks_and_transfers() {
        let state = SftpWorkspaceState::seeded_for_test();
        assert_eq!(state.focused_side, SftpPaneSide::Left);
        assert!((state.split_ratio - 0.5).abs() < 1e-6);
        assert!(state.magnified_side.is_none());

        let left_tab = state.left.active_tab().expect("left tab");
        assert!(left_tab.is_local);
        let left_entries = state.visible_entries_for_tab(left_tab, &left_tab.current_path);
        assert!(left_entries.iter().any(|e| e.name == "部署说明.md"));
        assert!(left_entries
            .iter()
            .any(|e| e.kind == SftpEntryKind::Symlink));
        assert!(!state.left.bookmarks.is_empty());

        let right_tab = state.right.active_tab().expect("right tab");
        assert!(!right_tab.is_local);
        let right_entries = state.visible_entries_for_tab(right_tab, &right_tab.current_path);
        assert!(right_entries.iter().any(|e| e.name == "运维手册.txt"));
        assert!(right_entries
            .iter()
            .any(|e| e.kind == SftpEntryKind::Symlink));
        assert!(state.right.tabs.len() >= 2);
        assert!(state.transfers.len() >= 4);
    }

    #[test]
    fn sorting_keeps_directories_first_and_orders_all_columns() {
        let state = SftpWorkspaceState::seeded_for_test();
        let tab = state.left.active_tab().expect("left tab");
        let mut entries = state.raw_entries(&tab.fs_key, &tab.current_path).to_vec();

        sort_entries(&mut entries, SftpSortField::Name, SftpSortOrder::Asc, true);
        let first_file_idx = entries
            .iter()
            .position(|e| !e.is_navigable_dir())
            .expect("has files");
        assert!(entries[..first_file_idx]
            .iter()
            .all(|e| e.is_navigable_dir()));
        assert!(entries[first_file_idx..]
            .iter()
            .all(|e| !e.is_navigable_dir()));

        sort_entries(
            &mut entries,
            SftpSortField::Size,
            SftpSortOrder::Desc,
            false,
        );
        for pair in entries.windows(2) {
            assert!(pair[0].size >= pair[1].size);
        }

        sort_entries(
            &mut entries,
            SftpSortField::Permissions,
            SftpSortOrder::Asc,
            false,
        );
        for pair in entries.windows(2) {
            assert!(pair[0].mode <= pair[1].mode);
        }
    }

    #[test]
    fn nav_history_back_forward_up_home_and_truncate() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let start = state.left.active_tab().unwrap().current_path.clone();
        assert_eq!(start, "/Users/ops/workspace");
        assert!(!state.left.active_tab().unwrap().can_go_back());

        state.apply(SftpAction::NavigateTo {
            side: SftpPaneSide::Left,
            path: "/Users/ops/workspace/configs".into(),
        });
        assert_eq!(
            state.left.active_tab().unwrap().current_path,
            "/Users/ops/workspace/configs"
        );
        assert!(state.left.active_tab().unwrap().can_go_back());
        assert!(!state.left.active_tab().unwrap().can_go_forward());

        state.apply(SftpAction::NavigateBack(SftpPaneSide::Left));
        assert_eq!(
            state.left.active_tab().unwrap().current_path,
            "/Users/ops/workspace"
        );
        assert!(state.left.active_tab().unwrap().can_go_forward());

        state.apply(SftpAction::NavigateForward(SftpPaneSide::Left));
        assert_eq!(
            state.left.active_tab().unwrap().current_path,
            "/Users/ops/workspace/configs"
        );

        // Going back then navigating to a new branch truncates forward history.
        state.apply(SftpAction::NavigateBack(SftpPaneSide::Left));
        state.apply(SftpAction::NavigateTo {
            side: SftpPaneSide::Left,
            path: "/Users/ops/workspace/deploy".into(),
        });
        assert!(!state.left.active_tab().unwrap().can_go_forward());

        state.apply(SftpAction::NavigateUp(SftpPaneSide::Left));
        assert_eq!(
            state.left.active_tab().unwrap().current_path,
            "/Users/ops/workspace"
        );

        state.apply(SftpAction::NavigateTo {
            side: SftpPaneSide::Left,
            path: "/tmp".into(),
        });
        state.apply(SftpAction::NavigateHome(SftpPaneSide::Left));
        assert_eq!(
            state.left.active_tab().unwrap().current_path,
            "/Users/ops/workspace"
        );

        let crumbs = breadcrumb_segments("/srv/netcatty/etc");
        assert_eq!(
            crumbs,
            vec![
                ("/".into(), "/".into()),
                ("srv".into(), "/srv".into()),
                ("netcatty".into(), "/srv/netcatty".into()),
                ("etc".into(), "/srv/netcatty/etc".into()),
            ]
        );
    }

    #[test]
    fn chmod_octal_symbolic_math_and_modal_apply() {
        assert_eq!(chmod_mode_to_octal(0o755), "755");
        assert_eq!(chmod_mode_to_symbolic(0o755), "rwxr-xr-x");
        assert_eq!(chmod_mode_to_octal(0o600), "600");
        assert_eq!(chmod_mode_to_symbolic(0o600), "rw-------");
        assert_eq!(parse_permissions_to_mode("755"), Some(0o755));
        assert_eq!(parse_permissions_to_mode("0644"), Some(0o644));
        assert_eq!(parse_permissions_to_mode("-rwxr-xr-x"), Some(0o755));
        assert_eq!(parse_permissions_to_mode("rw-r-----"), Some(0o640));
        assert_eq!(parse_permissions_to_mode("invalid"), None);

        let toggled = toggle_chmod_bit(0o644, 0o100);
        assert_eq!(toggled, 0o744);
        assert_eq!(toggle_chmod_bit(toggled, 0o100), 0o644);

        let mut state = SftpWorkspaceState::seeded_for_test();
        state.apply(SftpAction::OpenChmodModal {
            side: SftpPaneSide::Right,
            name: "nginx.conf".into(),
        });
        state.apply(SftpAction::ToggleChmodBit(0o100)); // 644 -> 744
        state.apply(SftpAction::ApplyChmod);
        assert!(state.active_modal.is_some());

        let right_tab = state.right.active_tab().unwrap();
        let entry = state
            .raw_entries(&right_tab.fs_key, &right_tab.current_path)
            .iter()
            .find(|e| e.name == "nginx.conf")
            .expect("nginx.conf");
        assert_eq!(entry.mode, 0o644);
    }

    #[test]
    fn non_resumable_transfers_stay_cancellable_but_skip_batch_pause_and_resume() {
        use global_center::Command::{Cancel, CancelAll, Pause, Resume};
        use SftpTransferStatus::{Active, Attention, Failed, Interrupted, Paused, Pausing, Queued};
        let mut state = SftpWorkspaceState::seeded_for_test();
        let base = state.transfers.remove(0);
        state.transfers = [Queued, Active, Pausing, Paused, Interrupted, Attention, Failed]
            .into_iter()
            .enumerate()
            .map(|(index, status)| {
                let mut row = base.clone();
                row.id = format!("blocked-{index}");
                row.status = status;
                row.details.parent_id = None;
                row.details.unpublished = true;
                row.details.checkpoint_bytes = Some(123);
                row.details.pause_failure = (status == Pausing).then(|| "unavailable".to_owned());
                assert!(Pause.action(&row, false).is_none());
                assert_eq!(Cancel.action(&row, false).is_some(), status != Failed);
                if status == Pausing {
                    assert!(Resume.action(&row, false).is_none());
                }
                row
            })
            .collect();
        assert!(Pause.actions(&state, None).is_empty());
        assert!(Resume.actions(&state, None).is_empty());
        assert!(matches!(CancelAll.actions(&state, None).as_slice(),
            [SftpAction::CancelTransferGroup(actions)] if actions.len() == 6));
        for (id, status) in [("live", Active), ("parked", Paused)] {
            let mut row = base.clone();
            row.id = id.into();
            row.status = status;
            row.details.parent_id = None;
            state.transfers.push(row);
        }
        assert!(matches!(Pause.actions(&state, None).as_slice(),
            [SftpAction::PauseTransfer(id)] if id == "live"));
        assert!(matches!(Resume.actions(&state, None).as_slice(),
            [SftpAction::ResumeTransfer(id)] if id == "parked"));
    }

    #[test]
    fn resume_all_includes_pending_pauses_once_and_preserves_individual_controls() {
        use global_center::Command::Resume;
        use SftpTransferStatus::{Active, Paused, Pausing};
        let mut state = SftpWorkspaceState::seeded_for_test();
        let base = state.transfers.remove(0);
        state.transfers = [("pending", Pausing), ("child", Pausing), ("paused", Paused), ("live", Active)]
            .into_iter()
            .map(|(id, status)| {
                let mut row = base.clone();
                row.id = id.into();
                row.status = status;
                row.details.parent_id = (id == "child").then(|| "pending".into());
                row
            })
            .collect();
        assert!(Resume.actions(&state, Some("pending")).is_empty());
        assert!(Resume.action(&state.transfers[2], true).is_none());
        assert!(matches!(
            Resume.actions(&state, None).as_slice(),
            [SftpAction::ResumeTransfer(a), SftpAction::ResumeTransfer(b)] if a == "pending" && b == "paused"
        ));
    }

    #[test]
    fn transfer_state_transitions_pause_resume_cancel_retry_clear() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        assert_eq!(state.transfers[0].status, SftpTransferStatus::Active);

        state.apply(SftpAction::PauseTransfer("tx-1".into()));
        assert_eq!(state.transfers[0].status, SftpTransferStatus::Paused);
        assert_eq!(state.transfers[0].speed_bytes_per_sec, 0);

        state.apply(SftpAction::ResumeTransfer("tx-1".into()));
        assert_eq!(state.transfers[0].status, SftpTransferStatus::Queued);
        assert_eq!(state.transfers[0].speed_bytes_per_sec, 0);

        state.apply(SftpAction::CancelTransfer("tx-1".into()));
        assert_eq!(state.transfers[0].status, SftpTransferStatus::Cancelled);

        state.apply(SftpAction::RetryTransfer("tx-4".into()));
        let tx4 = state.transfers.iter().find(|t| t.id == "tx-4").unwrap();
        assert_eq!(tx4.status, SftpTransferStatus::Queued);
        assert_eq!(tx4.speed_bytes_per_sec, 0);
        assert!(tx4.error.is_none());

        state.apply(SftpAction::ClearCompletedTransfers);
        assert!(state.transfers.iter().all(|t| !t.status.is_clearable()));
    }

    #[test]
    fn retry_conflict_actions_address_only_the_matching_queue_row() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let conflict = |id: &str| SftpConflictItem {
            transfer_id: id.to_owned(),
            source_fs_key: "local".into(),
            target_fs_key: "remote".into(),
            target_side: SftpPaneSide::Right,
            target_dir: "/tmp".into(),
            file_name: "notes.txt".into(),
            source_path: "/tmp/source/notes.txt".into(),
            target_path: "/tmp/notes.txt".into(),
            is_directory: false,
            existing_type: Some(transfer_center::SftpConflictExistingType::File),
            apply_to_all_count: None,
            existing_size: 20,
            new_size: 10,
            existing_modified: String::new(),
            new_modified: String::new(),
        };
        let (first, first_choice) = async_channel::bounded(1);
        let (second, second_choice) = async_channel::bounded(1);
        let (modal, modal_choice) = async_channel::bounded(1);
        let row = state.transfers.iter_mut().find(|row| row.id == "tx-4").unwrap();
        row.transferred_bytes = 20;
        assert!(global_center::Command::Resume.action(row, false).is_none());
        row.details.checkpoint_bytes = Some(20);
        assert!(matches!(global_center::Command::Resume.action(row, false), Some(SftpAction::RetryTransfer(_))));
        state.request_transfer_conflict(conflict("tx-1"), first);
        state.request_transfer_conflict(conflict("tx-4"), second);
        state.request_transfer_conflict(conflict("new-task"), modal);

        let row_status = |state: &SftpWorkspaceState, id: &str| state.transfers.iter().find(|row| row.id == id).unwrap().status;
        assert_eq!(row_status(&state, "tx-1"), SftpTransferStatus::Attention);
        let Some(SftpModalState::Conflict { items, .. }) = state.visible_modal() else { panic!("retry should show a foreground conflict") };
        assert_eq!(items[0].transfer_id, "tx-1");
        assert!(global_center::Command::Retry.action(state.transfers.iter().find(|row| row.id == "tx-1").unwrap(), true).is_none());
        let duplicate = SftpAction::ResolveTransferConflict {
            id: "tx-4".into(),
            resolution: SftpConflictResolution::Rename,
            apply_to_all: false,
        };
        state.apply(duplicate.clone());
        state.apply(duplicate);
        assert_eq!(second_choice.try_recv().unwrap(), (SftpConflictResolution::Rename, false));
        assert!(second_choice.try_recv().is_err());
        assert!(first_choice.is_empty() && modal_choice.is_empty());
        state.apply(SftpAction::CloseModal);
        assert_eq!(first_choice.try_recv().unwrap(), (SftpConflictResolution::Skip, false));
        assert_eq!(row_status(&state, "tx-1"), SftpTransferStatus::Cancelled);
        assert!(state.inline_conflict("tx-1").is_none());
        let Some(SftpModalState::Conflict { items, .. }) = state.visible_modal() else { panic!("next conflict should remain available") };
        assert_eq!(items[0].transfer_id, "new-task");
        assert!(modal_choice.is_empty());
        state.apply(SftpAction::CloseModal);
        assert_eq!(modal_choice.try_recv().unwrap(), (SftpConflictResolution::Skip, false));
        assert!(state.visible_modal().is_none());
    }

    #[test]
    fn double_click_enters_dir_and_emits_open_editor_request_for_files() {
        let mut state = SftpWorkspaceState::seeded_for_test();

        // Double-click directory enters it without opening editor.
        let req_dir = state.apply(SftpAction::ActivateEntry {
            side: SftpPaneSide::Right,
            name: "etc".into(),
        });
        assert!(req_dir.is_none());
        assert_eq!(
            state.right.active_tab().unwrap().current_path,
            "/srv/netcatty/etc"
        );

        // Navigate back and double-click a file -> OpenEditorRequest.
        state.apply(SftpAction::NavigateBack(SftpPaneSide::Right));
        let req_file = state
            .apply(SftpAction::ActivateEntry {
                side: SftpPaneSide::Right,
                name: "nginx.conf".into(),
            })
            .expect("should emit OpenEditorRequest");
        assert_eq!(req_file.title, "nginx.conf");
        assert_eq!(req_file.path, "/srv/netcatty/nginx.conf");
        assert_eq!(req_file.host_label, "prod-eu-01");
        assert_eq!(req_file.fs_key, state.pane(SftpPaneSide::Right).active_tab().unwrap().fs_key);
    }

    #[test]
    fn conflict_archive_new_entry_and_magnify_flows() {
        let mut state = SftpWorkspaceState::seeded_for_test();

        // Magnify & split clamping
        state.apply(SftpAction::ToggleMagnify(SftpPaneSide::Right));
        assert_eq!(state.magnified_side, Some(SftpPaneSide::Right));
        state.apply(SftpAction::ToggleMagnify(SftpPaneSide::Right));
        assert!(state.magnified_side.is_none());
        state.apply(SftpAction::SetSplitRatio(0.95));
        assert!((state.split_ratio - SFTP_SPLIT_RATIO_MAX).abs() < 1e-6);

        // New file creation
        state.apply(SftpAction::OpenNewEntryModal {
            side: SftpPaneSide::Left,
            is_folder: false,
            tree_directory: None,
        });
        state.apply(SftpAction::SetEntryNameInput("smoke-test.toml".into()));
        state.apply(SftpAction::SubmitNewEntry);
        let left_tab = state.left.active_tab().unwrap();
        assert!(matches!(&state.active_modal, Some(SftpModalState::NewEntry { mutation, .. }) if mutation.busy));
        assert!(!state
            .raw_entries(&left_tab.fs_key, &left_tab.current_path)
            .iter()
            .any(|e| e.name == "smoke-test.toml"));

        state.apply(SftpAction::OpenArchiveCreateModal {
            side: SftpPaneSide::Right, names: vec!["README.md".into()],
        });
        state.apply(SftpAction::SetArchiveFormat(SftpArchiveFormat::Zip));
        state.apply(SftpAction::SubmitArchive);
        assert!(matches!(&state.active_modal,Some(SftpModalState::ArchiveCreate{archive_name,..}) if archive_name=="README.md.zip"));
        let tab=state.right.active_tab().unwrap();
        assert!(!state.raw_entries(&tab.fs_key,&tab.current_path).iter().any(|e|e.name=="README.md.zip"));

        // Conflict resolution with Apply All + Rename via real EnqueueConflict (no demo modal)
        state.apply(SftpAction::OpenNewEntryModal {
            side: SftpPaneSide::Right,
            is_folder: false,
            tree_directory: None,
        });
        state.apply(SftpAction::SetEntryNameInput("config.toml".into()));
        state.apply(SftpAction::SubmitNewEntry);
        let right_dir = state.right.active_tab().unwrap().current_path.clone();
        let right_fs = state.right.active_tab().unwrap().fs_key.clone();
        state.apply(SftpAction::EnqueueConflict(SftpConflictItem {
            transfer_id: "tx-conflict-real-1".into(),
            source_fs_key: LOCAL_FS_KEY.into(),
            target_fs_key: right_fs,
            target_side: SftpPaneSide::Right,
            target_dir: right_dir.clone(),
            file_name: "config.toml".into(),
            source_path: "/Users/ops/workspace/config.toml".into(),
            target_path: join_posix_path(&right_dir, "config.toml"),
            is_directory: false,
            existing_type: Some(super::transfer_center::SftpConflictExistingType::File),
            apply_to_all_count: Some(2),
            existing_size: 120,
            new_size: 240,
            existing_modified: "2026-12-05 10:00".into(),
            new_modified: "2026-12-05 10:30".into(),
        }));
        state.apply(SftpAction::ToggleConflictApplyAll);
        state.apply(SftpAction::ResolveConflict(SftpConflictResolution::Rename));
        assert!(state.active_modal.is_none());
        let renamed_tx = state
            .transfers
            .iter()
            .find(|t| t.id == "tx-conflict-real-1")
            .expect("queued renamed transfer");
        assert_eq!(renamed_tx.file_name, "config (copy).toml");
        assert_eq!(renamed_tx.status, SftpTransferStatus::Queued);
        assert_eq!(renamed_tx.speed_bytes_per_sec, 0);
    }

    #[test]
    fn delete_confirm_modal_requires_explicit_confirmation_and_supports_multi_select() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        state.apply(SftpAction::OpenDeleteConfirm {
            side: SftpPaneSide::Right,
            targets: vec!["nginx.conf".into(), "运维手册.txt".into()],
        });
        match &state.active_modal {
            Some(SftpModalState::DeleteConfirm { targets, is_deleting, .. }) => {
                assert_eq!(targets.len(), 2);
                assert!(!is_deleting);
            }
            other => panic!("expected DeleteConfirm modal, got {other:?}"),
        }
        // Files must still exist before ConfirmDelete
        let right_tab = state.right.active_tab().unwrap();
        assert!(state
            .raw_entries(&right_tab.fs_key, &right_tab.current_path)
            .iter()
            .any(|e| e.name == "nginx.conf"));

        // The transport owns deletion. Reading or closing the prompt while it is
        // running must not remove cached entries or accidentally dismiss it.
        state.apply(SftpAction::ConfirmDelete);
        state.apply(SftpAction::CloseModal);
        assert!(matches!(state.active_modal, Some(SftpModalState::DeleteConfirm { is_deleting: true, .. })));
        let tab = state.right.active_tab().unwrap();
        assert!(state.raw_entries(&tab.fs_key, &tab.current_path).iter().any(|e| e.name == "nginx.conf"));
        state.apply(SftpAction::SetDeleteProgress { is_deleting: false, error: Some("Permission denied".into()) });
        assert!(matches!(state.active_modal, Some(SftpModalState::DeleteConfirm { is_deleting: false, error: Some(_), .. })));
        state.apply(SftpAction::CloseModal);
        assert!(state.active_modal.is_none());
    }

    #[test]
    fn delete_through_parent_components_requires_a_displayed_real_entry() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let tab = state.right.active_tab().unwrap();
        let fs_key = tab.fs_key.clone();
        let rows = state.raw_entries(&fs_key, &tab.current_path).to_vec();
        let alias = "/a/jump/..";
        state.set_directory_entries(&fs_key, alias, rows);
        state.right.active_tab_mut().unwrap().current_path = alias.into();

        state.apply(SftpAction::OpenDeleteConfirm {
            side: SftpPaneSide::Right,
            targets: vec![
                format!("{alias}/nginx.conf"),
                format!("{alias}/unknown"),
                format!("{alias}/.."),
                "../nginx.conf".into(),
                "/unlisted/../nginx.conf".into(),
                ".".into(),
                "/".into(),
            ],
        });
        match &state.active_modal {
            Some(SftpModalState::DeleteConfirm { targets, .. }) => {
                assert_eq!(targets, &[format!("{alias}/nginx.conf")]);
            }
            other => panic!("expected the one real displayed target, got {other:?}"),
        }
    }

    #[test]
    fn editor_open_rejects_files_over_10mb_and_never_synthesizes_placeholder_content() {
        let mut state = SftpWorkspaceState::default();
        let home = state.left.active_tab().unwrap().current_path.clone();
        state.set_directory_entries(
            LOCAL_FS_KEY,
            &home,
            vec![
                SftpFileEntry {
                    name: "huge.log".into(),
                    kind: SftpEntryKind::File,
                    size: 10 * 1024 * 1024 + 1,
                    modified_ts: 1,
                    modified_label: "--".into(),
                    mode: 0o644,
                    owner: "me".into(),
                    group: "staff".into(),
                    symlink_target: None,
                    hidden: false,
                    symlink_is_dir: false,
                },
                SftpFileEntry {
                    name: "small.txt".into(),
                    kind: SftpEntryKind::File,
                    size: 128,
                    modified_ts: 1,
                    modified_label: "--".into(),
                    mode: 0o644,
                    owner: "me".into(),
                    group: "staff".into(),
                    symlink_target: None,
                    hidden: false,
                    symlink_is_dir: false,
                },
            ],
        );

        let rejected = state.apply(SftpAction::OpenEntryInEditor {
            side: SftpPaneSide::Left,
            name: "huge.log".into(),
        });
        assert!(rejected.is_none());
        assert!(state
            .status_banner
            .as_deref()
            .is_some_and(|m| m.contains("10 MB")));

        let accepted = state
            .apply(SftpAction::OpenEntryInEditor {
                side: SftpPaneSide::Left,
                name: "small.txt".into(),
            })
            .expect("small file allowed");
        assert_eq!(accepted.fs_key, LOCAL_FS_KEY);
        assert_eq!(accepted.path, join_posix_path(&home, "small.txt"));
        assert_eq!(accepted.size, 128);
    }

    #[test]
    fn conflict_type_mismatch_rejects_replace_and_apply_all_only_matches_same_type() {
        use super::transfer_center::SftpConflictExistingType;
        let mut state = SftpWorkspaceState::seeded_for_test();
        let right_dir = state.right.active_tab().unwrap().current_path.clone();
        let right_fs = state.right.active_tab().unwrap().fs_key.clone();

        state.apply(SftpAction::EnqueueConflict(SftpConflictItem {
            transfer_id: "c1".into(),
            source_fs_key: LOCAL_FS_KEY.into(),
            target_fs_key: right_fs.clone(),
            target_side: SftpPaneSide::Right,
            target_dir: right_dir.clone(),
            file_name: "a.txt".into(),
            source_path: "/src/a.txt".into(),
            target_path: join_posix_path(&right_dir, "a.txt"),
            is_directory: false,
            existing_type: Some(SftpConflictExistingType::File),
            apply_to_all_count: None,
            existing_size: 10,
            new_size: 20,
            existing_modified: "--".into(),
            new_modified: "--".into(),
        }));
        state.apply(SftpAction::EnqueueConflict(SftpConflictItem {
            transfer_id: "c2".into(),
            source_fs_key: LOCAL_FS_KEY.into(),
            target_fs_key: right_fs.clone(),
            target_side: SftpPaneSide::Right,
            target_dir: right_dir.clone(),
            file_name: "b.txt".into(),
            source_path: "/src/b.txt".into(),
            target_path: join_posix_path(&right_dir, "b.txt"),
            is_directory: false,
            existing_type: Some(SftpConflictExistingType::File),
            apply_to_all_count: None,
            existing_size: 10,
            new_size: 20,
            existing_modified: "--".into(),
            new_modified: "--".into(),
        }));
        state.apply(SftpAction::EnqueueConflict(SftpConflictItem {
            transfer_id: "c3".into(),
            source_fs_key: LOCAL_FS_KEY.into(),
            target_fs_key: right_fs,
            target_side: SftpPaneSide::Right,
            target_dir: right_dir.clone(),
            file_name: "folder".into(),
            source_path: "/src/folder".into(),
            target_path: join_posix_path(&right_dir, "folder"),
            is_directory: true,
            existing_type: Some(SftpConflictExistingType::File),
            apply_to_all_count: None,
            existing_size: 10,
            new_size: 0,
            existing_modified: "--".into(),
            new_modified: "--".into(),
        }));

        state.apply(SftpAction::ToggleConflictApplyAll);
        state.apply(SftpAction::ResolveConflict(SftpConflictResolution::Overwrite));

        // c1 & c2 (file:file) resolved, c3 (directory:file) stays open!
        match &state.active_modal {
            Some(SftpModalState::Conflict { items, .. }) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].transfer_id, "c3");
            }
            other => panic!("expected remaining mismatched conflict c3, got {other:?}"),
        }

        // Stop clears remaining conflict cleanly
        state.apply(SftpAction::ResolveConflict(SftpConflictResolution::Stop));
        assert!(state.active_modal.is_none());
    }

    #[test]
    fn prioritize_transfer_and_active_path_conflict_honor_endpoint_identity() {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let right_tab = state.right.active_tab().unwrap().clone();
        let left_tab = state.left.active_tab().unwrap().clone();
        let file_name = "README.md";
        assert!(state.visible_entries_for_tab(&left_tab, &left_tab.current_path)
            .iter().any(|entry| entry.name == file_name));
        // Add an active transfer writing to right_tab's target path with explicit connection key
        state.transfers.push(SftpTransferItem {
            id: "active-tx-1".into(),
            file_name: file_name.into(),
            source_path: join_posix_path(&left_tab.current_path, file_name),
            target_path: join_posix_path(&right_tab.current_path, file_name),
            source_label: left_tab.label.clone(),
            target_label: right_tab.label.clone(),
            direction: SftpTransferDirection::Upload,
            status: SftpTransferStatus::Active,
            total_bytes: 100,
            transferred_bytes: 20,
            speed_bytes_per_sec: 10,
            details: super::state::TransferDetails {
                target_host_id: right_tab.host_id.clone(),
                target_connection_id: Some(right_tab.fs_key.clone()),
                target_connection_key: Some(right_tab.fs_key.clone()),
                ..Default::default()
            },
            error: None,
        });
        // Prioritizing bumps priority monotonically
        state.apply(SftpAction::PrioritizeTransfer("active-tx-1".into()));
        let p1 = state
            .transfers
            .iter()
            .find(|t| t.id == "active-tx-1")
            .unwrap()
            .details
            .priority;
        assert!(p1 > 0);
        state.apply(SftpAction::PrioritizeTransfer("active-tx-1".into()));
        let p2 = state
            .transfers
            .iter()
            .find(|t| t.id == "active-tx-1")
            .unwrap()
            .details
            .priority;
        assert!(p2 > p1);

        // Enqueuing a second transfer to the same active destination blocks with path conflict message
        state.status_banner = None;
        state.apply(SftpAction::TransferEntryToOpposite {
            side: SftpPaneSide::Left,
            name: file_name.into(),
        });
        assert!(
            state
                .status_banner
                .as_deref()
                .is_some_and(|m| m.contains("already in progress")),
            "expected active path conflict banner, got {:?}",
            state.status_banner
        );

        // The same path on another saved endpoint must leave this transfer available.
        let task = state.transfers.iter_mut().find(|t| t.id == "active-tx-1").unwrap();
        task.details.target_connection_key = Some("other-endpoint".into());
        state.status_banner = None;
        state.transfer_queue_collapsed = true;
        state.apply(SftpAction::TransferEntryToOpposite {
            side: SftpPaneSide::Left,
            name: file_name.into(),
        });
        assert!(state.status_banner.is_none());
        assert!(!state.transfer_queue_collapsed);
    }

    #[::core::prelude::v1::test]
    fn sidebar_queue_reveal_target_resolves_local_and_remote_sidebar_aliases() {
        use super::state::QueueTarget;
        let mut ws = SftpWorkspaceState::seeded_for_test();
        let mut tab = ws.right.tabs[0].clone();
        tab.id = "sb-1".into();
        tab.is_local = false;
        tab.host_id = Some("h1".into());
        tab.fs_key = "host:h1#sidebar=tab-a".into();
        tab.connection_status = ConnectionStatus::Connected;
        ws.sidebar.tabs = vec![tab];
        ws.sidebar.active_tab_id = "sb-1".into();

        // Non-completed upload is not revealable yet; completed upload targeting
        // `#sidebar=tab-b#drop=7` on same host resolves to active Sidebar tab.
        let mut upload = ws.transfers.remove(0);
        upload.status = SftpTransferStatus::Active;
        upload.direction = SftpTransferDirection::Upload;
        upload.target_path = "/var/www/app.js".into();
        upload.details.parent_id = None;
        upload.details.target_host_id = Some("h1".into());
        upload.details.target_connection_id = Some("host:h1#sidebar=tab-b#drop=7".into());
        assert_eq!(ws.queue_target(&upload, true), None);

        upload.status = SftpTransferStatus::Completed;
        assert_eq!(
            ws.queue_target(&upload, true),
            Some(QueueTarget::Connected(SftpPaneSide::Sidebar, "sb-1".into()))
        );

        // Local download resolves to QueueTarget::Local.
        let mut download = upload.clone();
        download.direction = SftpTransferDirection::Download;
        download.target_path = "/tmp/app.js".into();
        download.details.target_host_id = None;
        download.details.target_connection_id = Some(LOCAL_FS_KEY.into());
        assert_eq!(ws.queue_target(&download, true), Some(QueueTarget::Local));
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod window_state_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn sftp_split_bounds_follow_each_window_and_release_on_close() {
        let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
            test_scheduler::TestSchedulerConfig::with_seed(0),
        ));
        let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
        let mut peer_app = app.clone();
        let first = app.add_empty_window();
        let second = peer_app.add_empty_window();
        let capture = |w: &mut Window, cx: &mut App, width: f32| {
            let owner = w.window_handle().window_id();
            let bounds = sftp_split_bounds(owner, cx);
            bounds.set(Bounds::new(point(px(0.), px(0.)), size(px(width), px(400.))));
            owner
        };
        let a = first.update(|w, cx| capture(w, cx, 800.));
        let b = second.update(|w, cx| capture(w, cx, 1200.));
        first.update(|_, cx| {
            assert_eq!(sftp_split_bounds(a, cx).get().size.width, px(800.));
            assert_eq!(sftp_split_bounds(b, cx).get().size.width, px(1200.));
        });
        first.update(|w, _| w.remove_window());
        second.run_until_parked();
        second.update(|_, cx| {
            assert!(WindowState::<SftpSplitBounds>::get(a, cx).is_none());
            assert_eq!(sftp_split_bounds(b, cx).get().size.width, px(1200.));
        });
        peer_app.quit();
    }
}
