use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::test::TestWindowExt;

fn arrange(root: &std::path::Path) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    let (app, shell, mut ui) = offline_window(root);
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w,cx| {
        shell.update(cx,|s,cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts = serde_json::from_value(serde_json::json!([
                {"id":"lab","label":"Atlas","hostname":"atlas.invalid","protocol":"ssh","os":"linux","username":"demo","tags":[]}
            ])).unwrap();
            payload.snippets = serde_json::from_value(serde_json::json!([
                {"id":"logs","label":"Log","command":"echo {{service}}","targets":["lab"],"future":"kept"},
                {"id":"disk","label":"Disk","command":"df -h"},
                {"id":"js","label":"Status","command":"return 1","kind":"script","language":"javascript","trigger":"manual"}
            ])).unwrap();
            vault.replace_payload(payload).unwrap();
            s.vault_subpages = vault.to_ui_subpages();
            s.refresh_named_rows();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Scripts),w,cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    (app, shell, ui)
}

fn type_in(ui: &mut VisualTestContext, selector: &'static str, value: &str) {
    click(ui, selector);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input(value);
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn disk(root: &std::path::Path) -> Vec<Snippet> {
    VaultRuntime::open_in_dir(root.to_owned(), true)
        .unwrap()
        .payload()
        .snippets
        .clone()
}

#[::core::prelude::v1::test]
fn quick_script_persists_before_target_recheck_and_keeps_new_draft_editable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    let id = ui.update(|w, cx| {
        let id = shell.update(cx, |s, cx| {
            s.new_quick_script();
            let draft = s.quick_script_editor.as_mut().unwrap();
            draft.original.package = Some("\u{feff} Ops/Sub ".into());
            let id = draft.original.id.clone();
            draft.targets.item_options.get_mut(&id).unwrap().target_ids = vec!["removed".into()];
            cx.notify();
            id
        });
        w.render_frame(cx);
        id
    });
    type_in(&mut ui, "quick-script-name", "\u{feff} Audit ");
    type_in(&mut ui, "quick-script-code", "return 42;");
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.persist_quick_script_editor(true, w, cx);
        assert!(s.quick_script_editor.is_some());
    }));
    let saved = disk(root).into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(saved.label, "Audit");
    assert_eq!(saved.package.as_deref(), Some("Ops/Sub"));
    assert_eq!(saved.tags, Some(vec![]));
    assert_eq!(saved.command, "return 42;");
    type_in(&mut ui, "quick-script-code", "return 43;");
    click(&mut ui, "quick-script-save");
    assert!(ui.debug_bounds("quick-script-save").is_none());
    let rows = disk(root);
    assert_eq!(rows.iter().filter(|s| s.id == id).count(), 1);
    assert_eq!(rows.iter().find(|s| s.id == id).unwrap().command, "return 43;");
}

#[::core::prelude::v1::test]
fn snippet_draft_create_switch_cancel_save_and_prompt_keep_store_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    let initial = disk(root);
    click(&mut ui, "snippets-new-dropdown-btn");
    click(&mut ui, "snippets-menu-new-snip");
    assert!(ui.debug_bounds("snippets-aside-delete").is_none());
    click(&mut ui, "snippet-target-save");
    assert!(ui.debug_bounds("snippet-draft-name").is_some());
    type_in(&mut ui, "snippet-draft-name", "Temporary");
    type_in(&mut ui, "snippet-command-surface", "echo unsaved");
    ui.update(|_, cx| shell.update(cx, |s, _| s.persist_vault()));
    assert_eq!(disk(root), initial);
    click(&mut ui, "snippets-editor-aside-close");
    assert!(ui.debug_bounds("snippet-draft-name").is_none());

    click(&mut ui, "snip-item-logs");
    type_in(&mut ui, "snippet-draft-name", "Not saved");
    click(&mut ui, "snip-item-disk");
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .vault_subpages
            .snippets
            .draft
            .as_ref()
            .unwrap()
            .item
            .name
            .clone()),
        "Disk"
    );
    assert_eq!(disk(root), initial);
    type_in(&mut ui, "snippet-draft-name", "Free space");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-s"
    } else {
        "ctrl-s"
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(disk(root)[1].label, "Free space");
    assert!(ui.debug_bounds("snippet-draft-name").is_none());

    click(&mut ui, "snippets-new-dropdown-btn");
    click(&mut ui, "snippets-menu-new-snip");
    type_in(&mut ui, "snippet-draft-name", "Check");
    type_in(&mut ui, "snippet-command-surface", "echo saved");
    type_in(&mut ui, "snippet-package-trigger", "Ops/Active");
    click(&mut ui, "snippet-package-create");
    assert_eq!(disk(root).len(), 3);
    click(&mut ui, "snippets-aside-primary-cta");
    let saved = disk(root);
    assert_eq!(saved.len(), 4);
    assert_eq!(saved[3].label, "Check");
    assert_eq!(saved[3].command, "echo saved");
    assert_eq!(saved[3].package.as_deref(), Some("Ops/Active"));
    assert!(ui.debug_bounds("snippets-run-modal").is_none());

    click(&mut ui, "snip-item-logs");
    type_in(&mut ui, "snippet-draft-name", "Updated");
    type_in(&mut ui, "snippet-command-surface", "echo {{required}}");
    click(&mut ui, "snippets-aside-primary-cta");
    let saved = disk(root);
    assert_eq!(saved[0].label, "Updated");
    assert_eq!(saved[0].command, "echo {{required}}");
    assert_eq!(saved[0].extras["future"], "kept");
    assert!(ui.debug_bounds("snippet-run-var-required").is_some());
    assert!(ui.debug_bounds("snippet-draft-name").is_none());
    click(&mut ui, "snippets-run-cancel");
    assert_eq!(disk(root), saved);
    assert!(ui.read(|cx| shell.read(cx).active_tab_id == VAULT_TAB_ID));
}

