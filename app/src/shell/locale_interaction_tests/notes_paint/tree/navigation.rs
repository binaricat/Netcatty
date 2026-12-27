use super::*;
use crate::chrome::vault::notes::{NoteDeleteTarget, NotesAction, NotesState};

#[::core::prelude::v1::test]
fn ai_note_artifact_falls_back_to_vault_and_keeps_terminal_return_tool() {
    let (_dir, app, shell, mut ui) = tree_fixture();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.vault_nav_section = VaultNavSection::Hosts;
        s.handle_side_panel_action(SidePanelAction::NotesSelect("c".into()), w, cx);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        assert_eq!(s.vault_nav_section, VaultNavSection::Notes);
        assert_eq!(s.vault_subpages.notes.selected_note_id, "c");
        assert!(!s.side_panel_state.notes.open_by_tab.contains_key(VAULT_TAB_ID));

        s.tabs.push(WorkTabItem {
            id: "notes-terminal".into(),
            title: "Test".into(),
            kind: WorkTabKind::Local,
            distro: None,
            host_id: None,
            address: None,
            status: SessionStatus::Connecting,
        });
        s.set_active_tab_id("notes-terminal".into());
        s.side_panel_state.open_tool(SidePanelTool::AiCatty);
        let previous = s.side_panel_state.focused_domain_tool().unwrap();
        for id in ["a", "b", "b"] {
            s.handle_side_panel_action(SidePanelAction::NotesSelect(id.into()), w, cx);
            let panel = &s.side_panel_state;
            assert_eq!(panel.focused_tool(), Some(SidePanelTool::Notes));
            assert_eq!(panel.notes.open_by_tab["notes-terminal"], id);
            assert_eq!(panel.notes.return_by_tab["notes-terminal"], previous);
        }
        s.handle_sidebar_notes_action(NotesAction::SidebarBack, w, cx);
        assert!(!s.side_panel_state.notes.open_by_tab.contains_key("notes-terminal"));
        assert_eq!(s.side_panel_state.focused_tool(), Some(SidePanelTool::Notes));
        s.side_panel_state.prune_tabs(&Default::default());
        assert!(s.side_panel_state.notes.return_by_tab.is_empty());
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn repeated_external_note_requests_reveal_the_selection_after_collapse() {
    let (_dir, app, shell, mut ui) = tree_fixture();
    for _ in 0..2 {
        click(&mut ui, "notes-collapse-all");
        assert!(ui.debug_bounds("note-item-c").is_none());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(SidePanelAction::OpenVaultNote("c".into()), w, cx);
                assert_eq!(s.vault_subpages.notes.selected_note_id, "c");
                assert!(s.vault_subpages.notes.selected_group.is_none());
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("note-item-c").is_some());
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn deleting_selected_note_reveals_only_the_fallback_ancestors() {
    let mut notes = NotesState::default();
    notes.apply(NotesAction::CreateNoteInGroup("Ops/Prod".into()));
    let fallback = notes.selected_note_id.clone();
    notes.apply(NotesAction::CreateNoteInGroup("Other".into()));
    let deleted = notes.selected_note_id.clone();
    notes.apply(NotesAction::CollapseAllGroups);
    notes.apply(NotesAction::RequestDelete(NoteDeleteTarget::Note(deleted)));
    notes.apply(NotesAction::ConfirmDelete);
    assert_eq!(notes.selected_note_id, fallback);
    assert!(notes.expanded_groups.contains("Ops"));
    assert!(notes.expanded_groups.contains("Ops/Prod"));
    assert!(!notes.expanded_groups.contains("Other"));
}

#[::core::prelude::v1::test]
fn deleting_selected_folder_routes_next_note_to_the_visible_fallback() {
    let mut notes = NotesState::default();
    notes.apply(NotesAction::CreateNoteInGroup("Ops/Prod".into()));
    let fallback = notes.selected_note_id.clone();
    notes.apply(NotesAction::CreateNoteInGroup("Other/Child".into()));
    notes.apply(NotesAction::SelectGroup("Other/Child".into()));
    notes.apply(NotesAction::CollapseAllGroups);
    notes.apply(NotesAction::RequestDelete(NoteDeleteTarget::Group("Other".into())));
    notes.apply(NotesAction::ConfirmDelete);
    assert!(notes.selected_group.is_none());
    assert_eq!(notes.selected_note_id, fallback);
    assert!(notes.expanded_groups.contains("Ops/Prod"));
    assert!(notes.notes[1].group.is_empty());
    notes.apply(NotesAction::CreateNote);
    assert_eq!(notes.notes.last().unwrap().group, "Ops/Prod");
}

#[::core::prelude::v1::test]
fn deletion_refresh_preserves_other_folder_and_repairs_missing_fallback() {
    let mut notes = NotesState::default();
    notes.apply(NotesAction::CreateNoteInGroup("Ops".into()));
    notes.apply(NotesAction::CreateNoteInGroup("Other".into()));
    notes.apply(NotesAction::SelectGroup("Ops".into()));
    notes.apply(NotesAction::RequestDelete(NoteDeleteTarget::Group("Other".into())));
    notes.apply(NotesAction::ConfirmDelete);
    assert_eq!(notes.selected_group.as_deref(), Some("Ops"));
    assert!(notes.selected_note_id.is_empty());

    notes.apply(NotesAction::SelectNote(notes.notes[0].id.clone()));
    notes.notes.remove(0);
    notes.validate_selection_after_delete();
    assert_eq!(notes.selected_note_id, notes.notes[0].id);
    notes.notes.clear();
    notes.validate_selection_after_delete();
    assert!(notes.selected_note_id.is_empty());
}

#[::core::prelude::v1::test]
fn notes_tree_long_titles_and_folder_names_have_native_hover_details() {
    let (_dir, app, shell, mut ui) = tree_fixture();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let notes = &mut s.vault_subpages.notes;
            notes.notes.iter_mut().find(|note| note.id == "a").unwrap().title =
                "Security Audit Report 完整版 ".repeat(6);
            cx.notify();
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    for (row_id, trigger, label_id) in [
        ("note-item-a", "note-row-menu-a", "note-item-a-label"),
        ("note-group-Systems", "notes-group-more-Systems", "note-group-Systems-label"),
    ] {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let row = ui.debug_bounds(row_id).unwrap();
        assert_eq!(ui.debug_bounds(trigger).unwrap().size.width, px(24.));
        let label = ui.debug_bounds(label_id).unwrap().center();
        assert!(row.contains(&label), "{row:?} {label:?}");
        ui.simulate_mouse_move(label, None, Default::default());
        for _ in 0..12 {
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(60));
            ui.run_until_parked();
            if ui.debug_bounds("notes-tree-title-tip").is_some() {
                break;
            }
        }
        ui.update(|w, cx| w.render_frame(cx));
        let tip = ui.debug_bounds("notes-tree-title-tip").unwrap_or_else(|| panic!("{row_id} {row:?} {label:?}"));
        assert!(tip.size.width <= px(360.));
        if row_id == "note-item-a" {
            assert!(tip.size.height > px(30.), "the full title must wrap");
        }
        ui.simulate_mouse_move(point(px(1.), px(1.)), None, Default::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("notes-tree-title-tip").is_none());
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_source_formatting_keeps_the_scrolled_selection_and_undo_span() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-toggle-preview");
    click(&mut ui, "note-mode-opt-Source Mode");
    click(&mut ui, "note-source-canvas");
    let source = ui.update(|w, cx| {
        let notes = &shell.read(cx).vault_subpages.notes;
        crate::chrome::vault::notes::note_source_editor_entity(
            w.window_handle().window_id(), &notes.selected_note_id, notes.editor_rev, cx,
        ).unwrap()
    });
    let prefix = "line\n".repeat(80);
    let suffix = "\nmore".repeat(80);
    let text = format!("{prefix}中文{suffix}");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    ui.simulate_input(&text);
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        source.update(cx, |ed, cx| {
            ed.set_selected_range(prefix.len()..prefix.len() + "中文".len(), cx);
            ed.set_scroll_y_f64(-1800., cx);
        });
        w.render_frame(cx);
    });
    let before = ui.read(|cx| source.read(cx).scroll_y_f64());
    assert!(before < -1000.);
    click(&mut ui, "note-fmt-bold");
    ui.read(|cx| {
        let ed = source.read(cx);
        assert_eq!(ed.value().to_string(), format!("{prefix}**中文**{suffix}"));
        assert_eq!(&ed.value()[ed.selected_range()], "中文");
        assert!((ed.scroll_y_f64() - before).abs() < 1., "{}", ed.scroll_y_f64());
    });
    ui.simulate_keystrokes("ctrl-z");
    ui.read(|cx| {
        let ed = source.read(cx);
        assert_eq!(ed.value().to_string(), text);
        assert_eq!(&ed.value()[ed.selected_range()], "中文");
    });
}

