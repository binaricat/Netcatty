use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use std::time::{Duration, Instant};
fn right(ui: &mut VisualTestContext, id: &'static str) {
    let position = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    right_at(ui, position);
}
fn right_at(ui: &mut VisualTestContext, position: Point<Pixels>) {
    ui.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
}
#[track_caller]
fn until(ui: &mut VisualTestContext, mut condition: impl FnMut(&App) -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(15));
        ui.run_until_parked();
        if ui.update(|w, cx| {
            w.render_frame(cx);
            condition(cx)
        }) {
            break;
        }
        assert!(Instant::now() < limit, "window did not settle");
        std::thread::sleep(Duration::from_millis(12));
    }
}
#[cfg(windows)]
#[::core::prelude::v1::test]
fn recorded_library_shortcut_runs_only_in_the_focused_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"shortcut-local", "label":"Shortcut", "hostname":"localhost", "protocol":"local",
        "localShell":"cmd.exe", "localShellArgs":["/D", "/Q"],
        "localStartDir":root
    })).unwrap()).unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root);
    let workspace = ui.update(|w, cx| shell.update(cx, |s, cx| {
        w.activate_window();
        s.activate_vault_host("shortcut-local".into(), w, cx);
        s.on_split_action(true, cx);
        s.workspace_controller.get_workspace(&s.active_tab_id).unwrap()
    }));
    until(&mut ui, |cx| workspace.read(cx).panes.len() == 2);
    let ids = ui.read(|cx| workspace.read(cx).panes.keys().cloned().collect::<Vec<_>>());
    let probe = |ui: &mut VisualTestContext, stage: &str| {
        for (i, id) in ids.iter().enumerate() {
            let session = ui.read(|cx| workspace.read(cx).panes[id].read(cx).session.clone());
            let deadline = Instant::now() + Duration::from_secs(9);
            let expected = format!("{stage}-pane{i}");
            let mut sent = false;
            until(ui, |cx| {
                let s = session.read(cx);
                assert!(Instant::now() < deadline, "{expected}: sent={sent}, status={:?}, screen={:?}",
                    s.status, s.screen_snapshot_text(300));
                s.status == SessionStatus::Connected
            });
            // Only cmd's expansion can produce the receipt, never the echoed input.
            ui.update(|_, cx| session.update(cx, |s, cx| {
                let input = format!("set NC_PANE=pane{i}\recho {stage}-%NC_PANE%\r");
                s.send_input_local_only(input.into(), cx);
            }));
            sent = true;
            until(ui, |cx| {
                let s = session.read(cx);
                let text = s.screen_snapshot_text(300);
                assert!(Instant::now() < deadline, "{expected}: sent={sent}, status={:?}, screen={text:?}", s.status);
                text.lines().any(|line| line.trim() == expected)
            });
            eprintln!("{expected}: connected, receipt confirmed");
        }
    };
    probe(&mut ui, "READY450A");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.new_library_command("echo RUN450A-%NC_PANE%".into(), w, cx));
        w.render_frame(cx);
        UiInputRegistry::set_value("sp.library.command.name", "Focused receipt", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "sp-library-record-shortcut");
    ui.simulate_keystrokes("alt-shift-q");
    click(&mut ui, "sp-library-save");
    ui.read(|cx| {
        let disk = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let saved = disk.payload().snippets.iter().find(|s| s.label == "Focused receipt").unwrap();
        assert_eq!(saved.command, "echo RUN450A-%NC_PANE%");
        assert!(saved.shortkey.as_deref().is_some_and(|key| key.ends_with('Q')));
        eprintln!("reopened shortcut: {:?}", saved.shortkey);
    });
    for (index, id) in ids.iter().enumerate() {
        ui.update(|w, cx| {
            workspace.update(cx, |ws, cx| ws.set_focused(id.clone(), cx));
            workspace.read(cx).panes[id].read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("alt-shift-q");
        // A receipt behind the shortcut on both PTYs rules out a slow background write.
        probe(&mut ui, &format!("END450A{index}"));
        ui.read(|cx| {
            for (i, key) in ids.iter().enumerate() {
                let text = workspace.read(cx).panes[key].read(cx).session.read(cx).screen_snapshot_text(300);
                let expected = format!("RUN450A-pane{i}");
                let runs = text.lines().filter(|line| line.trim() == expected).count();
                eprintln!("focus={index}, pane={i}, executions={runs}");
                assert_eq!(runs, usize::from(i <= index), "focus={index}, pane={i}: {text:?}");
            }
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn side_library_context_runs_edits_copies_and_confirms_deletion_on_live_shells() {
    let root = std::env::temp_dir().join(format!("netcatty-row-menu-{}", uuid::Uuid::new_v4()));
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let rc = root.join("fixture.bashrc");
    std::fs::write(&rc, "HISTFILE=/dev/null\nPS1='test$ '\n").unwrap();
    let host = serde_json::from_value(serde_json::json!({
        "id":"library-local","label":"menu shell","hostname":"localhost","protocol":"local",
        "localShell":"/bin/bash","localShellArgs":["--noprofile","--rcfile",rc,"-i"],
        "localStartDir":root
    })).unwrap();
    vault.upsert_host(host).unwrap();
    let command = "echo {{word}}-$$ >> deliveries";
    let script = "await terminal.sendLine('echo $$ >> scripts');";
    for row in [
        serde_json::json!({"id":"library-command","label":"Local command","command":command}),
        serde_json::json!({"id":"library-script","label":"Automation","command":script,"kind":"script","language":"javascript","targetsAllHosts":true}),
    ] {
        vault
            .create_snippet(serde_json::from_value(row).unwrap())
            .unwrap();
    }
    let (test, shell, mut ui) = window(&root);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("library-local".into(), w, cx);
            s.on_split_action(true, cx);
            s.side_panel_state.open_tool(SidePanelTool::Scripts);
            cx.notify();
        })
    });
    let started = Instant::now();

    until(&mut ui, |cx| {
        let shell = shell.read(cx);
        let ws = shell
            .workspace_controller
            .get_workspace(&shell.active_tab_id)
            .unwrap();
        if started.elapsed() > Duration::from_secs(8) {
            for view in ws.read(cx).panes.values() {
                let session = view.read(cx).session.read(cx);
                eprintln!("fixture status {:?}, readiness {:?}, screen {:?}",session.status,session.engine.shell_prompt_readiness(true,0),session.screen_snapshot_text(128));
            }
            panic!("expected both local prompts");
        }
        ws.read(cx).panes.len() == 2
            && ws
                .read(cx)
                .panes
                .values()
                .all(|v| v.read(cx).session.read(cx).engine.idle_prompt_visible())
    });
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    let row = ui.debug_bounds("script-row-library-command").unwrap();
    ui.simulate_mouse_move(point(px(2.), px(2.)), None, Default::default());
    ui.run_until_parked();
    ui.update(|w,cx| w.render_frame(cx));
    ui.simulate_mouse_move(row.center(), None, Default::default());
    for _ in 0..12 {
        ui.update(|w,cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(80));
        ui.run_until_parked();
        if ui.debug_bounds("script-library-command-tooltip").is_some() { break; }
    }
    ui.update(|w,cx| w.render_frame(cx));
    assert!(ui.debug_bounds("script-library-command-tooltip").is_some(), "hover target {:?}, window state {:?}",row,
        ui.update(|w,_| (w.mouse_position(),w.is_window_active(),w.painted_quads().len())));
    ui.simulate_mouse_move(point(px(1.), px(1.)), None, Default::default());
    ui.run_until_parked();
    click(&mut ui, "sp-scripts-btn-new-snip");
    ui.update(|w, cx| {
        let owner = w.window_handle().window_id();
        assert!(shell.read(cx).script_library.command.as_ref().is_some_and(|(item, new)| *new && item.command.is_empty()));
        assert!(UiInputRegistry::value(owner, "sp.library.command.name", cx).is_empty());
        assert!(shell.read(cx).script_library.editor.as_ref().unwrap().value(owner,cx).is_empty());
    });
    click(&mut ui, "sp-library-cancel");
    let viewport = ui.update(|w, _| w.viewport_size());
    for height in [viewport.height, px(340.)] {
        ui.simulate_resize(size(viewport.width, height));
        ui.update(|w, cx| w.render_frame(cx));
        if height == px(340.) {
            // The footer clips the last row in short windows.
            let position = ui.debug_bounds("script-row-library-command").unwrap().center();
            ui.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
                ..Default::default()
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        for (row_id, body, is_script) in [
            ("script-row-library-command", command, false),
            ("script-row-library-script", script, true),
        ] {
            for from_left in [true, false] {
                // Let the preceding Copy notification leave the next click target.
                ui.run_until_parked();
                ui.cx.background_executor.advance_clock(Duration::from_millis(3001));
                ui.run_until_parked();
                ui.update(|w, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                    w.render_frame(cx);
                });
                let row = ui.debug_bounds(row_id).unwrap();
                let x = if from_left { row.left() + px(8.) } else { row.right() - px(8.) };
                let pointer = point(x, row.center().y.round());
                right_at(&mut ui, pointer);
                let menu = ui.debug_bounds("sp-row-menu").unwrap_or_else(|| panic!("no menu {row_id} at {pointer:?} {row:?} height {height:?}"));
                let right = pointer.x + px(2.);
                let left = if right + menu.size.width + px(12.) <= viewport.width {
                    right
                } else {
                    pointer.x - px(2.) - menu.size.width
                };
                let top = pointer.y.min(height - px(12.) - menu.size.height);
                assert_eq!(
                    menu.origin, point(left, top),
                    "row={row:?}, pointer={pointer:?}, menu={menu:?}"
                );
                assert_eq!(ui.debug_bounds("sp-run-sequential").is_some(), is_script);
                click(&mut ui, "sp-copy-row");
                let copied = ui.update(|_, cx| cx.read_from_clipboard().and_then(|v| v.text()));
                assert_eq!(copied.as_deref(), Some(body), "{row_id} at {pointer:?}, menu {menu:?}");
                assert!(ui.debug_bounds("sp-row-menu").is_none(), "{row_id} at {pointer:?}");
            }
        }
    }
    ui.simulate_resize(viewport);
    ui.update(|w, cx| w.render_frame(cx));
    // A focused command may answer a sensitive prompt, but Run All must skip it.
    let focused = ui.read(|cx| {
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let ws = ws.read(cx);
        ws.panes[&ws.focused_session_id].read(cx).session.clone()
    });
    ui.read(|cx| focused.read(cx).engine.set_explicit_sensitive_input(true));
    click(&mut ui, "script-row-library-command");
    click(&mut ui, "quick-variable-word");
    ui.simulate_input("private");
    click(&mut ui, "quick-confirm");
    until(&mut ui, |_| root.join("deliveries").exists());
    right(&mut ui, "script-row-library-command");
    click(&mut ui, "sp-run-all");
    click(&mut ui, "quick-variable-word");
    ui.simulate_input("peer");
    click(&mut ui, "quick-confirm");
    until(&mut ui, |_| std::fs::read_to_string(root.join("deliveries"))
        .is_ok_and(|s| s.lines().any(|line| line.starts_with("peer-"))));
    ui.read(|cx| focused.read(cx).engine.set_explicit_sensitive_input(false));
    right(&mut ui, "script-row-library-command");
    click(&mut ui, "sp-run-all");
    click(&mut ui, "quick-variable-word");
    ui.simulate_keystrokes(crate::shell::ui_test_support::SELECT_ALL);
    ui.simulate_input("proof");
    click(&mut ui, "quick-confirm");
    until(&mut ui, |_| {
        std::fs::read_to_string(root.join("deliveries")).is_ok_and(|s| {
            s.lines()
                .filter(|l| l.starts_with("proof-"))
                .collect::<BTreeSet<_>>()
                .len()
                == 2
        })
    });
    let receipts = std::fs::read_to_string(root.join("deliveries")).unwrap();
    let lines = receipts.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 4, "{receipts}");
    assert_ne!(lines[0].strip_prefix("private-").unwrap(), lines[1].strip_prefix("peer-").unwrap());
    right(&mut ui, "script-row-library-command");
    click(&mut ui, "sp-edit-row");
    ui.update(|w, cx| {
        UiInputRegistry::set_value("sp.library.command.name", "Renamed", w, cx);

        w.render_frame(cx);
    });
    click(&mut ui, "snippet-expand-command");
    ui.update(|w,cx| { w.simulate_next_frame(cx); w.render_frame(cx); });
    click(&mut ui, "snippet-command-surface");
    ui.simulate_keystrokes(crate::shell::ui_test_support::SELECT_ALL);
    ui.simulate_input("pwd");
    ui.run_until_parked();
    click(&mut ui,"snippet-close-command");
    assert!(ui.debug_bounds("sp-library-edit-command").is_some());
    click(&mut ui, "sp-library-record-shortcut");
    ui.simulate_keystrokes("alt-shift-q");
    click(&mut ui, "sp-library-noauto");
    click(&mut ui, "sp-library-save");
    let disk = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let updated = disk
        .payload()
        .snippets
        .iter()
        .find(|s| s.id == "library-command")
        .unwrap();
    assert!(updated
        .shortkey
        .as_deref()
        .is_some_and(|shortcut| shortcut.ends_with('Q')));
    assert_eq!(
        (
            &updated.label[..],
            &updated.command[..],
            updated.no_auto_run
        ),
        ("Renamed", "pwd", Some(true))
    );
    right(&mut ui, "script-row-library-script");
    click(&mut ui, "sp-run-sequential");
    until(&mut ui, |cx| {
        std::fs::read_to_string(root.join("scripts"))
            .is_ok_and(|s| s.lines().collect::<BTreeSet<_>>().len() == 2)
            && shell
                .read(cx)
                .side_panel_state
                .scripts
                .runs
                .iter()
                .filter(|r| r.status == UiScriptRunStatus::Completed)
                .count()
                == 2
    });
    right(&mut ui, "script-row-library-script");
    click(&mut ui, "sp-edit-row");
    assert!(ui.debug_bounds("quick-script-save").is_some());
    click(&mut ui, "quick-script-close");
    click(&mut ui, "sp-scripts-btn-select");
    click(&mut ui, "script-row-library-script");
    click(&mut ui, "sp-scripts-bulk-del");
    click(&mut ui, "sp-library-cancel");
    assert!(ui.debug_bounds("script-row-library-script").is_some());
    // This host binding is written after the original window rendered its deletion choices.
    let mut other = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let mut h = other.find_domain_host("library-local").unwrap().clone();
    h.login_script_id = Some("library-script".into());
    h.connect_script_ids = Some(vec!["keep".into(), "library-script".into()]);
    other.upsert_host(h).unwrap();
    click(&mut ui, "sp-scripts-bulk-del");
    click(&mut ui, "sp-library-confirm");
    right(&mut ui, "script-row-library-command");
    click(&mut ui, "sp-delete-row");
    assert!(ui.debug_bounds("sp-library-confirm").is_none());
    assert!(ui.debug_bounds("script-row-library-command").is_none());
    let reopened = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    assert!(reopened
        .payload()
        .snippets
        .iter()
        .all(|s| s.id != "library-script"));
    let host = reopened.find_domain_host("library-local").unwrap();
    assert!(host.login_script_id.is_none());
    assert_eq!(host.connect_script_ids.as_ref().unwrap(), &["keep"]);
    test.quit();
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn quick_command_expand_resize_escape_and_save_keep_multiline_draft_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
    let open = |ui: &mut VisualTestContext, text: &str| ui.update(|w,cx| {
        shell.update(cx, |s,cx| s.new_library_command(text.into(), w,cx));
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        w.render_frame(cx);
    });
    open(&mut ui, "echo initial");
    let grip=ui.debug_bounds("snippet-command-resize").unwrap().center();
    super::super::ui_test_support::drag_points(&mut ui,grip,grip+point(px(0.),px(40.)));
    assert_eq!(ui.debug_bounds("snippet-command-surface").unwrap().size.height,px(160.));
    click(&mut ui,"snippet-expand-command");
    ui.update(|w,cx|{w.simulate_next_frame(cx);w.render_frame(cx);});
    assert!(ui.debug_bounds("snippet-command-dialog").is_some());
    ui.simulate_keystrokes("escape");
    ui.update(|w,cx|w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-command-dialog").is_none());
    assert!(ui.debug_bounds("sp-library-edit-command").is_some());
    click(&mut ui, "sp-library-cancel");
    let command="  echo {{first}}\n  echo two  ";
    open(&mut ui,command);
    assert_eq!(ui.debug_bounds("snippet-command-surface").unwrap().size.height,px(160.));
    ui.update(|w,cx|{
        UiInputRegistry::set_value("sp.library.command.name","  Quick test  ",w,cx);
        UiInputRegistry::set_value("sp.library.command.package","  new/package  ",w,cx);
        w.render_frame(cx);
    });
    click(&mut ui,"snippet-expand-command");
    ui.update(|w,cx|{w.simulate_next_frame(cx);w.render_frame(cx);});
    ui.simulate_keystrokes("cmd-enter");
    ui.run_until_parked();
    ui.update(|w,cx|w.render_frame(cx));
    assert!(ui.debug_bounds("sp-library-edit-command").is_none());
    let vault=VaultRuntime::open_in_dir(dir.path().into(),true).unwrap();
    let item=vault.payload().snippets.iter().find(|v|v.label=="Quick test").unwrap();
    assert_eq!(item.command,command);
    assert_eq!(item.package.as_deref(),Some("new/package"));
    assert!(vault.payload().snippet_packages.iter().any(|v|v=="new/package"));
}
