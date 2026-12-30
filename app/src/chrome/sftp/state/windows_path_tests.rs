use super::*;

#[test]
fn windows_path_bar_and_bookmarks_keep_share_roots_in_history() {
    use SftpAction::*;
    let mut state = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let tab = state.left.active_tab_mut().unwrap();
    tab.navigate_to("C:/work");
    tab.confirm_directory();
    state.apply(BeginEditPath(side));
    let edit = state.left.active_tab().unwrap().path_edit.unwrap();
    state.apply(CommitPathEdit {
        side,
        edit,
        value: "\u{feff} //server/share/logs  \u{feff}".into(),
    });
    assert_eq!(
        state.left.active_tab().unwrap().current_path,
        r"\\server\share\logs"
    );
    state.left.active_tab_mut().unwrap().confirm_directory();
    state.apply(NavigateUp(side));
    let tab = state.left.active_tab_mut().unwrap();
    assert_eq!(tab.current_path, r"\\server\share");
    assert!(!tab.can_go_up());
    tab.confirm_directory();
    assert!(!state
        .visible_rows(state.left.active_tab().unwrap())
        .iter()
        .any(|(e, _, _)| e.name == ".."));
    state.apply(NavigateBack(side));
    let tab = state.left.active_tab_mut().unwrap();
    assert_eq!(tab.current_path, r"\\server\share\logs");
    tab.confirm_directory();
    state.apply(NavigateForward(side));
    let tab = state.left.active_tab_mut().unwrap();
    assert_eq!(tab.current_path, r"\\server\share");
    tab.confirm_directory();
    state.apply(NavigateTo {
        side,
        path: "//server/share/child ".into(),
    });
    let tab = state.left.active_tab_mut().unwrap();
    assert_eq!(tab.current_path, r"\\server\share\child ");
    let bm = create_sftp_bookmark("m".into(), &tab.current_path, false);
    assert_eq!(bm.label, "child");
    assert_eq!(bm.path, tab.current_path);
}

#[test]
fn windows_selection_clipboard_and_mutations_keep_the_same_directory() {
    use SftpAction::*;
    let mut state = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let dir = r"C:\work";
    let path = r"C:\work\report.txt";
    let tab = state.left.active_tab_mut().unwrap();
    tab.navigate_to(dir);
    tab.confirm_directory();
    tab.view_mode = SftpViewMode::Tree;
    tab.path_input = "\u{feff} work \u{feff}".into();
    state.set_directory_entries(
        LOCAL_FS_KEY,
        "C:/work",
        vec![
            entry_file("report.txt", 4, 10, "now", 0o600, "test"),
            entry_dir("projects", 10, "now", 0o755, "test"),
        ],
    );
    assert_eq!(
        state.path_suggestions(state.left.active_tab().unwrap()),
        vec![(r"C:\work\projects".into(), true)]
    );
    state.apply(SelectTreePath {
        side,
        entry_path: path.into(),
        additive: false,
        range: false,
    });
    assert_eq!(state.selected_paths(side), vec![path]);
    state.apply(CopySelected(side));
    let entry = &state.clipboard.as_ref().unwrap().entries[0];
    assert_eq!(entry.name, "report.txt");
    assert_eq!(entry.full_path, path);
    state.apply(OpenRenameModal {
        side,
        name: path.into(),
    });
    assert!(
        matches!(&state.active_modal,Some(SftpModalState::Rename{directory,original_name,..}) if directory==dir&&original_name=="report.txt")
    );
    state.active_modal = None;
    state.apply(OpenDeleteConfirm {
        side,
        targets: vec![path.into()],
    });
    assert!(
        matches!(&state.active_modal,Some(SftpModalState::DeleteConfirm{targets,..}) if targets==&[path])
    );
    state.set_directory_entries(LOCAL_FS_KEY, dir, vec![]);
    assert!(state
        .left
        .active_tab()
        .unwrap()
        .selected_tree_paths
        .is_empty());
}

