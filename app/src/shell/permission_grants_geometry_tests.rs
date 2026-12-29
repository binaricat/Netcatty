use super::ui_test_support::{scroll_click, window};
use super::*;
use crate::chrome::settings::{AiSubTab, SettingsTab, SettingsWindowView};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::ai::permission_grants::{
    permission_grants_file_path, read_permission_grants_file,
};

fn grants_ui(dir: &std::path::Path) -> (VisualTestContext, gpui_kit::Entity<SettingsWindowView>) {
    let (app, shell, mut main) = window(dir);
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Ai;
            view.state.ai_sub_tab = AiSubTab::Safety;
            cx.notify();
        });
        w.render_frame(cx);
    });
    (ui, view)
}

#[::core::prelude::v1::test]
fn grants_button_row_and_empty_state_match_the_measured_geometry() {
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, _view) = grants_ui(dir.path());
    ui.update(|w, cx| w.render_frame(cx));
    let buttons = vec!["ai-grant-add", "ai-grant-export", "ai-grant-import"];
    for id in &buttons {
        let bounds = ui
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(
            f32::from(bounds.size.height.round()),
            28.0,
            "{id} must be 28px tall"
        );
    }
    let add = ui.debug_bounds("ai-grant-add").unwrap();
    let import = ui.debug_bounds("ai-grant-import").unwrap();
    let export = ui.debug_bounds("ai-grant-export").unwrap();
    assert_eq!(export.left() - add.right(), px(6.));
    assert_eq!(import.left() - export.right(), px(6.));
    assert_eq!(add.top(), import.top());
    let empty = ui
        .debug_bounds("settings-ai-grant-empty")
        .expect("dashed empty state present");
    assert_eq!(
        f32::from(empty.size.height.round()),
        66.0,
        "empty state is 66px tall (py-6 + 16px text)"
    );
    assert_eq!(empty.top() - add.bottom(), px(12.));
    assert_eq!(empty.left(), add.left());
    assert!(ui.debug_bounds("ai-safety-grants").is_some());
}

#[::core::prelude::v1::test]
fn grants_table_columns_use_the_official_percentages() {
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, view) = grants_ui(dir.path());
    scroll_click(&mut ui, "ai-grant-add");
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(view.read_with(&ui, |view, _| view.state.ai_grants.len()), 1);
    let table = ui
        .debug_bounds("settings-ai-grant-table")
        .expect("table container present");
    assert_eq!(table.size.height, px(79.));
    let width = table.size.width - px(2.);
    let mut left = table.left() + px(1.);
    for (header, cell, fraction) in [
        (
            "settings-ai-grant-header-capability",
            "settings-ai-grant-0-capability",
            0.28,
        ),
        (
            "settings-ai-grant-header-command",
            "settings-ai-grant-0-command",
            0.42,
        ),
        (
            "settings-ai-grant-header-note",
            "settings-ai-grant-0-note",
            0.24,
        ),
        (
            "settings-ai-grant-header-actions",
            "settings-ai-grant-0-actions",
            0.06,
        ),
    ] {
        for id in [header, cell] {
            let bounds = ui
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            assert!(
                (bounds.left() - left).abs() <= px(1.),
                "{id}: {bounds:?} expected x={left}"
            );
            assert!(
                (bounds.size.width - width * fraction).abs() <= px(1.),
                "{id}: {bounds:?} of {width}"
            );
        }
        left += width * fraction;
    }
}