#[::core::prelude::v1::test]
fn snippet_draft_resize_and_script_dialog_cancel_leave_library_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    let initial = disk(root);
    click(&mut ui, "snip-item-disk");
    let grip = ui.debug_bounds("snippet-command-resize").unwrap().center();
    ui.simulate_event(MouseMoveEvent {
        position: grip,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: grip,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    for dy in [8., 40., 80.] {
        ui.simulate_event(MouseMoveEvent {
            position: grip + point(px(0.), px(dy)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.simulate_event(MouseUpEvent {
        position: grip + point(px(0.), px(80.)),
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        ui.debug_bounds("snippet-command-surface")
            .unwrap()
            .size
            .height,
        px(200.)
    );
    let settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
    assert_eq!(
        settings.local_ui::<f32>("netcatty_snippet_script_editor_height_v1"),
        Some(200.)
    );
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    ui.update(|w, cx| {
        let key = format!(
            "{}name",
            shell.read(cx).quick_script_editor.as_ref().unwrap().prefix
        );
        UiInputRegistry::set_value(&key, "Temporary", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "quick-script-close");
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .vault_subpages
            .snippets
            .draft_for("js")
            .unwrap()
            .item
            .name
            .clone()),
        "Temporary"
    );
    assert_eq!(disk(root), initial);
    click(&mut ui, "snippets-editor-aside-close");
    click(&mut ui, "snip-item-js");
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .vault_subpages
            .snippets
            .draft_for("js")
            .unwrap()
            .item
            .name
            .clone()),
        "Status"
    );
    assert_eq!(disk(root), initial);
}

#[::core::prelude::v1::test]
fn snippet_draft_removed_in_other_window_cannot_be_saved_or_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    click(&mut ui, "snip-item-logs");
    type_in(&mut ui, "snippet-draft-name", "Recovery");
    let mut other = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    other
        .delete_script_library_rows(&["logs".to_owned()])
        .unwrap();
    click(&mut ui, "snippets-aside-primary-cta");
    assert!(disk(root).iter().all(|s| s.id != "logs"));
    assert!(ui.debug_bounds("snippets-run-modal").is_none());
    assert!(ui.debug_bounds("snippet-draft-name").is_some());
    ui.read(|cx| {
        let view = shell.read(cx);
        let draft = view.vault_subpages.snippets.draft_for("logs").unwrap();
        assert_eq!(draft.item.name, "Recovery");
        assert_eq!(view.active_tab_id, VAULT_TAB_ID);
    });
}

#[::core::prelude::v1::test]
fn snippet_draft_unsaved_targets_do_not_change_library_command_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-logs");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let draft = s.vault_subpages.snippets.draft.as_mut().unwrap();
            draft.options.target_ids.clear();
            draft.options.target_ids_explicit = true;
            s.handle_vault_snippets_action(&SnippetsAction::RunItem("logs".into()), w, cx);
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("snippet-run-target-count-1").is_some());
    click(&mut ui, "snippets-run-cancel");
    assert!(ui.read(|cx| {
        shell
            .read(cx)
            .vault_subpages
            .snippets
            .draft_for("logs")
            .unwrap()
            .options
            .target_ids
            .is_empty()
    }));
}

fn drag_snippet_splitter(ui: &mut VisualTestContext, grip: &'static str, dx: f32, dy: f32) {
    let start = ui
        .debug_bounds(grip)
        .unwrap_or_else(|| panic!("missing {grip}"))
        .center();
    let end = start + point(px(dx), px(dy));
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    for scale in [0.2, 0.5, 1.] {
        ui.simulate_event(MouseMoveEvent {
            position: start + point(px(dx * scale), px(dy * scale)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn snippet_draft_independent_heights_and_shared_panel_survive_reopen() {
    use crate::ui_bridge::SNIPPETS_PANEL_WIDTH_KEY;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
    settings
        .update_settings(|s| {
            s.extras.insert(
                "netcatty_snippet_script_editor_height_v1".into(),
                132.into(),
            );
        })
        .unwrap();
    let height = |ui: &mut VisualTestContext| {
        ui.debug_bounds("snippet-command-surface")
            .unwrap()
            .size
            .height
    };
    let right = |ui: &mut VisualTestContext, grip: &'static str| {
        let width = ui.debug_bounds("vault-snippets-view").unwrap().right();
        width - ui.debug_bounds(grip).unwrap().right()
    };
    let editor = "snippets-editor-aside-resize-handle";
    let (_app, _shell, mut ui) = arrange(root);
    click(&mut ui, "snip-item-disk");
    assert_eq!(height(&mut ui), px(132.));
    assert_eq!(right(&mut ui, editor), px(380.));
    drag_snippet_splitter(&mut ui, editor, -80., 0.);
    assert_eq!(right(&mut ui, editor), px(460.));
    drag_snippet_splitter(&mut ui, "snippet-command-resize", 0., 40.);
    assert_eq!(height(&mut ui), px(172.));
    click(&mut ui, "snippet-target-hosts");
    assert_eq!(right(&mut ui, "snippet-target-resize"), px(460.));
    drag_snippet_splitter(&mut ui, "snippet-target-resize", -30., 0.);
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-target-resize").is_none());
    assert_eq!(right(&mut ui, editor), px(490.));
    click(&mut ui, "snippet-target-hosts");
    click(&mut ui, "snippet-target-host-panel-back");
    assert_eq!(right(&mut ui, editor), px(490.));
    click(&mut ui, "snip-item-js");
    assert_eq!(height(&mut ui), px(200.));
    drag_snippet_splitter(&mut ui, "snippet-command-resize", 0., 55.);
    assert_eq!(height(&mut ui), px(255.));
    click(&mut ui, "snippets-editor-aside-close");
    click(&mut ui, "snippets-history-btn");
    assert_eq!(
        right(&mut ui, "snippets-history-aside-resize-handle"),
        px(490.)
    );
    drag_snippet_splitter(&mut ui, "snippets-history-aside-resize-handle", 40., 0.);
    let disk = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
    assert_eq!(disk.local_ui::<f32>(SNIPPETS_PANEL_WIDTH_KEY), Some(450.));
    assert_eq!(
        disk.local_ui::<f32>("netcatty_script_editor_height_v1"),
        Some(255.)
    );
    assert_eq!(
        disk.local_ui::<f32>("netcatty_snippet_script_editor_height_v1"),
        Some(172.)
    );
    assert_eq!(
        disk.settings().extras["netcatty_snippet_script_editor_height_v1"],
        132
    );
    let (_app2, _shell2, mut ui) = arrange(root);
    click(&mut ui, "snip-item-js");
    assert_eq!(height(&mut ui), px(255.));
    assert_eq!(right(&mut ui, editor), px(450.));
    assert_eq!(
        ui.update(
            |w, cx| ResizeLayoutGlobal::snapshot(w.window_handle().window_id(), cx)
                .dims
                .vault_utility_aside_width
        ),
        380.
    );
    click(&mut ui, "snip-item-disk");
    assert_eq!(height(&mut ui), px(172.));
    ui.simulate_resize(size(px(800.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(right(&mut ui, editor) < px(450.));
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(right(&mut ui, editor), px(450.));
}

#[::core::prelude::v1::test]
fn snippet_draft_script_code_and_description_pass_between_panel_dialog_and_disk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    click(&mut ui, "snip-item-js");
    assert!(ui.debug_bounds("snippets-aside-run-now").is_none());
    type_in(&mut ui, "snippet-script-description", "说明");
    type_in(&mut ui, "snippet-command-surface", "// 注释\nreturn 12;");
    click(&mut ui, "snippets-aside-open-editor");
    assert!(ui.debug_bounds("quick-script-run").is_none());
    assert_eq!(ui.debug_bounds("quick-script-description").unwrap().size.height, px(32.));
    ui.read(|cx| {
        let s = shell.read(cx);
        let editor = s.quick_script_editor.as_ref().unwrap();
        assert_eq!(editor.original.description.as_deref(), Some("说明"));
        assert_eq!(editor.original.command, "// 注释\nreturn 12;");
    });
    type_in(&mut ui, "quick-script-code", "return 34;");
    ui.read(|cx| {
        let s = shell.read(cx);
        let key = format!("{}code", s.quick_script_editor.as_ref().unwrap().prefix);
        assert_eq!(
            UiInputRegistry::value(s.input_owner, &key, cx),
            "return 34;"
        );
    });
    click(&mut ui, "quick-script-close");
    assert_eq!(
        disk(root).iter().find(|s| s.id == "js").unwrap().command,
        "return 1"
    );
    click(&mut ui, "snippets-aside-open-editor");
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .quick_script_editor
            .as_ref()
            .unwrap()
            .original
            .command
            .clone()),
        "return 34;"
    );
    type_in(&mut ui, "quick-script-code", "return 56;");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-s"
    } else {
        "ctrl-s"
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("quick-script-pane").is_none());
    let saved = disk(root).into_iter().find(|s| s.id == "js").unwrap();
    assert_eq!(saved.description.as_deref(), Some("说明"));
    assert_eq!(saved.command, "return 56;");
    click(&mut ui, "snip-item-js");
    type_in(&mut ui, "snippet-command-surface", "return 78;");
    click(&mut ui, "snippet-target-save");
    let saved = disk(root).into_iter().find(|s| s.id == "js").unwrap();
    assert_eq!(saved.description.as_deref(), Some("说明"));
    assert_eq!(saved.command, "return 78;");
}

#[::core::prelude::v1::test]
fn snippet_draft_output_pattern_is_only_a_placeholder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippet-trigger");
    click(&mut ui, "snippet-trigger-menu-option-2");
    ui.read(|cx| {
        let s = shell.read(cx);
        let draft = s.vault_subpages.snippets.draft_for("js").unwrap();
        assert_eq!(
            draft.item.trigger,
            crate::chrome::vault::snippets::ScriptTrigger::OnOutput
        );
        assert!(draft.options.trigger_pattern.is_empty());
    });
    click(&mut ui, "snippet-target-save");
    let saved = disk(root).into_iter().find(|s| s.id == "js").unwrap();
    assert_eq!(
        saved.trigger,
        Some(netcatty_domain::models::ScriptTrigger::OnOutput)
    );
    assert_eq!(saved.trigger_pattern, None);
}

#[::core::prelude::v1::test]
fn snippet_draft_history_copies_cancels_and_saves_inline_without_execution() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    let original = disk(root);
    click(&mut ui, "snippets-history-btn");
    assert!(ui.debug_bounds("snippet-history-empty").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let state = &mut s.vault_subpages.snippets;
            state.selected_package = Some("Lab".to_string());
            state.shell_history = (0..34)
                .map(
                    |i| crate::chrome::vault::snippets::ShellHistoryPreviewItem {
                        id: i.to_string(),
                        command: format!("演示 {i}"),
                        host_label: "Mock".into(),
                        timestamp: chrono::Utc::now().timestamp_millis(),
                    },
                )
                .collect();
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("hist-more").is_some());
    assert!(ui.debug_bounds("hist-save-33").is_none());
    click(&mut ui, "hist-copy-0");
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
            .as_deref(),
        Some("演示 0")
    );
    let copied_id = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).vault_subpages.snippets.history_copied
            .as_ref().map(|(id, _)| id.clone()))
    };
    ui.run_until_parked();
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1499));
    ui.run_until_parked();
    assert_eq!(copied_id(&mut ui).as_deref(), Some("0"));
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1));
    ui.run_until_parked();
    assert_eq!(copied_id(&mut ui), None);
    click(&mut ui, "hist-save-0");
    ui.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        let key = crate::chrome::vault::snippets::history_label_key("0");
        let field = UiInputRegistry::input(w.window_handle().window_id(), &key, cx).unwrap();
        assert!(field.read(cx).focus_handle(cx).is_focused(w));
    });
    ui.simulate_input("Temporary");
    click(&mut ui, "hist-cancel-0");
    assert!(ui.debug_bounds("hist-label-0").is_none());
    click(&mut ui, "hist-save-1");
    type_in(&mut ui, "hist-label-1", " \u{feff}  ");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert_eq!(disk(root), original);
    type_in(&mut ui, "hist-label-1", "  \u{feff}检查  ");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let saved = disk(root);
    assert_eq!(saved.len(), original.len() + 1);
    let row = saved.iter().find(|s| s.label == "检查").unwrap();
    assert_eq!(row.command, "演示 1");
    assert_eq!(row.package.as_deref(), Some("Lab"));
    assert_eq!(row.targets, Some(Vec::new()));
    assert!(ui.debug_bounds("hist-label-1").is_none());
    assert!(ui.debug_bounds("hist-copy-1").is_some());
    let position = ui.debug_bounds("hist-copy-1").unwrap().center();
    for _ in 0..3 {
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-2500.))),
            ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
    assert!(ui.debug_bounds("hist-loading").is_some());
    assert!(ui.debug_bounds("hist-more").is_none());
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(199));
    ui.run_until_parked();
    assert!(ui.debug_bounds("hist-save-33").is_none());
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("hist-loading").is_none());
    assert!(ui.debug_bounds("hist-save-33").is_some());
    assert!(ui.debug_bounds("hist-more").is_none());
    click(&mut ui, "snippets-history-aside-back");
    assert!(ui.debug_bounds("hist-copy-1").is_none());
}

