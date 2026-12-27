use super::*;

fn file(name: &str) -> SftpFileEntry {
    entry_file(name, 35, 123, "--", 0o644, "ops")
}

#[test]
fn ties_preserve_backend_order_for_both_directions() {
    for field in [
        SftpSortField::Kind,
        SftpSortField::Modified,
        SftpSortField::Size,
        SftpSortField::Owner,
    ] {
        for order in [SftpSortOrder::Asc, SftpSortOrder::Desc] {
            let mut items = [file("z.É"), file("a.é"), file("b.É")];
            sort_entries(&mut items, field, order, true);
            assert_eq!(items.map(|e| e.name), ["z.É", "a.é", "b.É"]);
        }
    }
}

#[test]
fn filename_and_owner_use_locale_order_and_directory_links_stay_first() {
    for field in [SftpSortField::Name, SftpSortField::Owner] {
        let names = ["zulu", "éclair", "alpha", "Alpha", "_config"];
        let mut expected = names;
        expected.sort_by(|a, b| netcatty_domain::collation::compare(a, b));
        let mut entries: Vec<_> = names
            .into_iter()
            .map(|name| {
                let mut item = file(name);
                item.owner = name.to_owned();
                item
            })
            .collect();
        entries.push(entry_symlink("link", "dir", true, 123, "--", "ops"));
        sort_entries(&mut entries, field, SftpSortOrder::Asc, true);
        assert_eq!(entries[0].name, "link");
        assert_eq!(
            entries[1..]
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn select_all_uses_directory_order_for_list_actions_and_display_order_for_tree() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let tab = ws.left.active_tab_mut().unwrap();
    tab.show_hidden = false;
    tab.filter_query = " TXT ".into();
    tab.sort_field = SftpSortField::Name;
    tab.sort_order = SftpSortOrder::Asc;
    let key = tab.fs_key.clone();
    let dir = tab.current_path.clone();
    ws.set_directory_entries(
        &key,
        &dir,
        ["z.txt", "a.txt", "..", "b.md", ".c.txt"].map(file).to_vec(),
    );
    ws.apply(SftpAction::SelectAllVisible(side));
    let a = join_posix_path(&dir, "a.txt");
    let z = join_posix_path(&dir, "z.txt");
    assert_eq!(ws.action_paths(side), [z.clone(), a.clone()]);
    assert_eq!(ws.selected_paths(side), [a.clone(), z.clone()]);
    ws.apply(SftpAction::CopySelected(side));
    assert_eq!(ws.clipboard.as_ref().unwrap().entries[0].name, "z.txt");
    ws.left.active_tab_mut().unwrap().view_mode = SftpViewMode::Tree;
    ws.apply(SftpAction::SelectAllVisible(side));
    assert_eq!(ws.action_paths(side), [a, z]);
}

#[test]
fn empty_tree_select_all_preserves_peer_and_typing_does_not_seed_prefix() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    ws.apply(SftpAction::SelectAllVisible(SftpPaneSide::Right));
    let before = ws.action_paths(SftpPaneSide::Right);
    assert!(!before.is_empty());
    let tab = ws.left.active_tab_mut().unwrap();
    tab.view_mode = SftpViewMode::Tree;
    tab.filter_query = "no-match-in-this-directory".into();
    ws.apply(SftpAction::SelectAllVisible(side));
    ws.apply(SftpAction::Typeahead { side, key: 'x' });
    assert_eq!(ws.action_paths(SftpPaneSide::Right), before);
    ws.left.active_tab_mut().unwrap().filter_query.clear();
    ws.apply(SftpAction::Typeahead { side, key: 'c' });
    assert_eq!(ws.action_paths(side), ["/Users/ops/workspace/configs"]);
}

#[test]
fn select_all_arrow_starts_at_first_displayed_row_in_list_and_tree() {
    let side = SftpPaneSide::Left;
    for mode in [SftpViewMode::List, SftpViewMode::Tree] {
        for (delta, extend, expected) in [
            (1, false, vec!["b.txt"]),
            (1, true, vec!["a.txt", "b.txt"]),
            (-1, false, vec!["a.txt"]),
        ] {
            let mut ws = SftpWorkspaceState::seeded_for_test();
            let tab = ws.left.active_tab_mut().unwrap();
            tab.view_mode = mode;
            tab.sort_field = SftpSortField::Name;
            tab.sort_order = SftpSortOrder::Asc;
            tab.dismiss_selection();
            let key = tab.fs_key.clone();
            let dir = tab.current_path.clone();
            ws.set_directory_entries(&key, &dir,
                ["..", "c.txt", "a.txt", "b.txt", "d.txt"].map(file).to_vec());
            ws.apply(SftpAction::SelectAllVisible(side));
            assert_eq!(ws.action_paths(side).len(), 4);
            ws.apply(SftpAction::MoveSelection { side, delta, extend });
            let paths: Vec<_> = expected.iter().map(|name| join_posix_path(&dir, name)).collect();
            assert_eq!(ws.action_paths(side), paths);
        }
    }
}

#[test]
fn list_ctrl_click_keeps_the_keyboard_cursor_when_it_is_still_selected() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let tab = ws.left.active_tab_mut().unwrap();
    tab.sort_field = SftpSortField::Name;
    tab.sort_order = SftpSortOrder::Asc;
    tab.dismiss_selection();
    let key = tab.fs_key.clone();
    let dir = tab.current_path.clone();
    ws.set_directory_entries(&key, &dir, ["a", "b", "c", "d"].map(file).to_vec());
    for (name, additive) in [("a", false), ("d", true)] {
        ws.apply(SftpAction::ClickListRow { side, name: name.into(), additive, range: false });
    }
    ws.apply(SftpAction::MoveSelection { side, delta: 1, extend: false });
    assert_eq!(ws.action_paths(side), [join_posix_path(&dir, "b")]);
}