fn import(ui: &mut VisualTestContext, path: &std::path::Path, text: &str) {
    std::fs::write(path, text).unwrap();
    scroll_click(ui, "ai-grant-import");
    assert!(ui.cx.did_prompt_for_paths());
    ui.cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![path.to_owned()])
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn grants_second_capability_menu_preserves_duplicate_scopes() {
    use netcatty_transport::ai::permission_grants::list_grantable_capability_ids;

    let dir = tempfile::tempdir().unwrap();
    let rules = permission_grants_file_path(dir.path());
    let (mut ui, view) = grants_ui(dir.path());
    import(&mut ui, &dir.path().join("menu.json"), r#"[
        {"id":"pair","capabilityId":"terminal.execute","sessionPattern":"host:a","commandPattern":"east *","note":"one"},
        {"id":"pair","capabilityId":"terminal.execute","sessionPattern":"host:b","commandPattern":"west *","note":"two"},
        {"id":"other","capabilityId":"terminal.execute","sessionPattern":"c","commandPattern":"keep *"}
    ]"#);
    let before = std::fs::read(&rules).unwrap();
    let mut expected = read_permission_grants_file(&rules);
    assert_eq!(expected.len(), 3);
    assert_eq!(expected[0].command_pattern.as_deref(), Some("east *"));
    assert_eq!(expected[1].command_pattern.as_deref(), Some("west *"));
    let trigger = "settings-ai-grant-capability-1";
    scroll_click(&mut ui, trigger);
    assert!(ui.debug_bounds("settings-ai-grant-capability-1-popover-option-0").is_some());
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert!(view.read_with(&ui, |v, _| v.open_select_id.is_none()));
    assert_eq!(std::fs::read(&rules).unwrap(), before);

    assert_eq!(expected[0].session_pattern, "host:a");
    assert_eq!(expected[1].session_pattern, "host:b");
    scroll_click(&mut ui, "settings-ai-grant-1-command");
    ui.simulate_keystrokes("end");
    ui.simulate_input("Z");
    ui.run_until_parked();
    expected[1].command_pattern = Some("west *Z".into());
    assert_eq!(read_permission_grants_file(&rules), expected);

    let options = list_grantable_capability_ids();
    let other = options.iter().find(|id| !matches!(id.as_str(), "terminal.execute" | "terminal.start")).unwrap();
    for target in ["terminal.start", other.as_str()] {
        scroll_click(&mut ui, trigger);
        assert!(view.read_with(&ui, |v, _| v.open_select_id.as_deref() == Some(trigger)));
        ui.simulate_keystrokes("home");
        for _ in 0..options.iter().position(|id| id == target).unwrap() {
            ui.simulate_keystrokes("down");
        }
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
        expected[1].capability_id = target.to_owned();
        if target != "terminal.start" {
            expected[1].command_pattern = None;
        }
        assert_eq!(read_permission_grants_file(&rules), expected);
        assert_eq!(view.read_with(&ui, |v, _| v.state.ai_grants.clone()), expected);
    }
    drop(ui);
    let (mut ui, view) = grants_ui(dir.path());
    assert_eq!(view.read_with(&ui, |v, _| v.state.ai_grants.clone()), expected);
    scroll_click(&mut ui, trigger);
    assert!(view.read_with(&ui, |v, _| v.open_select_id.as_deref() == Some(trigger)));
    std::fs::write(&rules, b"[]").unwrap();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(view.read_with(&ui, |v, _| v.open_select_id.is_none() && v.state.ai_grant_error.is_some()));
    assert_eq!(std::fs::read(&rules).unwrap(), b"[]");
}

#[::core::prelude::v1::test]
fn grants_duplicate_ids_edit_like_electron_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let rules = permission_grants_file_path(dir.path());
    let (mut ui, _) = grants_ui(dir.path());
    import(&mut ui, &dir.path().join("rows.json"), r#"[
        {"id":"pair","capabilityId":"terminal.execute","note":"east","sessionPattern":"a"},
        {"id":"pair","capabilityId":"terminal.execute","note":"west","sessionPattern":"b"},
        {"id":"other","capabilityId":"terminal.execute","note":"keep"}
    ]"#);
    scroll_click(&mut ui, "settings-ai-grant-1-note");
    ui.simulate_keystrokes("end");
    ui.simulate_input("Z");
    ui.run_until_parked();
    let saved = read_permission_grants_file(&rules);
    assert_eq!(saved.iter().map(|r| r.note.as_deref()).collect::<Vec<_>>(),
        [Some("westZ"), Some("westZ"), Some("keep")]);
    assert_eq!(saved[0].session_pattern, "a");
    assert_eq!(saved[1].session_pattern, "b");
    let before = std::fs::read(&rules).unwrap();
    scroll_click(&mut ui, "ai-grant-import");
    assert!(ui.cx.did_prompt_for_paths());
    ui.cx.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert_eq!(std::fs::read(&rules).unwrap(), before);
    drop(ui);
    let (mut ui, view) = grants_ui(dir.path());
    assert_eq!(view.read_with(&ui, |v, _| v.state.ai_grants.clone()), saved);
    scroll_click(&mut ui, "settings-ai-grant-1-actions");
    assert_eq!(read_permission_grants_file(&rules), saved[2..]);
    drop(ui);
    let (ui, view) = grants_ui(dir.path());
    assert_eq!(view.read_with(&ui, |v, _| v.state.ai_grants.clone()), saved[2..]);
}