#[::core::prelude::v1::test]
fn snippet_draft_library_select_view_order_and_open_absolute_path() {
    use crate::chrome::vault::snippets::{SnippetsSortMode, SnippetsViewMode};
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snippets-view-mode-btn");
    click(&mut ui, "snippet-choice-snippets.view.list");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.snippets.view_mode), SnippetsViewMode::List);
    click(&mut ui, "snippets-sort-btn");
    click(&mut ui, "snippet-choice-sort.za");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.snippets.sort_mode), SnippetsSortMode::Za);
    assert!(ui.debug_bounds("snip-item-js").unwrap().top() < ui.debug_bounds("snip-item-disk").unwrap().top());
    click(&mut ui, "snippets-new-dropdown-btn");
    click(&mut ui, "snippets-menu-new-pkg");
    ui.update(|w,cx| {w.render_frame(cx); w.render_frame(cx);});
    ui.simulate_input("/Ops/Lab");
    let entered = ui.update(|w,cx| UiInputRegistry::value(w.window_handle().window_id(), "vault.snippets.newpkg.1.name",cx));
    assert_eq!(entered, "/Ops/Lab");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|w,cx| { w.render_frame(cx); w.render_frame(cx); });
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.snippets.packages.clone()),["/Ops/Lab"]);
    click(&mut ui,"snip-pkg-/Ops");
    click(&mut ui,"snip-pkg-/Ops/Lab");
    click(&mut ui,"snippets-crumb-0");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.snippets.selected_package.clone()).as_deref(), Some("/Ops"));
    assert!(VaultRuntime::open_in_dir(dir.path().to_owned(),true).unwrap().payload().snippet_packages.iter().any(|p|p == "/Ops/Lab"));
}

