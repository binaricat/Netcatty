use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{BuiltInHostProtocol, Host, Snippet};

#[::core::prelude::v1::test]
fn vault_artifact_click_opens_only_the_referenced_item() {
    use crate::chrome::side_panel::ai_chat::vault_navigation;
    use netcatty_chat_ui::ai::tool_artifacts::*;
    use netcatty_ui::prelude::UiTokens;
    use std::rc::Rc;

    struct Card(RoutedToolArtifact, VaultArtifactNavigate);
    impl Render for Card {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            render_routed_artifact_card("result", &self.0, &UiTokens::dark_midnight(), Some(&self.1)).unwrap()
        }
    }

    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    let mut payload = vault.payload().clone();
    for (id, kind) in [("a", "snippet"), ("b", "script")] {
        payload.snippets.push(serde_json::from_value(serde_json::json!({
            "id": id, "label": "same", "kind": kind, "command": "", "trigger": "manual"
        })).unwrap());
    }
    vault.replace_payload(payload).unwrap();
    let (mut app, shell, _main) = super::ui_test_support::offline_window(root.path());
    for (tool, json, expected) in [
        ("scripts_get", r#"{"script":{"id":"b","label":"same"}}"#, Some("b")),
        ("snippets_get", r#"{"snippet":{"id":"a","label":"same"}}"#, Some("a")),
        ("scripts_run", r#"{"scriptId":"b","runId":"a"}"#, Some("b")),
        ("snippets_run", r#"{"snippetId":"a"}"#, Some("a")),
        ("scripts_run", r#"{"snippetId":"gone","runId":"b"}"#, Some("gone")),
        ("vault_notes_get", r#"{"note":{"id":"gone","title":"same","content":"missing"}}"#, Some("gone")),
        ("scripts_runs_list", "{}", None),
        ("scripts_reference", "{}", None),
        ("scripts_list", "{}", None),
        ("snippets_list", "{}", None),
    ] {
        let artifact = parse_vault_tool_artifact(tool, json).unwrap();
        let selector = vault_artifact_presentation(&artifact).selector;
        let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
        let navigate = vault_navigation(Rc::new({
            let shell = shell.clone();
            let calls = calls.clone();
            move |action, w, cx| {
                calls.borrow_mut().push(action.clone());
                shell.update(cx, |s, cx| s.handle_side_panel_action(action, w, cx));
            }
        }));
        let (_, ui) = app.add_window_view(|_, _| Card(RoutedToolArtifact::Vault(artifact), navigate));
        ui.update(|w, cx| {
            shell.update(cx, |s, _| {
                s.vault_nav_section = VaultNavSection::Hosts;
                s.vault_subpages.snippets.editing_id = None;
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            });
            w.render_frame(cx);
        });
        click(ui, Box::leak(format!("result-{selector}").into_boxed_str()));
        let action = match expected {
            Some(id) if tool == "vault_notes_get" => SidePanelAction::NotesSelect(id.into()),
            Some(id) => SidePanelAction::OpenVaultSnippet(id.into()),
            None => SidePanelAction::OpenVaultSection(VaultNavSection::Scripts),
        };
        assert_eq!(calls.borrow().as_slice(), &[action], "{tool}");
        ui.read(|cx| {
            let s = shell.read(cx);
            let missing = expected == Some("gone");
            if missing {
                assert_eq!(s.side_panel_state.focused_tool(), Some(SidePanelTool::AiCatty));
            }
            assert_eq!(s.vault_nav_section, if missing { VaultNavSection::Hosts } else { VaultNavSection::Scripts });
            assert_eq!(s.vault_subpages.snippets.editing_id.as_deref(), expected.filter(|_| !missing), "{tool}");
        });
    }
}

#[::core::prelude::v1::test]
fn snippet_target_picker_saves_groups_and_hosts_and_cancels_unsaved_changes() {
    let root = std::env::temp_dir().join(format!(
        "netcatty-script-targets-ui-{}",
        uuid::Uuid::new_v4()
    ));
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let mut payload = vault.payload().clone();
    for (id, group, protocol) in [
        ("alpha", "Ops/East", BuiltInHostProtocol::Local),
        ("beta", "Ops/West", BuiltInHostProtocol::Ssh),
        ("serial", "Ops/West", BuiltInHostProtocol::Serial),
    ] {
        payload.hosts.push(Host {
            id: id.into(),
            label: id.into(),
            hostname: id.into(),
            group: Some(group.into()),
            protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(protocol)),
            ..Default::default()
        });
    }
    payload.snippets.push(serde_json::from_value(serde_json::json!({"id":"target-script","label":"Deployment","kind":"script","language":"javascript","command":"return 1","trigger":"manual"})).unwrap());
    vault.replace_payload(payload).unwrap();
    let (app, shell, mut ui) = window(&root);
    let handle = ui.update(|w, _| w.window_handle());
    app.simulate_window_resize(handle, size(px(1150.), px(1500.)));
    let open = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_nav_section = VaultNavSection::Scripts;
                s.vault_subpages
                    .snippets
                    .apply(SnippetsAction::OpenEditor("target-script".into()));
                cx.notify();
            });
            w.render_frame(cx);
        })
    };
    let read = || -> Snippet {
        VaultRuntime::open_in_dir(root.clone(), true)
            .unwrap()
            .payload()
            .snippets
            .iter()
            .find(|s| s.id == "target-script")
            .unwrap()
            .clone()
    };
    let open_run = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_subpages
                    .snippets
                    .apply(SnippetsAction::OpenRunModal("target-script".into()));
                cx.notify();
            });
            w.render_frame(cx);
        })
    };
    open(&mut ui);
    open_run(&mut ui);
    assert!(ui.debug_bounds("snippet-run-target-count-0").is_some());
    click(&mut ui, "snippets-run-confirm");
    ui.update(|_, cx| {
        assert!(
            shell
                .read(cx)
                .vault_subpages
                .snippets
                .run_modal_item_id
                .is_some()
        );
        assert!(
            shell
                .read(cx)
                .vault_subpages
                .snippets
                .last_run_notice
                .is_none()
        );
    });
    click(&mut ui, "snippets-run-cancel");
    click(&mut ui, "snippet-target-hosts");
    click(&mut ui, "snippet-target-path-Ops");
    click(&mut ui, "snippet-target-select-group-Ops/East");
    click(&mut ui, "snippet-target-path-Ops/West");
    assert!(ui.debug_bounds("snippet-target-host-serial").is_none());
    click(&mut ui, "snippet-target-host-beta");
    click(&mut ui, "snippet-target-done");
    click(&mut ui, "snippet-target-groups");
    click(&mut ui, "snippet-target-path-Ops");
    click(&mut ui, "snippet-target-done");
    open_run(&mut ui);
    assert!(ui.debug_bounds("snippet-run-target-count-2").is_some());
    click(&mut ui, "snippets-run-cancel");
    assert_eq!(read().target_groups, None);
    assert_eq!(read().targets, None);
    click(&mut ui, "snippet-target-save");
    assert_eq!(read().targets, Some(vec!["alpha".into(), "beta".into()]));
    assert_eq!(read().target_groups, Some(vec!["Ops".into()]));
    open(&mut ui);
    click(&mut ui, "snippets-aside-all-hosts");
    assert!(ui.debug_bounds("snippet-target-hosts").is_none());
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(read().targets, Some(vec!["alpha".into(), "beta".into()]));
    open(&mut ui);
    click(&mut ui, "snippet-target-groups");
    click(&mut ui, "snippet-target-path-Ops");
    click(&mut ui, "snippet-target-done");
    click(&mut ui, "snippet-target-save");
    assert_eq!(read().target_groups, Some(vec![]));
    open(&mut ui);
    click(&mut ui, "snippets-aside-all-hosts");
    click(&mut ui, "snippet-target-save");
    let saved = read();
    assert_eq!(saved.targets_all_hosts, Some(true));
    assert_eq!(saved.targets, Some(vec![]));
    assert_eq!(saved.target_groups, None);
    let open_quick = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_quick_script_editor(read());
                cx.notify();
            });
            w.render_frame(cx);
        })
    };
    // The same script reuses the picker revision when the dialog is opened again.
    // An old search must neither appear nor keep filtering the new dialog.
    for escape in [true, false] {
        open_quick(&mut ui);
        click(&mut ui, "snippets-aside-all-hosts");
        click(&mut ui, "snippet-target-groups");
        let key = ui.read(|cx| {
            let targets = &shell.read(cx).quick_script_editor.as_ref().unwrap().targets;
            targets.target_picker.as_ref().unwrap().search_key(targets.target_picker_revision)
        });
        ui.update(|w, cx| {
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "");
            UiInputRegistry::focus(&key, w, cx);
            w.input("East", cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("snippet-target-path-Ops/East").is_some());
        assert!(ui.debug_bounds("snippet-target-path-Ops/West").is_none());
        if escape {
            ui.simulate_keystrokes("escape");
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        } else {
            click(&mut ui, "snippet-target-done");
        }
        assert!(ui.debug_bounds("snippet-target-dialog").is_none());
        assert!(ui.debug_bounds("quick-script-pane").is_some());
        ui.read(|cx| assert!(!UiInputRegistry::contains(shell.read(cx).input_owner, &key, cx)));
        click(&mut ui, "quick-script-close");
    }
    open_quick(&mut ui);
    click(&mut ui, "snippets-aside-all-hosts");
    click(&mut ui, "snippet-target-groups");
    let handle = ui.update(|w, _| w.window_handle());
    for height in [660., 1000.] {
        app.simulate_window_resize(handle, size(px(1050.), px(height)));
        ui.update(|w, cx| w.render_frame(cx));
        let card = ui.debug_bounds("snippet-target-dialog").unwrap();
        let viewport = ui.update(|w, _| w.viewport_size().height);
        assert_eq!(card.size.width, px(448.));
        assert!((card.size.height - (viewport * 0.78).min(px(600.))).abs() < px(1.));
        let top = ui.debug_bounds("snippet-target-path-Ops").unwrap();
        let next = ui.debug_bounds("snippet-target-path-Ops/East").unwrap();
        assert_eq!(top.size.height, px(44.));
        assert_eq!(next.top() - top.top(), px(48.));
    }
    click(&mut ui, "snippet-target-path-Ops/West");
    click(&mut ui, "snippet-target-done");
    click(&mut ui, "quick-script-close");
    assert_eq!(read().targets_all_hosts, Some(true));
    assert_eq!(read().target_groups, None);
    open_quick(&mut ui);
    click(&mut ui, "snippets-aside-all-hosts");
    click(&mut ui, "snippet-target-hosts");
    click(&mut ui, "snippet-target-sort");
    assert!(ui.debug_bounds("vault-sort-Z-a").is_some());
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.update(|window, cx| window.render_frame(cx));
    assert!(ui.debug_bounds("vault-sort-Z-a").is_none());
    assert!(ui.debug_bounds("snippet-target-dialog").is_some());
    for height in [660., 1000.] {
        app.simulate_window_resize(handle, size(px(1050.), px(height)));
        ui.update(|w, cx| w.render_frame(cx));
        let card = ui.debug_bounds("snippet-target-dialog").unwrap();
        let viewport = ui.update(|w, _| w.viewport_size().height);
        assert!((card.size.height - (viewport * 0.85).min(px(640.))).abs() < px(1.));
    }
    click(&mut ui, "snippet-target-host-alpha");
    click(&mut ui, "snippet-target-done");
    click(&mut ui, "snippet-target-groups");
    click(&mut ui, "snippet-target-path-Ops/West");
    click(&mut ui, "snippet-target-done");
    click(&mut ui, "quick-script-save");
    let from_quick = read();
    assert_eq!(from_quick.targets, Some(vec!["alpha".into()]));
    assert_eq!(from_quick.target_groups, Some(vec!["Ops/West".into()]));
    assert_eq!(from_quick.targets_all_hosts, None);
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn long_host_picker_navigates_without_building_hidden_rows_and_finds_saved_notes() {
    let profile = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    for n in 0..600 {
        data.hosts.push(Host {
            id: format!("picker-{n:03}"),
            label: format!("Server {n:03}"),
            hostname: format!("node-{n}"),
            tags: if n == 599 {
                vec!["regional".into()]
            } else {
                Vec::new()
            },
            notes: (n == 599).then(|| "上海机房".into()),
            ..Default::default()
        });
    }
    data.snippets.push(serde_json::from_value(serde_json::json!({
        "id":"select-600", "label":"Select target", "kind":"snippet", "command":"pwd", "targets":[]
    })).unwrap());
    vault.replace_payload(data).unwrap();
    let (app, shell, mut ui) = window(profile.path());
    let handle = ui.update(|w, _| w.window_handle());
    app.simulate_window_resize(handle, size(px(1100.), px(1200.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_nav_section = VaultNavSection::Scripts;
            s.vault_subpages
                .snippets
                .apply(SnippetsAction::OpenEditor("select-600".into()));
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "snippet-target-hosts");
    let list_bounds = ui.debug_bounds("snippet-target-scroll").unwrap();
    let trigger = ui.debug_bounds("snippet-target-sort").unwrap();
    let tag_trigger = ui.debug_bounds("snippet-target-tags").unwrap();
    let add = ui.debug_bounds("snippet-target-new-host").unwrap();
    assert_eq!(trigger.top(), tag_trigger.top());
    assert_eq!(trigger.top(), add.top());
    assert_eq!(trigger.size, size(px(32.), px(32.)));
    assert!(ui.debug_bounds("snippet-target-root").is_none());
    click(&mut ui, "snippet-target-sort");
    let menu = ui.debug_bounds("snippet-target-menu").unwrap();
    assert_eq!(menu.size.width, px(176.));
    assert!((menu.right() - trigger.right()).abs() < px(2.));
    assert_eq!(
        ui.debug_bounds("snippet-target-scroll").unwrap(),
        list_bounds
    );
    click(&mut ui, "snippet-target-sort");
    assert!(ui.debug_bounds("snippet-target-menu").is_none());
    click(&mut ui, "snippet-target-sort");
    click(&mut ui, "vault-sort-Z-a");
    assert!(ui.debug_bounds("snippet-target-host-picker-599").is_some());
    click(&mut ui, "snippet-target-sort");
    click(&mut ui, "vault-sort-Manual order");
    assert!(ui.debug_bounds("snippet-target-host-picker-000").is_some());
    click(&mut ui, "snippet-target-tags");
    assert_eq!(
        ui.debug_bounds("snippet-target-menu").unwrap().size.width,
        px(256.)
    );
    click(&mut ui, "snippet-target-tag-regional");
    assert!(ui.debug_bounds("snippet-target-host-picker-000").is_none());
    assert!(ui.debug_bounds("snippet-target-host-picker-599").is_some());
    click(&mut ui, "snippet-target-clear-tags");
    click(&mut ui, "snippet-target-tags");
    assert!(ui.debug_bounds("snippet-target-menu").is_none());
    let first = ui.debug_bounds("snippet-target-host-picker-000").unwrap();
    assert_eq!(first.size.height, px(48.));
    assert!(ui.debug_bounds("snippet-target-host-picker-599").is_none());
    click(&mut ui, "snippet-target-done");
    assert!(
        ui.debug_bounds("snippet-target-scroll").is_some(),
        "empty selection enabled confirmation"
    );
    click(&mut ui, "snippet-target-host-picker-000");
    ui.simulate_keystrokes("end");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-target-host-picker-599").is_some());
    assert!(ui.debug_bounds("snippet-target-host-picker-000").is_none());
    ui.simulate_keystrokes("space home");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-target-host-picker-000").is_some());
    ui.update(|w, cx| {
        let rev = shell
            .read(cx)
            .vault_subpages
            .snippets
            .target_picker_revision;
        UiInputRegistry::focus(&format!("snippet-target-query-select-600-{rev}"), w, cx);
        w.input("shanghaijifang", cx);
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-target-host-picker-599").is_some());
    assert!(ui.debug_bounds("snippet-target-host-picker-000").is_none());
    click(&mut ui, "snippet-target-done");
    click(&mut ui, "snippet-target-save");
    let reopened = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    let saved = reopened
        .payload()
        .snippets
        .iter()
        .find(|s| s.id == "select-600")
        .unwrap();
    assert_eq!(
        saved.targets.as_deref().unwrap(),
        ["picker-000", "picker-599"]
    );
    app.quit();
}