#[::core::prelude::v1::test]
fn grants_import_conflicts_cancel_and_read_errors() {
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, view) = grants_ui(dir.path());
    let path = dir.path().join("input.json");
    let rules = permission_grants_file_path(dir.path());
    import(&mut ui, &path, r#"[{"id":"same","capabilityId":"terminal.execute","note":"old"},{"id":"obsolete","capabilityId":"terminal.execute"}]"#);
    let before = std::fs::read(&rules).unwrap();
    let original = read_permission_grants_file(&rules);
    assert_eq!(original.len(), 2);
    for result in [None, Some(vec![]), Some(vec![dir.path().join("missing.json")]), Some(vec![path.clone()])] {
        std::fs::write(&path, [0xff]).unwrap();
        let failed = result.as_ref().is_some_and(|paths| !paths.is_empty());
        scroll_click(&mut ui, "ai-grant-import");
        assert!(ui.cx.did_prompt_for_paths());
        ui.cx.simulate_path_prompt_response(|_| result);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(std::fs::read(&rules).unwrap(), before);
        assert_eq!(view.read_with(&ui, |v, _| v.state.ai_grants.clone()), original);
        assert_eq!(view.read_with(&ui, |v, _| v.state.ai_grant_error.is_some()), failed);
    }
    let replacement = r#"[
        {"id":"same","capabilityId":"terminal.execute","sessionPattern":"east","note":" new ","createdAt":1},
        null, {"capabilityId":" "}, {"capabilityId":"harness.remote_desktop.act:high-risk"},
        {"id":" same ","capabilityId":"terminal.execute","sessionPattern":"west","createdAt":2}
    ]"#;
    for _ in 0..2 {
        import(&mut ui, &path, replacement);
        let saved = read_permission_grants_file(&rules);
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].note.as_deref(), Some("new"));
        assert_eq!(saved[0].session_pattern, "east");
        assert_eq!(saved[1].session_pattern, "west");
        assert!(saved.iter().all(|rule| rule.id == "same"));
        assert_eq!(view.read_with(&ui, |v, _| v.state.ai_grants.clone()), saved);
        assert!(view.read_with(&ui, |v, _| v.state.ai_grant_error.is_none()));
    }
}

#[::core::prelude::v1::test]
fn allow_rules_enter_selects_and_highlights_safety() {
    use super::ui_test_support::{click, wait};
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, view) = grants_ui(dir.path());
    ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.state.ai_sub_tab = AiSubTab::Tools;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-safety-grants").is_none());
    click(&mut ui, "settings-search-open");
    ui.simulate_input("allow rules");
    wait(&mut ui, "allow rules result", |ui| ui.debug_bounds("settings-search-hit-ai-safety-grants").is_some());
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "visible safety rules", |ui| {
        ui.debug_bounds("ai-safety-grants").zip(ui.debug_bounds("settings-scroll-pane"))
            .is_some_and(|(row, pane)| row.top() >= pane.top() && row.top() < pane.bottom())
    });
    ui.read(|cx| {
        let v = view.read(cx);
        assert!(matches!(v.state.ai_sub_tab, AiSubTab::Safety));
        assert_eq!(v.highlighted_anchor_id, Some("ai-safety-grants"));
    });
}