#[::core::prelude::v1::test]
fn snippet_draft_library_reorder_and_move_preserves_commands_targets_and_ranks() {
    let dir = tempfile::tempdir().unwrap();
    let (_app,shell,mut ui) = arrange(dir.path());
    ui.update(|w,cx| {
        shell.update(cx,|s,cx| {
            let vault=s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.snippet_packages = vec!["Ops".into(),"Test".into()];
            for (item,rank) in payload.snippets.iter_mut().zip([3000,2000,1000]) {
                item.order=Some(rank);
            }
            payload.snippets[0].tags = Some(vec!["keep".into()]);
            vault.replace_payload(payload).unwrap();
            s.vault_subpages = vault.to_ui_subpages();
            cx.notify();
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    let drag = |ui:&mut VisualTestContext,from:&'static str,to:&'static str,dy:f32| {
        let start = ui.debug_bounds(from).unwrap().center();
        let end = ui.debug_bounds(to).unwrap().center() + point(px(0.),px(dy));
        ui.simulate_mouse_down(start,MouseButton::Left,Default::default());
        ui.simulate_mouse_move(start+point(px(9.),px(0.)),Some(MouseButton::Left),Default::default());
        ui.simulate_mouse_move(end,Some(MouseButton::Left),Default::default());
        ui.update(|w,cx|w.render_frame(cx));
        if to.starts_with("snip-pkg-") {
            assert!(ui.debug_bounds("snippet-drop-inside").is_some());
        } else {
            let line = ui.debug_bounds("snippet-drop-line").unwrap();
            assert_eq!(line.size.height, px(2.));
            assert_eq!(line.size.width, ui.debug_bounds(to).unwrap().size.width - px(16.));
        }
        ui.simulate_mouse_up(end,MouseButton::Left,Default::default());
        ui.update(|w,cx|{w.render_frame(cx);w.render_frame(cx);});
    };
    click(&mut ui, "snippets-view-mode-btn");
    click(&mut ui, "snippet-choice-snippets.view.list");
    assert!(ui.debug_bounds("snip-item-js").unwrap().top() < ui.debug_bounds("snip-item-logs").unwrap().top());
    drag(&mut ui,"snip-item-logs","snip-item-js",-10.);
    let reordered = disk(dir.path());
    assert_eq!(reordered.iter().map(|s|s.id.as_str()).collect::<Vec<_>>(), ["logs","js","disk"]);
    assert_eq!(reordered.iter().map(|s|s.order.unwrap()).collect::<Vec<_>>(), [1000,2000,3000]);
    drag(&mut ui,"snip-item-logs","snip-pkg-Ops",0.);
    assert_eq!(disk(dir.path())[0].package.as_deref(),Some("Ops"));
    drag(&mut ui,"snip-pkg-Ops","snip-pkg-Test",0.);
    let rows=disk(dir.path());
    let row = &rows[0];
    assert_eq!(row.package.as_deref(),Some("Test/Ops"));
    assert_eq!(row.tags.as_deref().unwrap(),["keep"]);
    assert_eq!(row.targets.as_deref().unwrap(),["lab"]);
    assert_eq!(row.command,"echo {{service}}");
    assert_eq!(row.extras["future"],"kept");
    assert!(ui.read(|cx|shell.read(cx).vault_subpages.snippets.draft.is_none()));
}

#[path = "parameter_tests.rs"]
mod parameter_tests;

#[::core::prelude::v1::test]
fn snippet_draft_nct_completions_insert_and_navigate_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let root=dir.path();
    let (_app,shell,mut ui)=arrange(root);
    let frame=|ui:&mut VisualTestContext|{
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
    };
    click(&mut ui,"snip-item-js");
    type_in(&mut ui,"snippet-command-surface","// 注释\n  await nct.screen.waitForTex");
    ui.simulate_input("t");
    frame(&mut ui);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.simulate_input("就绪");
    ui.simulate_keystrokes("tab");
    ui.simulate_input("500");
    frame(&mut ui);
    click(&mut ui,"snippets-aside-open-editor");
    let expected="// 注释\n  await nct.screen.waitForText('就绪', 500);";
    assert_eq!(ui.read(|cx|shell.read(cx).quick_script_editor.as_ref().unwrap().original.command.clone()),expected);
    type_in(&mut ui,"quick-script-code","const ok = nct.dialog.confir");
    ui.simulate_input("m");
    frame(&mut ui);
    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    ui.simulate_input("Continue now?");
    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    ui.simulate_keystrokes(if cfg!(target_os="macos"){"cmd-s"}else{"ctrl-s"});
    frame(&mut ui);
    assert_eq!(disk(root).into_iter().find(|s|s.id=="js").unwrap().command,"const ok = await nct.dialog.confirm('Continue now?');");
}

#[::core::prelude::v1::test]
fn snippet_draft_script_output_trigger_keeps_code_visible_in_small_window() {
    let dir = tempfile::tempdir().unwrap();
    let root=dir.path();
    let (_app,_shell,mut ui)=arrange(root);
    click(&mut ui,"snip-item-js");
    click(&mut ui,"snippets-aside-open-editor");
    click(&mut ui,"quick-script-trigger");
    click(&mut ui,"quick-trigger-choices-option-2");
    assert!(ui.debug_bounds("quick-script-trigger-hint").is_some());
    type_in(&mut ui,"quick-script-pattern","ready.*");
    ui.simulate_resize(size(px(560.),px(440.)));
    ui.update(|w,cx|w.render_frame(cx));
    let code=ui.debug_bounds("quick-script-code").unwrap();
    let meta=ui.debug_bounds("quick-script-meta").unwrap();
    assert!(code.size.height>=px(96.),"code={code:?}, meta={meta:?}");
    assert!(code.top()>=meta.bottom());
    assert_eq!(ui.debug_bounds("quick-script-save").unwrap().size.height,px(24.));
    click(&mut ui,"quick-script-save");
    let saved=disk(root).into_iter().find(|s|s.id=="js").unwrap();
    assert_eq!(saved.trigger_pattern.as_deref(),Some("ready.*"));
}

#[::core::prelude::v1::test]
fn snippet_draft_nct_linked_fields_and_explicit_completion() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, _shell, mut ui) = arrange(root);
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    click(&mut ui, "snip-item-js");
    type_in(&mut ui, "snippet-command-surface", "nct.dialog.select");
    ui.simulate_keystrokes("ctrl-space");
    frame(&mut ui);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.simulate_input("选择");
    ui.simulate_keystrokes("tab");
    ui.simulate_input("临时");
    frame(&mut ui);
    ui.simulate_keystrokes("tab shift-tab");
    ui.simulate_input("开发");
    frame(&mut ui);
    ui.simulate_keystrokes("tab");
    ui.simulate_input("prod");
    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    click(&mut ui, "snippet-target-save");
    let saved = disk(root).into_iter().find(|s| s.id == "js").unwrap();
    assert_eq!(saved.command, "const value = await nct.dialog.select('选择', ['开发', 'prod'], '开发');");
}

#[::core::prelude::v1::test]
fn snippet_draft_nct_filter_arrows_and_escape_leave_code_editable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, _shell, mut ui) = arrange(root);
    click(&mut ui, "snip-item-js");
    type_in(&mut ui, "snippet-command-surface", "nct");
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    ui.simulate_input(".");
    frame(&mut ui);
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("snippet-command-surface").is_some());
    for ch in "screen.waitFor".chars() {
        ui.simulate_input(&ch.to_string());
        frame(&mut ui);
    }
    ui.simulate_keystrokes("down");
    frame(&mut ui);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.simulate_input("done");
    frame(&mut ui);
    click(&mut ui, "snippet-target-save");
    let saved = disk(root).into_iter().find(|s| s.id == "js").unwrap();
    assert_eq!(saved.command, "await nct.screen.waitForText('done', 30000);");
}

