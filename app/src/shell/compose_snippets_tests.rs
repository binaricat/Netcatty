use super::super::ui_test_support::{click, window};
use super::*;
use crate::chrome::vault::snippets::{ScriptTrigger, SnippetItem};
use gpui_kit::test::TestWindowExt;
use std::time::{Duration, Instant};

fn gesture(ui: &mut VisualTestContext, id: &'static str, button: MouseButton, shift: bool) {
    let position = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    let modifiers = Modifiers {
        shift,
        ..Default::default()
    };
    ui.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position,
        button,
        modifiers,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button,
        modifiers,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
}
fn drag_onto(
    ui: &mut VisualTestContext,
    id: &'static str,
    end: Point<Pixels>,
    indicator: &'static str,
) {
    let start = ui.debug_bounds(id).unwrap().center();
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseMoveEvent {
        position: start + point(px(9.), px(0.)),
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    ui.simulate_event(MouseMoveEvent {
        position: end,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds(indicator).is_some(), "missing {indicator}");
    ui.simulate_event(MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
}
#[track_caller]
fn park_until(ui: &mut VisualTestContext, mut check: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(10));
        ui.run_until_parked();
        if ui.update(|w, cx| {
            w.render_frame(cx);
            check(cx)
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for quick snippet"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

// Local sessions inherit the launcher environment. Set the prompt inside the
// fixture shell so a parent virtualenv cannot replace it with a bare "(venv)".
fn add_local_fixture(vault:&mut VaultRuntime,id:&str,dir:&std::path::Path) {
    let host=serde_json::from_value(serde_json::json!({"id":id,"label":id,"hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","export HOME=$PWD ENV=/dev/null PS1='fixture$ '; exec /bin/sh -i"],"localStartDir":dir})).unwrap();
    vault.upsert_host(host).unwrap();
}

fn toolbar_context_ready(session:&netcatty_terminal::TerminalSessionEntity, fixture:&std::path::Path) -> bool {
    // The path and branch chips precede the buttons. Their first real directory
    // probe changes the hit target even though the pins are already visible.
    session.compose.cwd_home.is_some()
        && session.cwd.as_deref().and_then(|p|std::fs::canonicalize(p).ok()) == std::fs::canonicalize(fixture).ok()
        && session.engine.idle_prompt_visible()
}
#[::core::prelude::v1::test]
fn quick_snippets_follow_vault_clicks_preferences_and_actual_terminal() {
    let path = std::env::temp_dir().join(format!("netcatty-quick-ui-{}", uuid::Uuid::new_v4()));
    let root = path.as_path();
    let output = root.join("sent.txt");
    let cmd = format!("printf '%s' '{{{{value}}}}' > '{}'", output.display());
    let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    // This fixture supplies its own ordered catalog in place of the first-launch samples.
    let mut pages = vault.to_ui_subpages();
    pages.snippets.items.clear();
    vault.sync_from_ui_subpages(&pages).unwrap();
    let mut state = vault.to_ui_subpages();
    let long = "x".repeat(4096);
    for (id, name, code) in [
        ("a", "Alpha", &cmd[..]),
        ("b", "Bravo", "pwd"),
        ("c", "Charlie", long.as_str()),
        ("d", "Delta", "date"),
        ("e", "Echo", "whoami"),
    ] {
        state.snippets.items.push(SnippetItem {
            id: id.into(),
            name: name.into(),
            code: code.into(),
            package_path: "Utilities".into(),
            kind: SnippetKind::Snippet,
            trigger: ScriptTrigger::Manual,
            variables: vec![],
        });
    }
    vault.sync_from_ui_subpages(&state).unwrap();
    add_local_fixture(&mut vault,"quick-command-shell",root);
    SettingsRuntime::open_in_dir(root.to_owned()).unwrap().update_settings(|settings| {
        settings.extras.insert(PINS.into(), serde_json::Value::Null);
    }).unwrap();
    let (test, shell, mut ui) = window(root);
    let session = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("quick-command-shell".into(),w,cx);
            let sid = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            let session = s.workspace_controller.sessions.get_session(&sid).unwrap();
            session.update(cx, |s, cx| {
                s.compose.open = true;
                cx.notify();
            });
            session
        })
    });
    park_until(&mut ui, |cx| {
        session.read(cx).status == netcatty_terminal::SessionStatus::Connected
            && toolbar_context_ready(session.read(cx),root)
            && cx.global::<Library>().pins.is_some()
    });
    assert_eq!(
        SettingsRuntime::open_in_dir(root.to_owned())
            .unwrap()
            .settings()
            .extras[PINS],
        serde_json::json!(["a", "b", "c", "d"])
    );
    let chip = ui.debug_bounds("quick-snippet-c").unwrap().center();
    ui.simulate_mouse_move(chip, None, Modifiers::default());
    for _ in 0..12 {
        ui.cx.background_executor.advance_clock(Duration::from_millis(60));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds("pinned-preview").is_some() { break; }
    }
    let preview = ui.debug_bounds("pinned-preview").unwrap();
    let hint = ui.debug_bounds("pinned-click-hint").unwrap();
    assert!(hint.top() >= preview.bottom() && hint.bottom() <= ui.update(|w, _| w.viewport_size().height));
    assert!(ui.debug_bounds("pinned-command").unwrap().bottom() > preview.bottom());
    ui.simulate_mouse_move(preview.center(), None, Modifiers::default());
    ui.simulate_event(ScrollEvent {
        position: preview.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-10000.))),
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("pinned-command").unwrap().bottom() <= preview.bottom() + px(1.));
    assert_eq!(ui.debug_bounds("pinned-click-hint"), Some(hint));
    click(&mut ui, "compose-command-input");
    ui.simulate_input("draft");
    gesture(&mut ui, "quick-snippet-b", MouseButton::Right, false);
    assert_eq!(
        ui.update(|_, cx| session.read(cx).compose.draft.clone()),
        "draft"
    );
    click(&mut ui, "quick-snippet-b");
    assert_eq!(
        ui.update(|_, cx| session.read(cx).compose.draft.clone()),
        "draft\npwd"
    );
    click(&mut ui, "quick-snippet-a");
    assert!(ui.debug_bounds("quick-snippet-dialog").is_some());
    click(&mut ui, "quick-confirm");
    assert!(ui.debug_bounds("quick-snippet-dialog").is_some());
    click(&mut ui, "quick-cancel");
    assert!(!output.exists());
    gesture(&mut ui, "quick-snippet-a", MouseButton::Left, true);
    click(&mut ui, "quick-variable-value");
    ui.simulate_input("resolved");
    ui.simulate_keystrokes("enter");
    park_until(&mut ui, |_| {
        std::fs::read_to_string(&output).ok().as_deref() == Some("resolved")
    });
    assert_eq!(
        ui.update(|_, cx| session.read(cx).compose.draft.clone()),
        "draft\npwd"
    );
    assert_eq!(
        SettingsRuntime::open_in_dir(root.to_owned())
            .unwrap()
            .settings()
            .extras[VARIABLES]["a"]["value"],
        "resolved"
    );
    click(&mut ui, "quick-snippet-a");
    click(&mut ui, "quick-confirm");
    let inserted = ui.update(|_, cx| session.read(cx).compose.draft.clone());
    assert!(inserted.starts_with("draft\npwd\nprintf '%s' 'resolved'"));
    click(&mut ui, "compose-manage-snippets");
    assert!(ui.debug_bounds("quick-manager").is_some());
    click(&mut ui, "compose-manage-snippets");
    assert!(ui.debug_bounds("quick-manager").is_none());
    click(&mut ui, "compose-manage-snippets");
    click(&mut ui, "quick-search");
    ui.simulate_input("whoami");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("quick-option-b").is_none());
    click(&mut ui, "quick-option-e");
    click(&mut ui, "compose-manage-snippets");
    click(&mut ui, "quick-unpin-c");
    let leading = ui.debug_bounds("quick-snippet-a").unwrap().origin + point(px(1.), px(3.));
    drag_onto(&mut ui, "quick-snippet-e", leading, "quick-drop-before");
    let strip = ui.debug_bounds("compose-pinned-snippets").unwrap();
    let trailing = point(strip.right() - px(1.), strip.center().y);
    drag_onto(&mut ui, "quick-snippet-e", trailing, "quick-drop-after");
    assert_eq!(
        ui.update(|_, cx| cx.global::<Library>().pins.clone().unwrap()),
        ["a", "b", "d", "e"]
    );
    drag_onto(&mut ui, "quick-snippet-e", leading, "quick-drop-before");
    park_until(&mut ui, |cx| {
        cx.global::<Library>()
            .pins
            .as_deref()
            .is_some_and(|p| p.first().map(String::as_str) == Some("e"))
    });
    assert_eq!(
        ui.update(|_, cx| session.read(cx).compose.draft.clone()),
        inserted
    );
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Snippets(SnippetsAction::DeleteItem(
                    "b".into(),
                ))),
                w,
                cx,
            )
        })
    });
    park_until(&mut ui, |cx| {
        session.read(cx).compose.pinned_snippet_ids == ["e", "a", "d"]
    });
    assert_eq!(
        SettingsRuntime::open_in_dir(root.to_owned())
            .unwrap()
            .settings()
            .extras[PINS],
        serde_json::json!(["e", "a", "d"])
    );
    test.quit();
    let (test, _, mut restored) = window(root);
    restored.update(|_, cx| {
        assert_eq!(
            cx.global::<Library>().pins.as_ref().unwrap(),
            &["e", "a", "d"]
        )
    });
    test.quit();
    std::fs::remove_dir_all(root).unwrap();
}
#[::core::prelude::v1::test]
fn quick_snippets_restore_saved_order_when_the_vault_has_no_commands() {
    let dir = std::env::temp_dir().join(format!("netcatty-pin-restore-{}", uuid::Uuid::new_v4()));
    let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
    let mut pages = vault.to_ui_subpages();
    pages.snippets.items.clear();
    vault.sync_from_ui_subpages(&pages).unwrap();
    drop(vault);

    let stored = serde_json::json!([
        "__compose_builtin_pwd", null, "__compose_builtin_ls", "", 2, "__compose_builtin_pwd", "  spaced  ",
    ]);
    let mut settings = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    settings.update_settings(|state| {
        state.extras.insert(PINS.into(), stored.clone());
    }).unwrap();
    let (test, _, mut ui) = window(&dir);
    ui.update(|_, cx| {
        assert_eq!(
            cx.global::<Library>().pins.as_ref().unwrap(),
            &["__compose_builtin_pwd", "__compose_builtin_ls", "  spaced  "],
        );
    });
    assert_eq!(SettingsRuntime::open_in_dir(dir.clone()).unwrap().settings().extras[PINS], stored);
    test.quit();
    std::fs::remove_dir_all(dir).unwrap();
}