#[::core::prelude::v1::test]
fn import_replace_accepts_a_valid_json_object_as_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, view) = grants_ui(dir.path());
    scroll_click(&mut ui, "ai-grant-add");
    scroll_click(&mut ui, "ai-grant-add");
    assert_eq!(view.read_with(&ui, |view, _| view.state.ai_grants.len()), 2);
    let path = dir.path().join("replace.json");
    let rules = permission_grants_file_path(dir.path());
    let before = std::fs::read(&rules).unwrap();
    import(&mut ui, &path, "{");
    assert_eq!(std::fs::read(&rules).unwrap(), before);
    assert_eq!(view.read_with(&ui, |view, _| view.state.ai_grants.len()), 2);
    assert!(view.read_with(&ui, |view, _| view.state.ai_grant_error.is_some()));
    import(
        &mut ui,
        &path,
        r#"[null,{"id":"g1","capabilityId":"terminal.execute","sessionPattern":"*","note":"  synthetic  ","createdAt":1}]"#,
    );
    let saved = read_permission_grants_file(&rules);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].note.as_deref(), Some("synthetic"));
    assert_eq!(
        view.read_with(&ui, |view, _| view.state.ai_grants.clone()),
        saved
    );
    assert!(view.read_with(&ui, |view, _| view.state.ai_grant_error.is_none()));
    import(&mut ui, &path, r#"{"capabilityId":"terminal.execute"}"#);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&rules).unwrap()).unwrap(),
        serde_json::json!([])
    );
    assert!(ui.debug_bounds("settings-ai-grant-empty").is_some());
    assert!(view.read_with(&ui, |view, _| view.state.ai_grants.is_empty()));
    assert!(view.read_with(&ui, |view, _| view.state.ai_grant_error.is_none()));
}

#[::core::prelude::v1::test]
fn safety_blocklist_edits_keep_rules_on_error_and_reindex_by_entity() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    let dir=tempfile::tempdir().unwrap();
    let (mut ui,view)=grants_ui(dir.path());
    let read=|| SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().ai.command_blocklist.clone().unwrap();
    let defaults=crate::chrome::settings::official_default_command_blocklist();
    let edit=|ui:&mut VisualTestContext,id,text:&str|{
        scroll_click(ui,id);
        ui.update(|w, cx| {
            w.press(super::ui_test_support::SELECT_ALL, cx);
            w.input(text, cx);
        });
        ui.run_until_parked();
        ui.update(|w,cx|w.render_frame(cx));
    };
    edit(&mut ui,"ai-rule-1","[");
    assert!(ui.debug_bounds("ai-rule-error-1").is_some());
    assert!(ui.debug_bounds("ai-rule-error-0").is_none());
    assert_eq!(ui.read(|cx|view.read(cx).state.ai_command_blocklist.clone()),defaults);
    scroll_click(&mut ui,"ai-blocklist-rm-0");
    assert_eq!(read(),defaults[1..]);
    assert!(ui.debug_bounds("ai-rule-error-0").is_some());
    edit(&mut ui,"ai-rule-0","fixture-only");
    assert!(ui.debug_bounds("ai-rule-error-0").is_none());
    assert_eq!(read()[0],"fixture-only");
    scroll_click(&mut ui,"ai-blocklist-add");
    assert_eq!(read().len(),20);
    edit(&mut ui,"ai-rule-20","added-rule");
    assert_eq!(read()[20],"added-rule");
    scroll_click(&mut ui,"ai-blocklist-reset");
    assert_eq!(read(),defaults);
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s|s.ai.command_blocklist.as_mut().unwrap().push("elsewhere".into())).unwrap();
    edit(&mut ui,"ai-rule-1","stale");
    assert!(ui.debug_bounds("ai-rule-error-1").is_some());
    assert_eq!(read()[21],"elsewhere");
    assert_eq!(read()[1],defaults[1]);
}