#[::core::prelude::v1::test]
fn terminal_note_navigation_is_independent_across_split_tabs_and_vault() {
    let (_dir, app, shell, mut ui) = tree_fixture();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        for id in ["first", "second"] {
            s.tabs.push(WorkTabItem {
                id: id.into(),
                title: id.into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connecting,
            });
        }
        let page = &mut s.vault_subpages.notes;
        page.apply(NotesAction::SelectNote("a".into()));
        page.apply(NotesAction::CollapseAllGroups);
        page.apply(NotesAction::SetSearchQuery("Alpha".into()));
        s.set_active_tab_id("first".into());
        s.side_panel_state.open_tool(SidePanelTool::History);
        s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
            direction: crate::chrome::side_panel::SplitDirection::Horizontal,
            tool: SidePanelTool::Notes,
        });
        s.sync_side_panel_notes_from_vault();
        let first = &s.vault_subpages.notes;
        assert!(first.search_query.is_empty());
        assert!(first.selected_note_id.is_empty());
        assert!(first.expanded_groups.contains("Systems"));
        s.handle_sidebar_notes_action(NotesAction::ToggleSearchPanel, w, cx);
        s.handle_sidebar_notes_action(NotesAction::SetSearchQuery("Delta".into()), w, cx);
        s.handle_sidebar_notes_action(NotesAction::SelectNote("c".into()), w, cx);
        s.set_active_tab_id("second".into());
        s.side_panel_state.open_tool(SidePanelTool::Notes);
        s.sync_side_panel_notes_from_vault();
        assert!(!s.vault_subpages.notes.search_open);
        assert!(s.vault_subpages.notes.search_query.is_empty());
        s.handle_sidebar_notes_action(NotesAction::CollapseAllGroups, w, cx);
        s.handle_sidebar_notes_action(NotesAction::SelectNote("b".into()), w, cx);
        s.handle_sidebar_notes_action(NotesAction::SidebarBack, w, cx);
        s.set_active_tab_id("first".into());
        assert_eq!(s.side_panel_state.active_pane_count(), 2);
        assert_eq!(s.side_panel_state.notes.open_by_tab["first"], "c");
        assert_eq!(s.vault_subpages.notes.selected_note_id, "c");
        assert!(s.vault_subpages.notes.search_open);
        assert_eq!(s.vault_subpages.notes.search_query, "Delta");
        s.set_active_tab_id("second".into());
        assert!(!s.side_panel_state.notes.open_by_tab.contains_key("second"));
        assert_eq!(s.vault_subpages.notes.selected_note_id, "b");
        assert!(s.vault_subpages.notes.expanded_groups.is_empty());
        s.set_active_tab_id(VAULT_TAB_ID.into());
        assert_eq!(s.vault_subpages.notes.selected_note_id, "a");
        assert_eq!(s.vault_subpages.notes.search_query, "Alpha");
        assert!(s.vault_subpages.notes.expanded_groups.is_empty());
        s.side_panel_state.prune_tabs(&Default::default());
        assert!(s.side_panel_state.notes.navigation.is_empty());
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn sidebar_import_completing_in_background_selects_only_the_requesting_tab() {
    let (dir, app, shell, mut ui) = tree_fixture();
    let file = dir.path().join("Imported.md");
    std::fs::write(&file, "Background note").unwrap();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.vault_subpages.notes.apply(NotesAction::SelectNote("c".into()));
        s.tabs.push(WorkTabItem {
            id: "import".into(),
            title: "Import".into(),
            kind: WorkTabKind::Local,
            distro: None,
            host_id: None,
            address: None,
            status: SessionStatus::Connecting,
        });
        s.set_active_tab_id("import".into());
        s.side_panel_state.open_tool(SidePanelTool::Notes);
        s.handle_sidebar_notes_action(NotesAction::ImportMarkdown, w, cx);
        s.set_active_tab_id(VAULT_TAB_ID.into());
    }));
    app.simulate_path_prompt_response(|_| Some(vec![file]));
    ui.run_until_parked();
    ui.update(|_, cx| shell.update(cx, |s, _| {
        assert_eq!(s.vault_subpages.notes.selected_note_id, "c");
        let imported = s.side_panel_state.notes.open_by_tab["import"].clone();
        s.set_active_tab_id("import".into());
        assert_eq!(s.vault_subpages.notes.selected_note_id, imported);
        assert_eq!(s.side_panel_state.notes.selected_note_id, imported);
    }));
    app.quit();
}