#[::core::prelude::v1::test]
fn quick_snippets_share_pins_and_respect_execution_options_on_live_shell() {
    let root =
        std::env::temp_dir().join(format!("netcatty-quick-options-{}", uuid::Uuid::new_v4()));
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    // This fixture supplies its own ordered catalog in place of the first-launch samples.
    let mut pages = vault.to_ui_subpages();
    pages.snippets.items.clear();
    vault.sync_from_ui_subpages(&pages).unwrap();
    for id in ["local-fixture-first","local-fixture-second"] {
        add_local_fixture(&mut vault,id,&root);
    }
    let delayed = root.join("delayed");
    let edit = root.join("editable");
    let script = root.join("automation");
    let write = |path: &std::path::Path, text: &str| {
        format!("printf %s {text} >> {}", path.file_name().unwrap().to_str().unwrap())
    };
    let js = format!(
        "await terminal.sendLine({});",
        serde_json::json!(write(&script, "ok"))
    );
    for snippet in [
        serde_json::json!({"id":"a","label":"A","command":write(&edit,"edit"),"noAutoRun":true}),
        serde_json::json!({"id":"b","label":"B","command":format!("{}\n{}",write(&delayed,"one"),write(&delayed,"two")),"multiLineRunMode":"lineDelay"}),
        serde_json::json!({"id":"c","label":"C","command":js,"kind":"script","language":"javascript","targets":["different-host"]}),
        serde_json::json!({"id":"d","label":"D","command":js,"kind":"script","language":"javascript","targetsAllHosts":true}),
    ] {
        vault
            .create_snippet(serde_json::from_value(snippet).unwrap())
            .unwrap();
    }
    let (test, shell, mut ui) = window(&root);
    let open = |ui: &mut VisualTestContext, host:&str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.activate_vault_host(host.to_string(), w, cx);
                let sid = s
                    .workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .unwrap();
                let session = s.workspace_controller.sessions.get_session(&sid).unwrap();
                session.update(cx, |s, cx| {
                    s.compose.open = true;
                    cx.notify();
                });
                session
            })
        })
    };
    let first = open(&mut ui,"local-fixture-first");
    let second = open(&mut ui,"local-fixture-second");
    let deadline=Instant::now()+Duration::from_secs(8);
    park_until(&mut ui, |cx| {
        let s=second.read(cx);
        let pins=s.compose.resolved_pinned_snippets();
        let ready=s.status==netcatty_terminal::SessionStatus::Connected && toolbar_context_ready(s,&root)
            && pins.iter().any(|row|row.id=="a") && cx.global::<Library>().pins.is_some();
        assert!(ready || Instant::now()+Duration::from_millis(25)<deadline,
            "toolbar startup: status={:?} cwd={:?} home={:?} revision={} idle={} pins={:?} library={:?} expected={:?} readiness={:?}",
            s.status,s.cwd,s.compose.cwd_home,s.compose.context_revision,s.engine.idle_prompt_visible(),pins.iter().map(|p|&p.id).collect::<Vec<_>>(),cx.global::<Library>().pins,root,s.engine.shell_prompt_readiness(true,0));
        ready
    });
    gesture(&mut ui, "quick-snippet-a", MouseButton::Left, true);
    let (source_output,other_output)=ui.update(|_,cx|{
        let sessions=&shell.read(cx).workspace_controller.sessions;
        let get=|session:&Entity<netcatty_terminal::TerminalSessionEntity>|sessions.get_script_output_buffer(&session.read(cx).session_id).unwrap();
        (get(&second),get(&first))
    });
    // The terminal output stream is independent of line wrapping and the user’s shell themes.
    let deadline=Instant::now()+Duration::from_secs(8);
    loop {
        let observed=source_output.read_tail(4096);
        if observed.contains("printf %s edit >> editable"){break;}
        ui.cx.background_executor.advance_clock(Duration::from_millis(10));
        ui.run_until_parked();
        ui.update(|w,cx|{
            w.render_frame(cx);
            assert!(Instant::now()<deadline,"Shift click did not reach the active shell. Echo={observed:?}, other pane={:?}, compose draft={:?}, visible={:?}",other_output.read_tail(1024),second.read(cx).compose.draft,second.read(cx).screen_snapshot_text(10));
        });
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!other_output.read_tail(4096).contains("printf %s edit"));
    assert!(!edit.exists());
    ui.update(|_, cx| {
        second.update(cx, |s, cx| {
            s.send_input_local_only(bytes::Bytes::from_static(b"\r"), cx)
        })
    });
    park_until(&mut ui, |_| {
        std::fs::read_to_string(&edit).ok().as_deref() == Some("edit")
    });
    gesture(&mut ui, "quick-snippet-b", MouseButton::Left, true);
    park_until(&mut ui, |_| {
        std::fs::read_to_string(&delayed).ok().as_deref() == Some("onetwo")
    });
    gesture(&mut ui, "quick-snippet-c", MouseButton::Left, true);
    assert!(!script.exists());
    assert!(ui.update(|_, cx| second.read(cx).compose.context_notice.is_some()));
    // Both clicks are direct user actions, independent of the AI permission mode.
    let mut previous = None;
    for (mode, expected) in [
        (AiPermissionMode::Observer, "ok"),
        (AiPermissionMode::Confirm, "okok"),
    ] {
        ui.update(|_, cx| {
            shell.update(cx, |s, _| s.side_panel_state.ai.permission_mode = mode)
        });
        gesture(&mut ui, "quick-snippet-d", MouseButton::Left, true);
        let run_id = ui.read(|cx| {
            let runs = &shell.read(cx).side_panel_state.scripts.runs;
            assert_eq!(runs.len(), 1 + usize::from(previous.is_some()));
            let run = &runs[0];
            assert_eq!(run.snippet_id, "d");
            assert_eq!(run.session_id, second.read(cx).session_id);
            assert_ne!(previous.as_ref(), Some(&run.id));
            run.id.clone()
        });
        park_until(&mut ui, |cx| {
            let runs = &shell.read(cx).side_panel_state.scripts.runs;
            runs.iter().any(|r| r.id == run_id && r.status == UiScriptRunStatus::Completed)
                && std::fs::read_to_string(&script).ok().as_deref() == Some(expected)
        });
        previous = Some(run_id);
    }
    for id in [
        "quick-unpin-a",
        "quick-unpin-b",
        "quick-unpin-c",
        "quick-unpin-d",
    ] {
        click(&mut ui, id);
    }
    park_until(&mut ui, |cx| {
        first.read(cx).compose.resolved_pinned_snippets().is_empty()
            && second
                .read(cx)
                .compose
                .resolved_pinned_snippets()
                .is_empty()
    });
    assert_eq!(
        SettingsRuntime::open_in_dir(root.clone())
            .unwrap()
            .settings()
            .extras[PINS],
        serde_json::json!([])
    );
    test.quit();
    let (test, _, mut ui) = window(&root);
    ui.update(|_, cx| assert_eq!(cx.global::<Library>().pins, Some(vec![])));
    test.quit();
    std::fs::remove_dir_all(root).unwrap();
}