#[test]
fn list_shift_arrow_keeps_display_indices_after_select_all_and_resort() {
    let side = SftpPaneSide::Left;
    for (extend, expected) in [(false, vec!["d", "c"]), (true, vec!["e", "d", "c"])] {
        let mut ws = SftpWorkspaceState::seeded_for_test();
        let tab = ws.left.active_tab_mut().unwrap();
        tab.view_mode = SftpViewMode::List;
        tab.sort_field = SftpSortField::Name;
        tab.sort_order = SftpSortOrder::Asc;
        tab.dismiss_selection();
        let key = tab.fs_key.clone();
        let dir = tab.current_path.clone();
        ws.set_directory_entries(&key, &dir, ["..", "d", "e", "c", "a", "b"].map(file).to_vec());
        ws.apply(SftpAction::MoveSelection { side, delta: 1, extend: false });
        ws.apply(SftpAction::MoveSelection { side, delta: 1, extend });
        ws.apply(SftpAction::SelectAllVisible(side));
        ws.apply(SftpAction::SortBy { side, field: SftpSortField::Name });
        ws.apply(SftpAction::MoveSelection { side, delta: 1, extend: true });
        let paths: Vec<_> = expected.iter().map(|name| join_posix_path(&dir, name)).collect();
        assert_eq!(ws.selected_paths(side), paths);
        assert_eq!(ws.action_paths(side), paths);
    }
}

#[test]
fn tree_arrows_keep_display_indices_after_sort_and_resync_after_filter() {
    use SftpAction::*;
    let side = SftpPaneSide::Left;
    for (all, extend, filter, expected) in [
        (false, true, false, vec!["c.log", "b.log", "a"]),
        (false, false, false, vec!["a"]),
        (true, true, false, vec!["c.log", "b.log", "a"]),
        (false, true, true, vec!["c.log", "d.log"]),
    ] {
        let mut ws = SftpWorkspaceState::seeded_for_test();
        let tab = ws.left.active_tab_mut().unwrap();
        tab.view_mode = SftpViewMode::Tree;
        tab.sort_field = SftpSortField::Name;
        tab.sort_order = SftpSortOrder::Asc;
        tab.dismiss_selection();
        let key = tab.fs_key.clone();
        let dir = tab.current_path.clone();
        let directory = FilterDirectory::of(tab);
        let path = |name: &str| join_posix_path(&dir, name);
        ws.set_directory_entries(
            &key, &dir, ["..", "a", "b.log", "c.log", "d.log"].map(file).to_vec(),
        );
        ws.apply(SelectTreePath {
            side, entry_path: path("b.log"), additive: false, range: false,
        });
        if filter {
            ws.apply(MoveSelection { side, delta: 1, extend: true });
            ws.apply(ToggleFilter(side));
            ws.apply(SetFilter { side, directory, query: ".log".into() });
        } else {
            ws.apply(SelectTreePath {
                side, entry_path: path("c.log"), additive: false, range: true,
            });
            if all {
                ws.apply(SelectAllVisible(side));
            }
            ws.apply(SortBy { side, field: SftpSortField::Name });
        }
        ws.apply(MoveSelection { side, delta: 1, extend });
        let expected: Vec<_> = expected.into_iter().map(path).collect();
        assert_eq!(ws.selected_paths(side), expected);
        assert_eq!(ws.action_paths(side), expected);
    }
}