#[::core::prelude::v1::test]
fn snippet_draft_minimap_scroll_keeps_selection_and_dialog_draft() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-js");
    assert!(ui.debug_bounds("editor-minimap").is_none());
    let code = "const text = await nct.screen.getText(); // 状态\n".repeat(640);
    click(&mut ui, "snippets-aside-open-editor");
    let editor = ui.update(|w, cx| {
        let key = format!("{}code", shell.read(cx).quick_script_editor.as_ref().unwrap().prefix);
        let editor = UiInputRegistry::ensure_code_editor(&key, "", "javascript", true, w, cx);
        editor.update(cx, |s, cx| {
            s.set_value(code.clone(), w, cx);
            s.set_selected_range(6..10, cx);
        });
        editor
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let map = ui.debug_bounds("editor-minimap").unwrap();
    ui.simulate_click(point(map.center().x, map.top() + map.size.height * 0.8), Modifiers::default());
    ui.run_until_parked();
    ui.read(|cx| {
        let s = editor.read(cx);
        assert!(s.scroll_y_f64() < -1000.);
        assert_eq!(s.selected_range(), 6..10);
        assert_eq!(s.value().to_string(), code);
    });
    click(&mut ui, "quick-script-close");
    assert!(ui.debug_bounds("editor-minimap").is_none());
    assert_eq!(disk(dir.path()).iter().find(|s| s.id == "js").unwrap().command, "return 1");
}

#[::core::prelude::v1::test]
fn snippet_draft_nct_abbreviated_method_selects_first_argument() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-js");
    type_in(&mut ui, "snippet-command-surface", "await nct.screen.wF");
    ui.simulate_input("T");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.simulate_input("ready");
    ui.run_until_parked();
    click(&mut ui, "snippets-aside-open-editor");
    ui.read(|cx| {
        let edit = shell.read(cx).quick_script_editor.as_ref().unwrap();
        assert_eq!(edit.original.command, "await nct.screen.waitForText('ready', 30000);");
    });
}