#[test]
fn windows_entry_mutations_cannot_leave_the_folder() {
    for name in [
        r"..\outside",
        r"C:\other",
        "file:stream",
        "CON.txt",
        "target.",
    ] {
        assert!(
            validate_name_in_directory("C:/work", name).is_err(),
            "{name}"
        );
    }
    assert!(validate_name_in_directory("/srv", r"valid\name").is_ok());
    assert!(validate_name_in_directory(r"\\server\share", "file.txt").is_ok());
    let mut state = SftpWorkspaceState::seeded_for_test();
    state
        .left
        .active_tab_mut()
        .unwrap()
        .navigate_to(r"\\server\share");
    state.apply(SftpAction::OpenDeleteConfirm {
        side: SftpPaneSide::Left,
        targets: vec![r"\\server\share".into()],
    });
    assert!(state.active_modal.is_none());
}

#[test]
fn windows_path_aliases_preserve_forward_history_and_live_filters() {
    use SftpAction::*;
    for (current, input, requested) in [
        (r"C:\Work", "c:/work/", r"c:\work"),
        (r"D:\Ä", "d:/ä", r"d:\ä"),
        (
            r"\\server\Share\Docs",
            "//SERVER/share/docs",
            r"\\SERVER\share\docs",
        ),
    ] {
        for success in [true, false] {
            let mut state = SftpWorkspaceState::seeded_for_test();
            let side = SftpPaneSide::Left;
            let tab = state.left.active_tab_mut().unwrap();
            tab.navigate_to(current);
            tab.confirm_directory();
            tab.navigate_to(r"C:\later");
            tab.confirm_directory();
            assert!(tab.go_back());
            tab.confirm_directory();
            tab.filter_query = "log".into();
            tab.selected_names.insert("report.log".into());
            let original = (tab.history.clone(), tab.history_index);
            state.apply(BeginEditPath(side));
            let edit = state.left.active_tab().unwrap().path_edit.unwrap();
            state.apply(CommitPathEdit {
                side,
                edit,
                value: input.into(),
            });
            let tab = state.left.active_tab_mut().unwrap();
            assert_eq!(tab.current_path, requested);
            assert_eq!(tab.filter_query, "log");
            assert!(tab.selected_names.is_empty());
            tab.filter_query = "typed".into();
            if success {
                tab.confirm_directory();
                assert_eq!(tab.current_path, requested);
                assert!(tab.selected_names.is_empty());
            } else {
                tab.restore_directory();
                assert_eq!(tab.current_path, current);
                assert!(tab.selected_names.contains("report.log"));
            }
            assert_eq!(tab.filter_query, "typed");
            assert_eq!((&tab.history, tab.history_index), (&original.0, original.1));
            assert!(tab.go_forward());
            tab.confirm_directory();
            assert_eq!(tab.current_path, r"C:\later");
            assert!(tab.filter_query.is_empty());
        }
    }
}

#[test]
fn posix_case_changes_branch_history_and_reset_filters() {
    for (current, next) in [
        ("/Work", "/work"),
        ("//server/share/Docs", "//server/share/docs"),
    ] {
        let mut state = SftpWorkspaceState::seeded_for_test();
        let tab = state.left.active_tab_mut().unwrap();
        tab.navigate_to(current);
        tab.confirm_directory();
        tab.navigate_to("/later");
        tab.confirm_directory();
        assert!(tab.go_back());
        tab.confirm_directory();
        tab.filter_query = "log".into();
        tab.navigate_to(next);
        assert!(tab.filter_query.is_empty());
        tab.filter_query = "typed".into();
        tab.restore_directory();
        assert_eq!(tab.filter_query, "log");
        assert!(tab.can_go_forward());
        tab.navigate_to(next);
        tab.confirm_directory();
        assert!(!tab.can_go_forward());
        assert!(tab.filter_query.is_empty());
    }
}