#[test]
fn select_all_and_copy_use_the_same_name_filter_as_the_rendered_rows() {
    let side = SftpPaneSide::Left;
    for mode in [SftpViewMode::List, SftpViewMode::Tree] {
        let mut ws = SftpWorkspaceState::seeded_for_test();
        let tab = ws.left.active_tab_mut().unwrap();
        tab.view_mode = mode;
        tab.show_hidden = false;
        let key = tab.fs_key.clone();
        let dir = tab.current_path.clone();
        ws.set_directory_entries(
            &key,
            &dir,
            ["..", "a.txt", "b.md", ".hidden.txt"].map(file).to_vec(),
        );
        for (term, expected) in [
            ("\u{feff} TXT \u{feff}", vec!["a.txt"]),
            ("\u{85}", vec![]),
            ("ops", vec![]), // owner only
        ] {
            ws.left.active_tab_mut().unwrap().filter_query = term.into();
            ws.apply(SftpAction::ClearSelection(side));
            let tab = ws.left.active_tab().unwrap();
            let rows = ws.visible_entries_for_tab(tab, &dir);
            assert_eq!(rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), expected);
            ws.apply(SftpAction::SelectAllVisible(side));
            let paths: Vec<_> = expected.iter().map(|name| join_posix_path(&dir, name)).collect();
            assert_eq!(ws.action_paths(side), paths);
            if !paths.is_empty() {
                ws.apply(SftpAction::CopySelected(side));
                let copied = &ws.clipboard.as_ref().unwrap().entries;
                assert_eq!(copied.len(), 1);
                assert_eq!(copied[0].name, "a.txt");
            }
        }
    }
}

#[test]
fn tree_select_all_includes_only_loaded_matching_descendants_and_their_ancestors() {
    let side = SftpPaneSide::Left;
    for state in ["ready", "collapsed", "loading", "error", "hidden", "unloaded"] {
        let mut ws = SftpWorkspaceState::seeded_for_test();
        let tab = ws.left.active_tab_mut().unwrap();
        tab.view_mode = SftpViewMode::Tree;
        tab.show_hidden = false;
        tab.filter_query = "README".into();
        tab.dismiss_selection();
        let key = tab.fs_key.clone();
        let dir = tab.current_path.clone();
        let src = join_posix_path(&dir, "src");
        let sub = join_posix_path(&src, "components");
        tab.expanded_tree_paths.insert(src.clone());
        if state != "collapsed" {
            tab.expanded_tree_paths.insert(sub.clone());
        }
        ws.set_directory_entries(&key, &dir, vec![entry_dir("src", 10, "now", 0o755, "ops")]);
        ws.set_directory_entries(&key, &src, vec![entry_dir("components", 10, "now", 0o755, "ops")]);
        if state != "unloaded" {
            let name = if state == "hidden" { ".readme.md" } else { "readme.md" };
            ws.set_directory_entries(&key, &sub, vec![file(name), file("index.ts")]);
        }
        ws.apply(SftpAction::SetTreePathState {
            side,
            dir_path: sub.clone(),
            loading: state == "loading",
            error: state == "error",
        });
        ws.apply(SftpAction::SelectAllVisible(side));
        if state == "ready" {
            let leaf = join_posix_path(&sub, "readme.md");
            assert_eq!(ws.action_paths(side), [src, sub, leaf]);
        } else {
            assert!(ws.action_paths(side).is_empty(), "{state}");
        }
    }
}

#[test]
fn typeahead_contextual_case_timeout_and_keyboard_range_in_both_views() {
    let side = SftpPaneSide::Left;
    for view in [SftpViewMode::List, SftpViewMode::Tree] {
        let mut ws = SftpWorkspaceState::seeded_for_test();
        let tab = ws.left.active_tab_mut().unwrap();
        tab.view_mode = view;
        tab.sort_field = SftpSortField::Size;
        tab.sort_order = SftpSortOrder::Asc;
        let key = tab.fs_key.clone();
        let dir = tab.current_path.clone();
        ws.set_directory_entries(&key, &dir, ["ΟΧ.txt", "ΟΣ-1.txt", "Ω.txt"].map(file).to_vec());
        let first = join_posix_path(&dir, "ΟΧ.txt");
        let second = join_posix_path(&dir, "ΟΣ-1.txt");
        let last = join_posix_path(&dir, "Ω.txt");
        ws.apply(SftpAction::Typeahead { side, key: 'Ο' });
        assert_eq!(ws.selected_paths(side), [first]);
        ws.apply(SftpAction::Typeahead { side, key: 'Σ' });
        assert_eq!(ws.selected_paths(side), [second.clone()]);
        ws.apply(SftpAction::MoveSelection { side, delta: 1, extend: true });
        assert_eq!(ws.selected_paths(side), [second.clone(), last.clone()]);
        ws.apply(SftpAction::MoveSelection { side, delta: -1, extend: true });
        assert_eq!(ws.selected_paths(side), [second]);
        ws.typeahead.as_mut().unwrap().1 -= std::time::Duration::from_millis(1001);
        ws.apply(SftpAction::Typeahead { side, key: 'Ω' });
        assert_eq!(ws.selected_paths(side), [last]);
    }
}