#[::core::prelude::v1::test]
fn snippet_draft_inactive_pattern_survives_aside_and_dialog_saves_until_explicit_clear() {
    use netcatty_domain::models::ScriptTrigger;
    use netcatty_domain::snippet_targets::snippet_applies_to_output_trigger;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    let read = || disk(root).into_iter().find(|s| s.id == "js").unwrap();
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippet-trigger");
    click(&mut ui, "snippet-trigger-menu-option-2");
    let field = ui.debug_bounds("snippet-output-pattern").unwrap();
    eprintln!("Output match field {field:?}");
    assert_eq!(field.size.height, px(36.));
    #[cfg(target_os = "macos")]
    {
        assert!((field.left() - px(878.)).abs() <= px(1.));
        assert!((field.top() - px(478.)).abs() <= px(1.));
        assert!((field.size.width - px(347.)).abs() <= px(1.));
    }
    type_in(&mut ui, "snippet-output-pattern", "ready.*");
    click(&mut ui, "snippet-trigger");
    click(&mut ui, "snippet-trigger-menu-option-0");
    assert!(ui.debug_bounds("snippet-output-pattern").is_none());
    click(&mut ui, "snippet-target-save");
    let mut saved = read();
    assert_eq!(saved.trigger_pattern.as_deref(), Some("ready.*"));
    assert_eq!(saved.trigger, Some(ScriptTrigger::Manual));
    saved.targets_all_hosts = Some(true);
    assert!(!snippet_applies_to_output_trigger(&saved, Some(("lab", None))));
    saved.trigger = Some(ScriptTrigger::OnOutput);
    assert!(snippet_applies_to_output_trigger(&saved, Some(("lab", None))));

    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    assert!(ui.debug_bounds("quick-script-pattern").is_none());
    click(&mut ui, "quick-script-save");
    assert_eq!(read().trigger_pattern.as_deref(), Some("ready.*"));

    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    click(&mut ui, "quick-script-trigger");
    click(&mut ui, "quick-trigger-choices-option-2");
    let pattern = |ui: &VisualTestContext| ui.read(|cx| {
        let s = shell.read(cx);
        let key = format!("{}pattern", s.quick_script_editor.as_ref().unwrap().prefix);
        UiInputRegistry::value(s.input_owner, &key, cx)
    });
    assert_eq!(pattern(&ui), "ready.*");
    type_in(&mut ui, "quick-script-pattern", " 转发.* ");
    click(&mut ui, "quick-script-trigger");
    click(&mut ui, "quick-trigger-choices-option-1");
    click(&mut ui, "quick-script-save");
    assert_eq!(read().trigger, Some(ScriptTrigger::OnConnect));
    assert_eq!(read().trigger_pattern.as_deref(), Some(" 转发.* "));

    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    click(&mut ui, "quick-script-trigger");
    click(&mut ui, "quick-trigger-choices-option-2");
    assert_eq!(pattern(&ui), " 转发.* ");
    click(&mut ui, "quick-script-pattern");
    ui.simulate_keystrokes(if cfg!(target_os="macos") { "cmd-a backspace" } else { "ctrl-a backspace" });
    assert_eq!(pattern(&ui), "");
    click(&mut ui, "quick-script-save");
    assert_eq!(read().trigger_pattern, None);
}