#[test]
fn reconnect_history_keeps_forward_on_alias_branches_on_fallback_and_resets_on_switch() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let tab = state.left.active_tab_mut().unwrap();
    tab.confirm_connection_directory("/home".into(), r"C:\Users", false);
    tab.navigate_to(r"C:\Users\alice");
    tab.confirm_directory();
    assert!(tab.go_back());
    tab.confirm_directory();
    tab.confirm_connection_directory("/home".into(), r"c:\users", true);
    assert_eq!(tab.history, [r"C:\Users", r"C:\Users\alice"]);
    assert!(tab.go_forward());
    tab.confirm_directory();
    tab.expanded_tree_paths.insert(r"C:\Users\alice\logs".into());
    tab.confirm_connection_directory("/home".into(), "/home", true);
    assert_eq!(tab.history, [r"C:\Users", r"C:\Users\alice", "/home"]);
    assert_eq!(tab.history_index, 2);
    assert!(tab.expanded_tree_paths.is_empty());
    tab.confirm_connection_directory("/other".into(), "/other", false);
    assert_eq!(tab.history, ["/other"]);
    assert!(!tab.can_go_back());
}

#[test]
fn history_drift_branches_from_the_confirmed_cursor_in_both_directions() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let tab = state.left.active_tab_mut().unwrap();
    tab.confirm_connection_directory("/home".into(), "/home", false);
    tab.navigate_to("/var");
    tab.confirm_directory();
    assert!(tab.go_back());
    tab.current_path = "/unexpected".into();
    tab.confirm_directory();
    assert_eq!(tab.history, ["/home", "/var", "/unexpected"]);
    assert!(tab.go_back());
    tab.confirm_directory();
    assert!(tab.go_forward());
    tab.current_path = "/other".into();
    tab.confirm_directory();
    assert_eq!(tab.history, ["/home", "/var", "/other"]);
    assert_eq!(tab.history_index, 2);
}

#[test]
fn history_keeps_the_last_fifty_visits_and_deduplicates_windows_aliases() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let tab = state.left.active_tab_mut().unwrap();
    tab.confirm_connection_directory("/".into(), "/dir-0", false);
    for index in 1..=75 {
        tab.navigate_to(&format!("/dir-{index}"));
        tab.confirm_directory();
    }
    let expected: Vec<_> = (26..=75).map(|index| format!("/dir-{index}")).collect();
    assert_eq!(tab.history, expected);
    assert_eq!(tab.history_index, 49);
    tab.confirm_connection_directory(r"C:\Users".into(), r"C:\Users", false);
    tab.navigate_to(r"c:\users");
    tab.confirm_directory();
    assert_eq!(tab.history, [r"C:\Users"]);
    assert!(!tab.can_go_back());
}

#[test]
fn refresh_only_inherits_a_step_for_the_matching_connection_and_target() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let tab = state.left.active_tab_mut().unwrap();
    tab.confirm_connection_directory(r"C:\Users".into(), r"C:\Users", false);
    tab.navigate_to(r"C:\Users\alice");
    tab.confirm_directory();
    assert!(tab.go_back());
    tab.loading = true;
    tab.current_path = r"c:\users".into();
    tab.begin_refresh();
    tab.confirm_directory();
    assert_eq!(tab.history_index, 0);
    assert!(tab.can_go_forward());

    assert!(tab.go_forward());
    tab.current_path = r"c:\users".into();
    tab.begin_refresh();
    tab.confirm_directory();
    assert_eq!(tab.history_index, 0);
    assert!(tab.can_go_forward());

    assert!(tab.go_forward());
    tab.clipboard_connection = uuid::Uuid::new_v4();
    tab.begin_refresh();
    assert_eq!(tab.toolbar_display_path(), r"C:\Users\alice");
    tab.restore_directory();
    assert_eq!(tab.current_path, r"C:\Users\alice");
    assert_eq!(tab.history, [r"C:\Users\alice"]);
    assert!(!tab.can_go_back());
    assert!(!tab.can_go_forward());
}