#[test]
fn filtered_tree_does_not_reselect_an_ancestor_when_a_match_returns() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let tab = ws.left.active_tab_mut().unwrap();
    tab.dismiss_selection();
    tab.view_mode = SftpViewMode::Tree;
    tab.filter_query = "match".into();
    let key = tab.fs_key.clone();
    let root = tab.current_path.clone();
    let branch = join_posix_path(&root, "docs");
    let keep = join_posix_path(&root, "match.txt");
    tab.expanded_tree_paths.insert(branch.clone());
    ws.set_directory_entries(&key, &root, vec![entry_dir("docs", 10, "now", 0o755, "ops"), file("match.txt")]);
    ws.set_directory_entries(&key, &branch, vec![file("match.md")]);
    ws.apply(SftpAction::SelectAllVisible(side));
    assert_eq!(ws.action_paths(side).len(), 3);
    let tab = ws.left.active_tab_mut().unwrap();
    tab.tree_last_click = Some(branch.clone());
    tab.keyboard_focus = Some(branch.clone());
    ws.set_directory_entries(&key, &branch, vec![file("other.md")]);
    ws.set_directory_entries(&key, &branch, vec![file("match.md")]);
    assert_eq!(ws.action_paths(side), [keep]);
    let tab = ws.left.active_tab().unwrap();
    assert!(tab.tree_last_click.is_none());
    assert!(tab.keyboard_focus.is_none());
}

#[test]
fn shortcuts_use_only_the_current_view_even_when_both_selections_are_populated() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let tab = ws.left.active_tab().unwrap();
    let key = tab.fs_key.clone();
    let dir = tab.current_path.clone();
    ws.set_directory_entries(&key, &dir, ["a", "b", "tree"].map(file).to_vec());

    let tab = ws.left.active_tab_mut().unwrap();
    tab.view_mode = SftpViewMode::List;
    tab.selected_names.extend(["b".to_owned(), "a".to_owned()]);
    tab.selected_tree_paths.insert(join_posix_path(&dir, "tree"));
    tab.filter_query = "a".into();
    assert_eq!(ws.selected_paths(side), [join_posix_path(&dir, "a")]);
    ws.apply(SftpAction::CopySelected(side));
    let names = |ws: &SftpWorkspaceState| ws.clipboard.as_ref().unwrap().entries.iter()
        .map(|entry| entry.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&ws), ["b", "a"]);

    let tab = ws.left.active_tab_mut().unwrap();
    tab.view_mode = SftpViewMode::Tree;
    tab.filter_query.clear();
    assert_eq!(get_selected_transfer_sources(tab, "b"), ["b"]);
    ws.apply(SftpAction::CutSelected(side));
    assert_eq!(names(&ws), ["tree"]);

    ws.left.active_tab_mut().unwrap().selected_tree_paths.clear();
    assert!(ws.shortcut_paths(side).is_empty());
    ws.apply(SftpAction::CopySelected(side));
    assert_eq!(names(&ws), ["tree"]);
    let count = ws.transfers.len();
    ws.apply(SftpAction::TransferSelectedToOpposite(side));
    assert_eq!(ws.transfers.len(), count);
    let tab = ws.left.active_tab_mut().unwrap();
    tab.selected_tree_paths.insert(join_posix_path(&dir, "tree"));
    tab.selected_names.clear();
    tab.view_mode = SftpViewMode::List;
    assert!(ws.shortcut_paths(side).is_empty());
}

#[test]
fn typeahead_empty_list_does_not_search_a_cached_tree_branch() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let tab = ws.left.active_tab_mut().unwrap();
    tab.dismiss_selection();
    tab.view_mode = SftpViewMode::Tree;
    let key = tab.fs_key.clone();
    let root = tab.current_path.clone();
    let branch = join_posix_path(&root, "docs");
    tab.expanded_tree_paths.insert(branch.clone());
    ws.set_directory_entries(&key, &root, vec![entry_dir("docs", 10, "now", 0o755, "ops")]);
    ws.set_directory_entries(&key, &branch, vec![file("hidden-tree-file.log")]);
    let tab = ws.left.active_tab_mut().unwrap();
    tab.filter_query = "hidden".into();
    tab.view_mode = SftpViewMode::List;
    ws.apply(SftpAction::Typeahead { side, key: 'h' });
    assert!(ws.selected_paths(side).is_empty());
    assert!(ws.typeahead.is_none());
    ws.left.active_tab_mut().unwrap().view_mode = SftpViewMode::Tree;
    ws.apply(SftpAction::Typeahead { side, key: 'h' });
    assert_eq!(ws.selected_paths(side), [join_posix_path(&branch, "hidden-tree-file.log")]);
}