#[::core::prelude::v1::test]
fn snippet_grid_reorders_on_hover_before_release() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = arrange(dir.path());
    let first = ui.debug_bounds("snip-item-disk").unwrap();
    let start = ui.debug_bounds("snip-item-js").unwrap().center();
    let end = point(first.left()+px(15.),first.center().y);
    ui.simulate_mouse_down(start,MouseButton::Left,Default::default());
    ui.simulate_mouse_move(start+point(px(9.),px(0.)),Some(MouseButton::Left),Default::default());
    ui.simulate_mouse_move(end,Some(MouseButton::Left),Default::default());
    ui.update(|w,cx|{w.render_frame(cx);w.render_frame(cx);});
    let saved = disk(dir.path());
    assert_eq!(saved.iter().map(|s|s.id.as_str()).collect::<Vec<_>>(), ["logs", "js", "disk"]);
    ui.simulate_mouse_up(end,MouseButton::Left,Default::default());
    ui.update(|w,cx|w.render_frame(cx));
    assert_eq!(disk(dir.path()), saved);
}

#[::core::prelude::v1::test]
fn snippet_draft_changed_in_other_window_keeps_both_edits_without_running() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_app, shell, mut ui) = arrange(root);
    click(&mut ui, "snip-item-logs");
    type_in(&mut ui, "snippet-draft-name", "Recovery");
    let mut other = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    let mut row = disk(root).into_iter().find(|s| s.id == "logs").unwrap();
    row.command = "echo updated".into();
    other.save_quick_script(row.clone(), false).unwrap();
    click(&mut ui, "snippets-aside-primary-cta");
    assert_eq!(disk(root).iter().find(|s| s.id == "logs"), Some(&row));
    assert!(ui.debug_bounds("snippets-run-modal").is_none());
    ui.read(|cx| {
        let state = &shell.read(cx).vault_subpages.snippets;
        assert_eq!(state.draft_for("logs").unwrap().item.name, "Recovery");
    });
}

#[::core::prelude::v1::test]
fn snippet_draft_javascript_diagnostic_clears_after_fix() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    let editor = ui.update(|w, cx| {
        let key = format!("{}code", shell.read(cx).quick_script_editor.as_ref().unwrap().prefix);
        UiInputRegistry::ensure_code_editor(&key, "", "javascript", true, w, cx)
    });
    for (code, expected) in [("const bad = ;", 1), ("const ok = 1;", 0)] {
        type_in(&mut ui, "quick-script-code", code);
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(1));
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(editor.read(cx).diagnostics().unwrap().len(), expected));
    }
}

#[path = "editor_motion_tests.rs"]
mod editor_motion_tests;
