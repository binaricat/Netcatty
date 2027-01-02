use super::*;

fn modified(
    ui: &mut VisualTestContext,
    id: &'static str,
    button: MouseButton,
    modifiers: Modifiers,
) {
    let position = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("Missing {id}"))
        .center();
    ui.simulate_event(MouseMoveEvent {
        position,
        modifiers,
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
    ui.run_until_parked();
    ui.update(|w, c| w.render_frame(c));
}
fn menu_click(ui: &mut VisualTestContext, id: &'static str) {
    for _ in 0..10 {
        let body = ui.debug_bounds("terminal-sftp-context-menu").unwrap();
        let target = ui
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("Missing menu command {id}"))
            .center();
        if body.contains(&target) {
            click(ui, id);
            return;
        }
        let shift = (body.center().y - target.y).clamp(px(-220.), px(220.));
        ui.simulate_event(ScrollEvent {
            position: body.center(),
            delta: ScrollDelta::Pixels(point(px(0.), shift)),
            ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, c| w.render_frame(c));
    }
    panic!("Menu item not reachable: {id}");
}
pub(super) fn drop_files(ui: &mut VisualTestContext, position: Point<Pixels>, paths: Vec<std::path::PathBuf>) {
    ui.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(paths.into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position });
    ui.simulate_event(FileDropEvent::Submit { position });
    ui.simulate_event(FileDropEvent::Ended);
    ui.run_until_parked();
}
#[::core::prelude::v1::test]
fn sidebar_remote_delete_retries_in_place() {
    remote_delete(false);
}

#[::core::prelude::v1::test]
fn sidebar_remote_delete_reopens_after_cancel() {
    remote_delete(true);
}

fn remote_delete(reopen: bool) {
    use crate::runtime::sftp_runtime::pause_tests::{DeleteDirectory, Target};
    use crate::shell::ui_test_support::offline_window;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.on_new_local_shell_action(&NewLocalShellAction, w, cx)));
    until(&mut ui, "terminal", |ui| ui.read(|cx| {
        let s = shell.read(cx);
        s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
            .and_then(|id| s.workspace_controller.sessions.get_session(&id))
            .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
    }));
    click(&mut ui, "terminal-toolbar-Sftp");
    until(&mut ui, "mounted sidebar", |ui| ui.read(|cx| {
        let files = &shell.read(cx).sidebar_files;
        files.active.as_ref().and_then(|id| files.tabs.get(id))
            .is_some_and(|tab| tab.attached && !tab.follow_loading)
    }));
    let dir = Arc::new(parking_lot::Mutex::new(DeleteDirectory::default()));
    for name in ["a", "b", "c", "keep"] {
        dir.lock().files.insert(format!("/lab/{name}"), name.as_bytes().to_vec());
    }
    let (ctrl, rt) = ui.read(|cx| (shell.read(cx).sftp_controller.clone(), TokioRuntime::handle(cx)));
    let key = "host:delete";
    rt.block_on(Target::for_delete(dir.clone()).connect(&ctrl, key));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let id = s.sidebar_files.active.clone().unwrap();
        let listing = s.sidebar_files.tabs.get_mut(&id).unwrap();
        listing.key = key.into();
        listing.remote_channel = Some(Arc::downgrade(&ctrl.session(key).unwrap()));
        let tab = s.sftp_state.sidebar.active_tab_mut().unwrap();
        tab.fs_key = key.into();
        tab.is_local = false;
        s.list_sidebar_directory(&id, "/lab".into(), cx);
    }));
    until(&mut ui, "SFTP listing", |ui| ui.debug_bounds("sp-sftp-entry-keep").is_some());
    click(&mut ui, "sp-sftp-entry-a");
    for row in ["sp-sftp-entry-b", "sp-sftp-entry-c"] {
        modified(&mut ui, row, MouseButton::Left, Modifiers { platform: true, ..Default::default() });
    }
    let selected = |ui: &mut VisualTestContext| ui.read(|cx| shell.read(cx).sftp_state.selected_paths(SftpPaneSide::Sidebar));
    let delete = |ui: &mut VisualTestContext| {
        modified(ui, "sp-sftp-entry-b", MouseButton::Right, Modifiers::default());
        menu_click(ui, "sp-sftp-ctx-delete");
    };
    assert_eq!(selected(&mut ui), ["/lab/a", "/lab/b", "/lab/c"]);
    delete(&mut ui);
    click(&mut ui, "sftp-delete-confirm");
    until(&mut ui, "second REMOVE denied", |ui| ui.read(|cx| matches!(
        &shell.read(cx).sftp_state.active_modal,
        Some(SftpModalState::DeleteConfirm { is_deleting: false, error: Some(_), .. })
    )));
    assert!(ui.debug_bounds("sp-sftp-entry-a").is_none());
    assert_eq!(selected(&mut ui), ["/lab/b", "/lab/c"]);
    {
        let mut peer = dir.lock();
        assert_eq!(peer.removes, ["/lab/a", "/lab/b"]);
        assert_eq!(peer.probes, ["/lab/a", "/lab/a", "/lab/b", "/lab/b"]);
        assert_eq!(peer.files.len(), 3);
        for name in ["b", "c", "keep"] {
            assert_eq!(peer.files[&format!("/lab/{name}")], name.as_bytes());
        }
        assert!(peer.files.insert("/lab/a".into(), b"replacement".to_vec()).is_none());
        peer.probes.clear();
    }
    // Refresh from the wire without navigating away or resetting the selection.
    let entries = rt.block_on(ctrl.list_dir(key, "/lab")).unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sidebar_listing_changed(key, "/lab", &entries);
            s.sftp_state.set_directory_entries(key, "/lab", entries);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-sftp-entry-a").is_some());
    assert_eq!(selected(&mut ui), ["/lab/b", "/lab/c"]);
    if reopen {
        click(&mut ui, "sftp-delete-cancel");
        assert!(ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none()));
        assert_eq!(selected(&mut ui), ["/lab/b", "/lab/c"]);
        delete(&mut ui);
    }
    ui.read(|cx| {
        let Some(SftpModalState::DeleteConfirm { targets, .. }) = &shell.read(cx).sftp_state.active_modal else { panic!("missing confirmation") };
        assert_eq!(targets.as_slice(), ["/lab/b", "/lab/c"]);
    });
    click(&mut ui, "sftp-delete-confirm");
    until(&mut ui, "retry finished", |ui| ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none()));
    assert!(selected(&mut ui).is_empty());
    assert!(ui.debug_bounds("sp-sftp-entry-a").is_some());
    assert!(ui.debug_bounds("sp-sftp-entry-keep").is_some());
    assert!(ui.debug_bounds("sp-sftp-entry-b").is_none() && ui.debug_bounds("sp-sftp-entry-c").is_none());
    let peer = dir.lock();
    assert_eq!(peer.removes, ["/lab/a", "/lab/b", "/lab/b", "/lab/c"]);
    assert_eq!(peer.probes, ["/lab/b", "/lab/b", "/lab/c", "/lab/c"]);
    assert_eq!(peer.files.len(), 2);
    assert_eq!(peer.files["/lab/a"], b"replacement");
    assert_eq!(peer.files["/lab/keep"], b"keep");
    drop(peer);
    app.quit();
}

#[::core::prelude::v1::test]
fn native_terminal_sidebar_tree_multiselect_context_and_external_drop() {
    let root = tempfile::tempdir().unwrap();
    // Exercise zsh's redraw across the 80-column PTY even with a short TMPDIR.
    let padding = 64usize.saturating_sub(root.path().join("home").as_os_str().len());
    let home = root.path().join(format!("home{}", "x".repeat(padding)));
    let from = root.path().join("source");
    for d in [&home.join("nested"), &from.join("folder")] {
        std::fs::create_dir_all(d).unwrap();
    }
    for (path, content) in [
        (home.join("nested/a.txt"), "alpha"),
        (home.join("b.txt"), "beta"),
        (home.join(".hidden"), "hidden"),
        (from.join("drop.txt"), "native file drop"),
        (from.join("folder/deep.txt"), "native directory drop"),
    ] {
        std::fs::write(path, content).unwrap();
    }
    let (app, shell, mut ui) = window(&root.path().join("profile"));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_controller.register_session(
                LOCAL_FS_KEY,
                "local",
                Arc::new(netcatty_transport::sftp::LocalFsSession::new(Some(
                    home.clone(),
                ))),
            );
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|prefs| {
                    prefs.sftp_default_view_mode = "tree".into();
                    prefs.sftp_show_hidden_files = false;
                })
                .unwrap();
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        })
    });
    until(&mut ui, "local shell", |ui| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        })
    });
    click(&mut ui, "terminal-toolbar-Sftp");
    until(&mut ui, "initial root", |ui| {
        ui.debug_bounds("sp-sftp-entry-nested").is_some()
    });
    let terminal = ui.update(|_, cx| {
        let s = shell.read(cx);
        let id = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        s.workspace_controller.sessions.get_session(&id).unwrap()
    });
    let terminal_focused = |ui: &mut VisualTestContext| ui.update(|w, cx| {
        let s = shell.read(cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let id = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
        workspace.read(cx).panes[&id].read(cx).focus_handle.is_focused(w)
    });
    // Use a deterministic prompt in the isolated local shell, then verify the
    // terminal's actual working directory and inserted filename through the PTY.
    ui.update(|_, cx| {
        terminal.update(cx, |t, cx| {
            t.send_input(bytes::Bytes::from_static(b"PS1='netcatty$ '\r"), cx)
        })
    });
    until(&mut ui, "test shell prompt", |ui| {
        ui.update(|_, cx| terminal.read(cx).ready_for_context_command())
    });
    let center = ui.debug_bounds("terminal-file-drop-target").unwrap().center();
    let first = from.join("desk 'one.txt");
    let second = from.join("second.txt");
    std::fs::write(&first, b"first!").unwrap();
    std::fs::write(&second, b"second!").unwrap();
    ui.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    ui.simulate_keystrokes("c a t space");
    until(&mut ui, "shell waiting for drop", |ui| ui.update(|_,cx|terminal.read(cx).engine.completion_line().is_some_and(|(s,_,_)|s=="cat ")));
    ui.update(|w, _| assert!(w.last_input_was_keyboard()));
    ui.simulate_event(FileDropEvent::Entered { position:center, paths:ExternalPaths(vec![home.join("b.txt")].into()) });
    ui.simulate_event(FileDropEvent::Pending { position:center });
    ui.simulate_event(FileDropEvent::Exited);
    ui.simulate_event(FileDropEvent::Ended);
    ui.run_until_parked();
    ui.update(|_,cx| assert_eq!(terminal.read(cx).engine.completion_line().unwrap().0,"cat "));
    drop_files(&mut ui, center, vec![first.clone(),first,second]);
    let receipt=root.path().join("desktop-insert");
    assert!(!receipt.exists());
    let redirect=format!(" > '{}'\r",receipt.display());
    ui.update(|_,cx|terminal.update(cx,|t,cx|t.send_input(bytes::Bytes::from(redirect),cx)));
    until(&mut ui, "native drop inserted two literal paths once into the real shell", |_|std::fs::read(&receipt).is_ok_and(|bytes|bytes==b"first!second!"));
    until(&mut ui, "ready after desktop drop", |ui|ui.update(|_,cx|terminal.read(cx).ready_for_context_command()));
    modified(
        &mut ui,
        "sp-sftp-entry-nested",
        MouseButton::Right,
        Modifiers::default(),
    );
    let mut prefs = netcatty_domain::models::AppSettings::default();
    prefs.extras.insert("hotkeyScheme".into(), "pc".into());
    prefs.custom_key_bindings.insert(
        "sftp-open".into(),
        serde_json::from_value(serde_json::json!({"pc":"Ctrl + O"})).unwrap(),
    );
    let publish = |ui: &mut VisualTestContext| ui.update(|w, cx| {
        crate::chrome::sftp::shortcuts::FileShortcuts::publish(Some(&prefs), cx);
        w.render_frame(cx);
    });
    publish(&mut ui);
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-open-Ctrl+O").is_some());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-rename-F2").is_some());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-delete-Delete").is_some());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-refresh-F5").is_none());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-new-folder-Ctrl+Shift+N").is_none());
    assert!(ui.debug_bounds("sp-sftp-ctx-cd").is_some());
    assert!(ui.debug_bounds("sp-sftp-ctx-upload-files").is_none());
    assert!(ui.debug_bounds("sp-sftp-ctx-upload-folder").is_none());
    menu_click(&mut ui, "sp-sftp-ctx-cd");
    assert!(terminal_focused(&mut ui), "successful directory change returns focus");
    until(&mut ui, "cd command completed", |ui| {
        ui.update(|_, cx| terminal.read(cx).ready_for_context_command())
    });
    let output = root.path().join("shell-cwd");
    let check = format!("pwd > '{}'\r", output.display());
    ui.update(|_, cx| terminal.update(cx, |t, cx| t.send_input(bytes::Bytes::from(check), cx)));
    until(&mut ui, "working directory from shell", |_| {
        std::fs::read_to_string(&output).is_ok_and(|v| {
            std::fs::canonicalize(v.trim()).ok() == std::fs::canonicalize(home.join("nested")).ok()
        })
    });
    until(&mut ui, "ready for sidebar background action", |ui| {
        ui.update(|_, cx| terminal.read(cx).ready_for_context_command())
    });
    let list = ui.debug_bounds("sftp-file-list-sidebar").unwrap();
    let blank = point(list.center().x, list.bottom() - px(12.));
    ui.simulate_mouse_down(blank, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(blank, MouseButton::Right, Modifiers::default());
    menu_click(&mut ui, "sp-sftp-ctx-cd");
    assert!(terminal_focused(&mut ui), "successful directory change returns focus");
    until(&mut ui, "background cd command completed", |ui| {
        ui.update(|_, cx| terminal.read(cx).ready_for_context_command())
    });
    let background_cwd = root.path().join("sidebar-background-cwd");
    let check = format!("pwd > '{}'\r", background_cwd.display());
    ui.update(|_, cx| {
        terminal.update(cx, |t, cx| t.send_input(bytes::Bytes::from(check), cx))
    });
    until(&mut ui, "background cd uses the sidebar's current directory", |_| {
        std::fs::read_to_string(&background_cwd).is_ok_and(|v| {
            std::fs::canonicalize(v.trim()).ok() == std::fs::canonicalize(&home).ok()
        })
    });
    until(&mut ui, "ready to insert path", |ui| {
        ui.update(|_, cx| terminal.read(cx).ready_for_context_command())
    });
    // An unsafe draft must not receive a path or a directory command.
    ui.update(|_, cx| {
        terminal.update(cx, |t, cx| t.send_input(bytes::Bytes::from_static(b"cat \""), cx))
    });
    until(&mut ui, "unclosed quote echoed", |ui| {
        ui.read(|cx| terminal.read(cx).engine.completion_line().is_some_and(|(s, _, _)| s == "cat \""))
    });
    modified(&mut ui, "sp-sftp-entry-nested", MouseButton::Right, Modifiers::default());
    menu_click(&mut ui, "sp-sftp-ctx-cd");
    modified(&mut ui, "sp-sftp-entry-b.txt", MouseButton::Right, Modifiers::default());
    assert!(ui.debug_bounds("sp-sftp-ctx-cd").is_none());
    menu_click(&mut ui, "sp-sftp-ctx-insert-path");
    assert!(!terminal_focused(&mut ui), "blocked path insertion must not take focus");
    let warning = ui.read(|cx| crate::chrome::i18n::Messages::current(cx)
        .text("sftp.terminal.insertBlockedUnsafeQuote").to_owned());
    let toast = ToastHub::global().snapshot().into_iter()
        .find(|item| item.message == warning).expect("localized unsafe draft warning");
    assert_eq!(toast.kind, crate::chrome::overlays::ToastKind::Warning);
    assert_eq!(toast.title.as_deref(), Some("SFTP"));
    ToastHub::global().dismiss(&toast.id);
    ui.update(|_, cx| {
        terminal.update(cx, |t, cx| {
            assert_eq!(t.engine.completion_line().unwrap().0, "cat \"");
            t.send_input(bytes::Bytes::from_static(b"\x03"), cx);
        })
    });
    until(&mut ui, "ready after clearing unsafe draft", |ui| {
        ui.read(|cx| terminal.read(cx).ready_for_context_command())
    });
    ui.update(|_, cx| {
        terminal.update(cx, |t, cx| {
            t.send_input(bytes::Bytes::from_static(b"cat "), cx)
        })
    });
    until(&mut ui, "draft echoed", |ui| {
        ui.update(|_, cx| {
            terminal
                .read(cx)
                .engine
                .completion_line()
                .is_some_and(|(draft, _, _)| draft == "cat ")
        })
    });
    modified(
        &mut ui,
        "sp-sftp-entry-b.txt",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(&mut ui, "sp-sftp-ctx-insert-path");
    assert!(terminal_focused(&mut ui), "typing can continue in the original shell draft");
    until(&mut ui, "path inserted without submission", |ui| {
        ui.update(|_, cx| {
            terminal
                .read(cx)
                .engine
                .completion_line()
                .is_some_and(|(draft, _, _)| {
                    draft.starts_with("cat ") && draft.contains("/b.txt") && draft.ends_with(' ')
                })
        })
    });
    let saved = root.path().join("shell-insert");
    let tail = format!("> '{}'\r", saved.display());
    ui.update(|_, cx| terminal.update(cx, |t, cx| t.send_input(bytes::Bytes::from(tail), cx)));
    until(&mut ui, "inserted path read exact file", |_| {
        std::fs::read(&saved).is_ok_and(|b| b == b"beta")
    });
    assert!(ui.debug_bounds("sp-sftp-entry-a.txt").is_none());
    let (peer_app, peer, mut peer_ui) = window(&root.path().join("profile"));
    let mut set_peer_behavior = |behavior: &str| {
        peer_ui.update(|_, cx| {
            peer.update(cx, |s, _| {
                s.settings_runtime
                    .as_mut()
                    .unwrap()
                    .update_settings(|prefs| prefs.sftp_tree_double_click_behavior = behavior.into())
                    .unwrap();
            })
        });
    };
    set_peer_behavior("expand");
    double(&mut ui, "sp-sftp-entry-nested");
    until(&mut ui, "peer setting expands mounted tree", |ui| {
        ui.debug_bounds("sp-sftp-entry-a.txt").is_some()
    });
    assert!(ui.update(|_, cx| shell.read(cx).side_panel_state.sftp.cwd == home.to_string_lossy()));
    double(&mut ui, "sp-sftp-entry-nested");
    until(&mut ui, "second double click collapses in place", |ui| {
        ui.debug_bounds("sp-sftp-entry-a.txt").is_none()
    });
    click(&mut ui, "sftp-tree-exp-sidebar-0");
    until(&mut ui, "expand", |ui| {
        ui.debug_bounds("sp-sftp-entry-a.txt").is_some()
    });
    click(&mut ui, "sp-sftp-entry-a.txt");
    modified(
        &mut ui,
        "sp-sftp-entry-b.txt",
        MouseButton::Left,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    let selected = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .sftp_state
                .selected_paths(SftpPaneSide::Sidebar)
        })
    };
    // The tree's Shift-click spans only siblings of the target. Add a
    // file from another parent explicitly, as in SftpPaneTreeView.
    assert_eq!(selected(&mut ui), [home.join("b.txt").to_str().unwrap()]);
    modified(
        &mut ui,
        "sp-sftp-entry-a.txt",
        MouseButton::Left,
        Modifiers { platform: true, ..Default::default() },
    );
    assert_eq!(selected(&mut ui).len(), 2);
    modified(
        &mut ui,
        "sp-sftp-entry-b.txt",
        MouseButton::Right,
        Modifiers::default(),
    );
    assert_eq!(selected(&mut ui).len(), 2);
    publish(&mut ui);
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-open-Ctrl+O").is_none());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-rename-F2").is_none());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-delete-Delete").is_some());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-new-folder-Ctrl+Shift+N").is_some());
    let delete = ui.debug_bounds("sp-sftp-ctx-delete").unwrap();
    let refresh = ui.debug_bounds("sp-sftp-ctx-refresh").unwrap();
    assert!(refresh.top() - delete.bottom() >= px(8.0));
    // The visible tree lists nested/a before b, but the user selected b first.
    menu_click(&mut ui, "sp-sftp-ctx-delete");
    ui.read(|cx| {
        let Some(SftpModalState::DeleteConfirm { targets, .. }) =
            &shell.read(cx).sftp_state.active_modal else { panic!("missing tree delete dialog") };
        assert_eq!(targets, &[
            home.join("b.txt").display().to_string(),
            home.join("nested/a.txt").display().to_string(),
        ]);
    });
    click(&mut ui, "sftp-delete-cancel");
    ui.update(|_, cx| crate::chrome::sftp::shortcuts::FileShortcuts::publish(None, cx));
    modified(
        &mut ui,
        "sp-sftp-entry-b.txt",
        MouseButton::Right,
        Modifiers::default(),
    );
    click(&mut ui, "sp-sftp-ctx-duplicate");
    until(&mut ui, "copied both paths to their own parents", |ui| {
        ui.debug_bounds("sp-sftp-entry-a (copy).txt").is_some()
            && ui.debug_bounds("sp-sftp-entry-b (copy).txt").is_some()
            && std::fs::read(home.join("nested/a (copy).txt")).is_ok_and(|b| b == b"alpha")
            && std::fs::read(home.join("b (copy).txt")).is_ok_and(|b| b == b"beta")
    });
    modified(
        &mut ui,
        "sp-sftp-entry-a.txt",
        MouseButton::Right,
        Modifiers::default(),
    );
    click(&mut ui, "sp-sftp-ctx-copy-path");
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .as_deref(),
        Some(home.join("nested/a.txt").to_str().unwrap())
    );
    click(&mut ui, "sftp-tree-exp-sidebar-0");
    until(&mut ui, "collapse", |ui| {
        ui.debug_bounds("sp-sftp-entry-a.txt").is_none()
    });
    let folder_row = ui.debug_bounds("sp-sftp-entry-nested").unwrap().center();
    ui.simulate_keystrokes("escape");
    ui.update(|w, _| assert!(w.last_input_was_keyboard()));
    drop_files(
        &mut ui,
        folder_row,
        vec![from.join("drop.txt"), from.join("folder")],
    );
    until(&mut ui, "drop on nested directory", |_| {
        std::fs::read(home.join("nested/drop.txt")).is_ok_and(|v| v == b"native file drop")
            && std::fs::read(home.join("nested/folder/deep.txt"))
                .is_ok_and(|v| v == b"native directory drop")
    });
    assert!(!home.join("drop.txt").exists());
    let file_row = ui.debug_bounds("sp-sftp-entry-b.txt").unwrap().center();
    drop_files(&mut ui, file_row, vec![from.join("drop.txt")]);
    until(&mut ui, "file row drop uses its pane", |ui| {
        ui.debug_bounds("sp-sftp-entry-drop.txt").is_some()
    });
    assert_eq!(
        std::fs::read(home.join("drop.txt")).unwrap(),
        b"native file drop"
    );
    click(&mut ui, "sp-sftp-more");
    click(&mut ui, "sp-sftp-hidden");
    until(&mut ui, "hidden files", |ui| {
        ui.debug_bounds("sp-sftp-entry-.hidden").is_some()
    });
    click(&mut ui, "sp-sftp-view");
    assert!(ui.debug_bounds("sftp-tree-exp-sidebar-0").is_none());
    click(&mut ui, "sp-sftp-entry-b.txt");
    modified(
        &mut ui,
        "sp-sftp-entry-drop.txt",
        MouseButton::Left,
        Modifiers {
            platform: true,
            ..Default::default()
        },
    );
    assert_eq!(selected(&mut ui).len(), 2);
    click(&mut ui, "sp-sftp-more");
    click(&mut ui, "sp-sftp-download-sel");
    let downloads = root.path().join("download");
    std::fs::create_dir(&downloads).unwrap();
    for name in ["b.txt", "drop.txt"] {
        until(&mut ui, "selected file save panel", |_| app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| Some(downloads.join(name)));
    }
    until(&mut ui, "all selected downloads", |_| {
        std::fs::read(downloads.join("b.txt")).is_ok_and(|b| b == b"beta")
            && std::fs::read(downloads.join("drop.txt")).is_ok_and(|b| b == b"native file drop")
    });
    modified(
        &mut ui,
        "sp-sftp-entry-b.txt",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(&mut ui, "sp-sftp-ctx-open-with");
    until(&mut ui, "file opener shown", |ui| {
        ui.debug_bounds("file-opener-cancel-btn").is_some()
    });
    click(&mut ui, "file-opener-cancel-btn");
    // The preceding transfers leave notices over the Rename row in the sidebar menu.
    dismiss_notices(&mut ui);
    modified(
        &mut ui,
        "sp-sftp-entry-b (copy).txt",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(&mut ui, "sp-sftp-ctx-rename");
    assert!(ui.debug_bounds("sftp-rename-dialog").is_some());
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    ui.simulate_input("b (copy).txt.bak");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "sftp-rename-submit");
    until(&mut ui, "rename went to disk", |ui| {
        ui.debug_bounds("sp-sftp-entry-b (copy).txt.bak").is_some()
            && home.join("b (copy).txt.bak").is_file()
    });
    modified(
        &mut ui,
        "sp-sftp-entry-b (copy).txt.bak",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(&mut ui, "sp-sftp-ctx-delete");
    click(&mut ui, "sftp-delete-cancel");
    assert!(home.join("b (copy).txt.bak").is_file());
    modified(
        &mut ui,
        "sp-sftp-entry-b (copy).txt.bak",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(&mut ui, "sp-sftp-ctx-delete");
    click(&mut ui, "sftp-delete-confirm");
    until(&mut ui, "confirmed deletion went to disk", |ui| {
        !home.join("b (copy).txt.bak").exists()
            && ui.debug_bounds("sp-sftp-entry-b (copy).txt.bak").is_none()
    });
    // The collapsed tree and the folder double click use distinct original actions.
    click(&mut ui, "sp-sftp-view");
    modified(
        &mut ui,
        "sp-sftp-entry-nested",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(&mut ui, "sp-sftp-ctx-new-folder");
    ui.simulate_input("scripts");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "sftp-new-submit");
    until(&mut ui, "created folder inside context target", |_| {
        home.join("nested/scripts").is_dir()
    });
    assert!(!home.join("scripts").exists());
    click(&mut ui, "sftp-tree-exp-sidebar-0");
    until(&mut ui, "new descendant shown", |ui| {
        ui.debug_bounds("sp-sftp-entry-scripts").is_some()
    });
    click(&mut ui, "sp-sftp-entry-b.txt");
    modified(
        &mut ui,
        "sp-sftp-entry-scripts",
        MouseButton::Left,
        Modifiers { platform: true, ..Default::default() },
    );
    assert_eq!(selected(&mut ui).len(), 2);
    modified(
        &mut ui,
        "sp-sftp-entry-scripts",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(&mut ui, "sp-sftp-ctx-move-parent");
    until(&mut ui, "moved folder to parent", |_| {
        home.join("scripts").is_dir() && !home.join("nested/scripts").exists()
    });
    until(&mut ui, "updated parent visible for row drag", |ui| {
        ui.debug_bounds("sp-sftp-entry-scripts").is_some()
            && ui.debug_bounds("sp-sftp-entry-a (copy).txt").is_some()
            && ui.update(|_, cx| {
                let state = &shell.read(cx).sftp_state;
                let Some(tab) = state.sidebar.active_tab() else { return false; };
                let parents: Vec<_> = state.visible_rows(tab).into_iter()
                    .filter_map(|(entry, _, parent)| (entry.name == "scripts").then_some(parent))
                    .collect();
                parents.len() == 1 && parents[0].as_ref() == home.to_string_lossy().as_ref()
            })
    });
    assert_eq!(std::fs::read(home.join("b.txt")).unwrap(), b"beta");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(!state.status_banner.as_deref().is_some_and(|message| {
            message.contains("already in this folder") || message.contains("b.txt")
        }), "{:?}", state.status_banner);
    });
    click(&mut ui, "sp-sftp-entry-a.txt");
    modified(
        &mut ui,
        "sp-sftp-entry-a (copy).txt",
        MouseButton::Left,
        Modifiers {
            platform: true,
            ..Default::default()
        },
    );
    crate::shell::ui_test_support::drag(
        &mut ui,
        "sp-sftp-entry-a.txt",
        "sp-sftp-entry-scripts",
        None,
    );
    until(
        &mut ui,
        "dragged both selected files into target directory",
        |_| {
            std::fs::read(home.join("scripts/a.txt")).is_ok_and(|b| b == b"alpha")
                && std::fs::read(home.join("scripts/a (copy).txt")).is_ok_and(|b| b == b"alpha")
                && !home.join("nested/a.txt").exists()
                && !home.join("nested/a (copy).txt").exists()
        },
    );
    set_peer_behavior("navigate");
    double(&mut ui, "sp-sftp-entry-nested");
    peer_app.quit();
    until(&mut ui, "peer setting restores folder navigation", |ui| {
        ui.update(|_, cx| {
            shell.read(cx).side_panel_state.sftp.cwd == home.join("nested").to_string_lossy()
        })
    });
    modified(&mut ui, "sp-sftp-entry-..", MouseButton::Right, Modifiers::default());
    ui.update(|_, cx| assert!(shell.read(cx).sftp_state.active_popover.is_none()));
    double(&mut ui, "sp-sftp-entry-..");
    until(&mut ui, "parent row navigates back", |ui| {
        ui.update(|_, cx| shell.read(cx).side_panel_state.sftp.cwd == home.to_string_lossy())
    });
    for index in 0..160 {
        std::fs::write(home.join(format!("many-{index:03}")), b"").unwrap();
    }
    click(&mut ui, "sp-sftp-refresh");
    until(&mut ui, "first window of long listing", |ui| {
        ui.debug_bounds("sp-sftp-entry-many-000").is_some()
    });
    assert!(ui.debug_bounds("sp-sftp-entry-many-159").is_none());
    let at = ui.debug_bounds("sftp-file-list-sidebar").unwrap().center();
    for _ in 0..20 {
        ui.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-460.))),
            ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, c| w.render_frame(c));
        if ui.debug_bounds("sp-sftp-entry-many-159").is_some() {
            break;
        }
    }
    assert!(
        ui.debug_bounds("sp-sftp-entry-many-159").is_some(),
        "last long-directory row can be reached"
    );
    let session_id = ui.update(|_, cx| terminal.read(cx).session_id.clone());
    drop(terminal);
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
    until(&mut ui, "local shell finished reporting its close", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .vault_subpages
                .logs
                .logs
                .iter()
                .any(|l| l.session_id.as_ref() == Some(&session_id) && l.end_time.is_some())
        })
    });
    app.quit();
}

// Toast expiry uses wall time, independent of the simulated executor clock.
// Dismiss notifications before targeting the bottom of the terminal.
pub(super) fn dismiss_notices(ui: &mut VisualTestContext) {
    for toast in ToastHub::global().snapshot() {
        ToastHub::global().dismiss(&toast.id);
    }
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

pub(super) fn ssh_tree_drop_and_remote_editor(
    root: &tempfile::TempDir,
    app: &TestAppContext,
    shell: &Entity<NetcattyShell>,
    ui: &mut VisualTestContext,
    key: &str,
    home: &str,
    ctrl: &Arc<LiveSftpController>,
) {
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let (id, _) = s.sidebar_location(cx).expect("matching remote host");
        let terminal = s.workspace_controller.sessions.get_session(id).unwrap();
        let original = terminal.update(cx, |t, _| t.host_id.replace("replacement".into()));
        assert!(s.sidebar_location(cx).is_none());
        assert!(s.sidebar_terminal_path_owner(cx).is_none());
        terminal.update(cx, |t, _| t.host_id = original);
        assert!(s.sidebar_location(cx).is_some());
    }));
    let dirname = format!("netcatty-native-{}", uuid::Uuid::new_v4().simple());
    let tracker = ui.update(|_, cx| TokioRuntime::handle(cx));
    let dir = format!("{}/sftp-fixtures/{dirname}", home.trim_end_matches('/'));
    struct Cleanup<'a>(
        &'a tokio::runtime::Handle,
        &'a LiveSftpController,
        &'a str,
        &'a str,
    );
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = self.0.block_on(self.1.delete(self.2, self.3, true));
        }
    }
    let _cleanup = Cleanup(&tracker, ctrl, key, &dir);
    let local = root.path().join(&dirname);
    std::fs::create_dir(&local).unwrap();
    let file = "menu test.txt";
    std::fs::write(local.join(file), b"from native folder drop").unwrap();
    let position = ui.debug_bounds("sp-sftp-entry-hello.txt").unwrap().center();
    drop_files(ui, position, vec![local]);
    let selector: &'static str = Box::leak(format!("sp-sftp-entry-{dirname}").into_boxed_str());
    until(ui, "remote upload returned directory", |ui| {
        ui.debug_bounds(selector).is_some()
    });
    click(ui, "sp-sftp-view");
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|p| p.sftp_tree_double_click_behavior = "expand".into())
                .unwrap()
        })
    });
    double(ui, selector);
    until(ui, "nested remote file in tree", |ui| {
        ui.debug_bounds("sp-sftp-entry-menu test.txt").is_some()
    });
    let remote = join_posix_path(&dir, file);
    assert_eq!(
        tracker
            .block_on(ctrl.read_text_file(key, &remote, 100))
            .unwrap(),
        "from native folder drop"
    );
    modified(ui, "sp-sftp-entry-menu test.txt", MouseButton::Right, Modifiers::default());
    assert!(ui.debug_bounds("sp-sftp-ctx-upload-files").is_some());
    assert!(ui.debug_bounds("sp-sftp-ctx-upload-folder").is_some());
    click(ui, "sp-sftp-ctx-edit");
    until(ui, "isolated remote file open in modal", |ui| {
        ui.update(|_, cx| shell.read(cx).editor_state.modal.as_ref().is_some_and(|m|
            !m.loading && m.content == "from native folder drop"))
    });
    tracker.block_on(ctrl.disconnect_session(key)).unwrap();
    assert!(ctrl.session(key).is_err());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.sync_sidebar_files(cx);
        let owner = &s.editor_state.modal.as_ref().unwrap().sftp_tab_id;
        assert!(s.sidebar_files.tabs[owner].attached);
        assert!(ctrl.session(key).is_err());
        s.handle_editor_action(crate::chrome::editor::EditorAction::UpdateModalContent {
            content: "saved on the original SSH host".into(), view_state: None,
        }, cx);
    }));
    click(ui, "editor-btn-save");
    until(ui, "save reopened authenticated SFTP channel", |ui| {
        ui.update(|_, cx| shell.read(cx).editor_state.modal.as_ref().is_some_and(|m|
            !m.is_saving() && !m.is_dirty() && m.save_error.is_none()))
    });
    assert_eq!(tracker.block_on(ctrl.read_text_file(key, &remote, 100)).unwrap(),
        "saved on the original SSH host");
    ui.read(|cx| {
        let s = shell.read(cx);
        let owner = &s.editor_state.modal.as_ref().unwrap().sftp_tab_id;
        assert!(s.sidebar_files.tabs[owner].has_current_channel(ctrl));
    });
    // Promoted files keep their writer even when the same terminal forces
    // a new, strictly pinned route for a desktop drop.
    use crate::chrome::editor::EditorAction;
    let original = Arc::downgrade(&ctrl.session(key).unwrap());
    let owner_tab = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    click(ui, "editor-btn-promote");
    until(ui, "sidebar editor promoted before terminal drop", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.active_tab_id != owner_tab
                && s.editor_state.modal.is_none()
                && s.editor_state.active_tab().is_some_and(|t| t.session_id == key)
        })
    });
    let (editor_tab, editor_id) = ui.read(|cx| {
        let s = shell.read(cx);
        (s.active_tab_id.clone(), s.editor_state.active_tab().unwrap().id.clone())
    });
    let mut detached = std::env::var_os("NETCATTY_TEST_DETACHED_EDITOR").map(|_| {
        click(ui, "editor-btn-popout");
        until(ui, "promoted sidebar file moved to its own window", |ui| {
            ui.read(|cx| {
                let s = shell.read(cx);
                s.editor_window.is_some()
                    && s.editor_state.active_detached_tab().is_some_and(|t| t.id == editor_id)
            })
        });
        let mut window = VisualTestContext::from_window(
            ui.read(|cx| shell.read(cx).editor_window.unwrap()),
            app,
        );
        window.update(|w, cx| w.render_frame(cx));
        assert!(window.debug_bounds("editor-window-header").is_some());
        window
    });
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| s.select_tab(owner_tab.clone(), w, cx));
    });
    until(ui, "terminal available behind promoted editor", |ui| {
        ui.debug_bounds("terminal-file-drop-target").is_some()
    });
    // The sidebar is in sftp-fixtures, but the shell is in its unique child.
    // The destination must come from the originating terminal, even in a split.
    let (tab, terminal_id, terminal)=ui.update(|_,cx|{
        let s=shell.read(cx);
        let id=s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
        (s.active_tab_id.clone(), id.clone(), s.workspace_controller.sessions.get_session(&id).unwrap())
    });
    let cd=format!("cd '{}' && printf ready > terminal-cwd.ready\r",dir.replace('\'', "'\\''"));
    ui.update(|_,cx|terminal.update(cx,|t,cx|t.send_input(bytes::Bytes::from(cd),cx)));
    until(ui,"shell moved into isolated remote drop directory",|_|tracker.block_on(ctrl.read_text_file(key,&format!("{dir}/terminal-cwd.ready"),16)).is_ok_and(|s|s=="ready"));
    let upload=root.path().join("desktop-drop-folder");
    std::fs::create_dir(&upload).unwrap();
    std::fs::write(upload.join("receipt.txt"),"native desktop drop into SSH").unwrap();
    let center=ui.debug_bounds("terminal-file-drop-target").unwrap().center();
    ui.simulate_event(FileDropEvent::Entered {position:center,paths:ExternalPaths(vec![upload.clone()].into())});
    ui.simulate_event(FileDropEvent::Exited);
    ui.simulate_event(FileDropEvent::Ended);
    ui.run_until_parked();
    assert!(tracker.block_on(ctrl.session(key).unwrap().stat(&format!("{dir}/desktop-drop-folder"))).is_err());
    let protocol = ctrl.active_protocol(key).unwrap();
    let drop_key = |ui: &mut VisualTestContext| ui.update(|_, cx| {
        let state = shell.read(cx);
        let listing = state.sidebar_files.tabs.get(&terminal_id)?;
        (state.active_tab_id == tab && state.sidebar_files.active.as_ref() == Some(&terminal_id)
            && state.side_panel_state.open && state.side_panel_state.has_tool(SidePanelTool::Sftp)
            && listing.attached && listing.folder == dir).then(|| listing.key.clone())
    });
    drop_files(ui,center,vec![upload]);
    until(ui, "real desktop directory received through its original SSH sidebar", |ui|{
        drop_key(ui).is_some_and(|active| {
            active != key && ctrl.active_protocol(&active) == Some(protocol) &&
            tracker.block_on(ctrl.read_text_file(&active,&format!("{dir}/desktop-drop-folder/receipt.txt"),100)).is_ok_and(|s|s=="native desktop drop into SSH")
        })
    });
    let first_key = drop_key(ui).unwrap();
    assert!(original.ptr_eq(&Arc::downgrade(&ctrl.session(key).unwrap())));
    assert!(!original.ptr_eq(&Arc::downgrade(&ctrl.session(&first_key).unwrap())));
    if detached.is_none() {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(editor_tab.clone(), w, cx)));
    }
    let in_window = detached.is_some();
    let save = |surface: &mut VisualTestContext, content: &str| {
        surface.update(|w, cx| {
            w.activate_window();
            shell.update(cx, |s, cx| {
                let editor = if in_window {
                    s.editor_state.active_detached_tab().unwrap()
                } else {
                    s.editor_state.active_tab().unwrap()
                };
                assert_eq!(editor.id, editor_id);
                assert_eq!(editor.sftp_tab_id, terminal_id);
                assert_eq!(editor.session_id, key);
                s.handle_editor_action(EditorAction::UpdateContent {
                    tab_id: editor_id.clone(),
                    content: content.into(),
                }, cx);
            });
            w.render_frame(cx);
        });
        let editor_ready = |ui: &mut VisualTestContext, dirty: bool| ui.read(|cx| {
            let state = &shell.read(cx).editor_state;
            let editor = state.tabs.iter().find(|t| t.id == editor_id).unwrap();
            assert_eq!(editor.save_error, None);
            assert_eq!(editor.session_id, key);
            editor.content == content && !editor.is_saving() && editor.is_dirty() == dirty
        });
        until(surface, "promoted editor ready to save", |ui| {
            ui.debug_bounds("editor-btn-save").is_some() && editor_ready(ui, true)
        });
        click(surface, "editor-btn-save");
        until(surface, "promoted editor saved on its own channel", |ui| editor_ready(ui, false));
        assert_eq!(tracker.block_on(ctrl.read_text_file(key, &remote, 100)).unwrap(), content);
    };
    let surface = detached.as_mut().unwrap_or(&mut *ui);
    save(surface, "promoted editor saved after terminal drop");
    // Drop only the hidden writer. Save must reopen from its own source
    // without taking the active upload browser's connection.
    let active = Arc::downgrade(&ctrl.session(&first_key).unwrap());
    tracker.block_on(ctrl.disconnect_session(key)).unwrap();
    assert!(ctrl.session(key).is_err());
    let saved = "reopened original editor after terminal drop";
    save(surface, saved);
    assert!(active.ptr_eq(&Arc::downgrade(&ctrl.session(&first_key).unwrap())));
    assert!(!original.ptr_eq(&Arc::downgrade(&ctrl.session(key).unwrap())));
    if in_window {
        surface.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-w" } else { "ctrl-w" });
        until(ui, "detached file and window released", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.editor_window.is_none() && !s.editor_state.has_detached_tabs()
        }));
    } else {
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.handle_editor_action(EditorAction::RequestCloseTab(editor_id.clone()), cx);
        }));
    }
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            assert!(!s.editor_state.tabs.iter().any(|t| t.id == editor_id));
            s.select_tab(tab.clone(), w, cx);
        });
    });
    until(ui, "last editor released only its old channel", |ui| {
        ctrl.session(key).is_err() && drop_key(ui).as_ref() == Some(&first_key)
    });
    assert_eq!(tracker.block_on(ctrl.read_text_file(&first_key, &remote, 100)).unwrap(), saved);
    until(ui,"SSH sidebar stayed open after terminal drop",|ui|ui.debug_bounds("sp-sftp-entry-menu test.txt").is_some());
    dismiss_notices(ui);
    assert!(ui.read(|cx| terminal.read(cx).file_drop_policy.zmodem_sftp_fallback));
    let single=root.path().join("plain-drop.txt");
    std::fs::write(&single,"remote file received through fallback").unwrap();
    let center=ui.debug_bounds("terminal-file-drop-target").unwrap().center();
    drop_files(ui,center,vec![single]);
    until(ui,"single file delivered through the original sidebar after rz was missing",|ui|
        drop_key(ui).is_some_and(|active| {
            active != first_key && ctrl.active_protocol(&active) == Some(protocol) &&
            tracker.block_on(ctrl.read_text_file(&active,&format!("{dir}/plain-drop.txt"),100)).is_ok_and(|s|s=="remote file received through fallback")
        }));
    until(ui,"original SSH panel remained visible",|ui|ui.debug_bounds("sp-sftp-entry-menu test.txt").is_some());
    let before_background = drop_key(ui).unwrap();
    let background_folder = root.path().join("background-drop");
    std::fs::create_dir(&background_folder).unwrap();
    std::fs::write(background_folder.join("message.txt"), "only after the source tab returned").unwrap();
    let background_target = format!("{dir}/background-drop/message.txt");
    ui.update(|window, cx| shell.update(cx, |s, cx| {
        s.receive_terminal_files(&terminal_id, &[background_folder], None, window, cx);
        s.select_tab(VAULT_TAB_ID.into(), window, cx);
    }));
    until(ui, "background terminal drop waits for its original tab", |ui| ui.update(|_, cx| {
        let s = shell.read(cx);
        s.active_tab_id == VAULT_TAB_ID && s.sidebar_files.pending_drops.contains_key(&terminal_id)
    }));
    assert!(tracker.block_on(ctrl.session(&before_background).unwrap().lstat(&background_target)).is_err());
    ui.update(|window, cx| shell.update(cx, |s, cx| {
        s.select_tab(tab.clone(), window, cx);
        s.sync_sidebar_files(cx);
    }));
    until(ui, "returning to the source started the waiting drop", |ui| {
        drop_key(ui).is_some_and(|active| active != before_background
            && tracker.block_on(ctrl.read_text_file(&active, &background_target, 100))
                .is_ok_and(|text| text == "only after the source tab returned"))
    });
    let cancel_folder = root.path().join("cancelled-drop");
    std::fs::create_dir(&cancel_folder).unwrap();
    std::fs::write(cancel_folder.join("message.txt"), "do not upload this pending drop").unwrap();
    until(ui, "previous transfer released the browser", |ui| ui.read(|cx| {
        let s = shell.read(cx);
        let listing = &s.sidebar_files.tabs[&terminal_id];
        Arc::strong_count(&listing.operations) == 1
            && !s.sftp_controller.has_browse_dependents(&listing.key, &s.sftp_state.transfer_center)
    }));
    let cancelled_key = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let host = s.host_by_id("interactive-host").unwrap().clone();
        let sessions = &s.workspace_controller.sessions;
        let attempt = sessions.get_script_output_buffer(&terminal_id).unwrap();
        let connection = sessions.get_ssh_connection(&terminal_id).as_ref().map(Arc::downgrade);
        let options = netcatty_transport::sftp::SftpOpenOptions {
            protocol: NetcattyShell::sftp_file_protocol(s.resolved_session_host(&tab, &host.id).as_ref()),
            ..Default::default()
        };
        assert!(s.queue_terminal_drop(&terminal_id, &host, &attempt, connection, dir.clone(),
            vec![cancel_folder.to_str().unwrap().into()], options, false, cx));
        // Simulate an expired attempt while retaining the real authenticated SSH
        // transport and launch configuration. Its pending open must not win.
        let terminal = s.workspace_controller.sessions.get_session(&terminal_id).unwrap();
        let drop = &mut s.sidebar_files.pending_drops.get_mut(&terminal_id).unwrap()[0];
        let stale_key = drop.key.clone();
        let pending = &s.sidebar_files.tabs[&terminal_id];
        assert_eq!(pending.key, stale_key);
        assert!(!pending.attached);
        drop.attempt = std::sync::Weak::new();
        terminal.update(cx, |t, _| {
            t.status = netcatty_terminal::SessionStatus::Disconnected;
            t.auto_reconnect_notice = Some("retry scheduled".into());
        });
        s.sync_pending_terminal_drops(cx);
        let retry_key = s.sidebar_files.pending_drops[&terminal_id][0].key.clone();
        assert_ne!(retry_key, stale_key);
        terminal.update(cx, |t, _| {
            t.auto_reconnect_notice = None;
        });
        s.sync_pending_terminal_drops(cx);
        assert_eq!(s.sidebar_files.pending_drops[&terminal_id][0].key, retry_key);
        assert!(!s.start_ready_terminal_drop(&terminal_id, cx));
        terminal.update(cx, |t, _| {
            t.status = netcatty_terminal::SessionStatus::Reconnecting;
        });
        s.sync_pending_terminal_drops(cx);
        assert_eq!(s.sidebar_files.pending_drops[&terminal_id][0].key, retry_key);
        assert!(!s.start_ready_terminal_drop(&terminal_id, cx));
        terminal.update(cx, |t, _| t.status = netcatty_terminal::SessionStatus::Connected);
        s.sync_pending_terminal_drops(cx);
        let rebound = &s.sidebar_files.pending_drops[&terminal_id][0];
        assert_ne!(rebound.key, stale_key);
        assert!(rebound.attempt.ptr_eq(&Arc::downgrade(&attempt)));
        let live = s.workspace_controller.sessions.get_ssh_connection(&terminal_id).unwrap();
        assert!(rebound.connection.as_ref().unwrap().ptr_eq(&Arc::downgrade(&live)));
        let rebound_key = rebound.key.clone();
        s.sync_pending_terminal_drops(cx);
        assert_eq!(s.sidebar_files.pending_drops[&terminal_id][0].key, rebound_key);
        assert!(!s.start_ready_terminal_drop(&terminal_id, cx));
        s.side_panel_state.apply(SidePanelAction::ClosePanel);
        s.sync_sidebar_files(cx);
        assert!(!s.sidebar_files.pending_drops.contains_key(&terminal_id));
        stale_key
    }));
    // Closing the panel moved its toolbar. Hit-test the new frame.
    dismiss_notices(ui);
    click(ui, "terminal-toolbar-Sftp");
    let sidebar_session = |ui: &mut VisualTestContext| ui.update(|_, cx| {
        let s = shell.read(cx);
        let listing = s.sidebar_files.tabs.get(&terminal_id)?;
        (listing.attached && ctrl.session(&listing.key).is_ok()).then(|| listing.key.clone())
    });
    until(ui, "sidebar reopened after cancelling the pending drop", |ui| sidebar_session(ui).is_some());
    let sidebar_key = sidebar_session(ui).unwrap();
    assert_ne!(sidebar_key, cancelled_key);
    assert!(ctrl.session(&cancelled_key).is_err());
    let key = sidebar_key.as_str();
    assert!(tracker.block_on(ctrl.session(key).unwrap().lstat(&format!("{dir}/cancelled-drop"))).is_err());
    ui.update(|_, cx| shell.update(cx, |s, cx|
        s.list_sidebar_directory(&terminal_id, parent_posix_path(&dir), cx)));
    until(ui, "sidebar browsed back to the fixture parent", |ui| ui.debug_bounds(selector).is_some());
    if ui.update(|_, cx| shell.read(cx).sftp_state.sidebar.active_tab().is_some_and(|tab|
        tab.view_mode == crate::chrome::sftp::state::SftpViewMode::List)) {
        click(ui, "sp-sftp-view");
    }
    double(ui, selector);
    until(ui, "nested file and parent directory rows available", |ui|
        ui.debug_bounds("sp-sftp-entry-menu test.txt").is_some() && ui.debug_bounds("sp-sftp-entry-hello.txt").is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let port = std::env::var("NETCATTY_SSH_TEST_PORT").unwrap_or_else(|_|"22222".into());
        let executable = root.path().join("capture editor");

        std::fs::write(
            &executable,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        ui.update(|_,cx|shell.update(cx,|s,_|s.settings_runtime.as_mut().unwrap().update_settings(|p|{
            p.extras.insert("externalEditor".into(),serde_json::json!({"preset":"VS Code","connectionMode":"direct","binaryPath":executable}));
        }).unwrap()));
        modified(
            ui,
            "sp-sftp-entry-menu test.txt",
            MouseButton::Right,
            Modifiers::default(),
        );
        click(ui, "sp-sftp-ctx-external-editor");
        let capture = executable.with_file_name("capture editor.args");
        until(ui, "remote editor received file URI", |_| {
            std::fs::read_to_string(&capture).is_ok_and(|args|
            args==format!("--file-uri\nvscode-remote://ssh-remote+testuser@127.0.0.1:{port}{dir}/menu%20test.txt\n"))
        });
        modified(ui, selector, MouseButton::Right, Modifiers::default());
        click(ui, "sp-sftp-ctx-external-editor");
        until(ui, "remote editor received directory URI", |_| {
            std::fs::read_to_string(&capture).is_ok_and(|args| {
                args == format!(
                    "--folder-uri\nvscode-remote://ssh-remote+testuser@127.0.0.1:{port}{dir}\n"
                )
            })
        });
        // Project the actual authenticated filesystem into the workbench, then
        // enter through its top tab and use its ordinary file-row context menu.
        let owner = ui.update(|_,cx|shell.update(cx,|s,cx|{
            let entries=tracker.block_on(ctrl.list_dir(key,&dir)).unwrap();
            let host=s.host_by_id("interactive-host").unwrap().clone();
            s.sftp_state.select_dual_pane_host(&host,key);
            let tab=s.sftp_state.right.active_tab_mut().unwrap();
            tab.fs_key=key.to_owned(); tab.is_local=false; tab.connection_status=crate::chrome::sftp::SftpConnectionStatus::Connected;
            tab.navigate_to(&dir);
            s.sftp_state.set_directory_entries(key,&dir,entries);
            s.settings_runtime.as_mut().unwrap().update_settings(|prefs| {
                prefs.extras.insert("externalEditor".into(),serde_json::json!({
                    "defaultEditor":"custom","connectionMode":"direct",
                    "editors":{"custom":{"executablePath":executable,"customArgs":["two words","{kind}","{remotePath}"]}}
                }));
            }).unwrap();
            cx.notify();s.active_tab_id.clone()
        }));
        click(ui, "root-tab-sftp");
        let file_row = ui.update(|_,cx| {
            let state = &shell.read(cx).sftp_state;
            state.visible_rows(state.right.active_tab().unwrap()).into_iter()
                .filter(|(entry, _, _)| entry.name != "..")
                .position(|(entry, _, parent)| entry.name == file && parent.as_ref() == dir).unwrap()
        });
        let selector: &'static str = Box::leak(format!("sftp-row-right-{file_row}").into_boxed_str());
        until(ui, "workbench has the remote file", |ui| ui.debug_bounds(selector).is_some());
        modified(
            ui,
            selector,
            MouseButton::Right,
            Modifiers::default(),
        );
        click(ui, "sftp-ctx-external-editor-right");
        until(
            ui,
            "workbench external file uses configured argv boundaries",
            |_| {
                std::fs::read_to_string(&capture)
                    .is_ok_and(|args| args == format!("two words\nfile\n{dir}/{file}\n"))
            },
        );
        let back: &'static str = Box::leak(format!("work-tab-{owner}").into_boxed_str());
        click(ui, back);
        until(ui, "restored terminal file browser", |ui| {
            ui.debug_bounds("sp-sftp-entry-menu test.txt").is_some()
        });
    }
    modified(
        ui,
        "sp-sftp-entry-menu test.txt",
        MouseButton::Right,
        Modifiers::default(),
    );
    menu_click(ui, "sp-sftp-ctx-permissions");
    until(ui, "read nested real permissions", |ui| {
        ui.update(|_, c| {
            matches!(
                shell.read(c).sftp_state.active_modal,
                Some(SftpModalState::Chmod { loaded: true, .. })
            )
        })
    });
    click(ui, "sftp-chmod-bit-100");
    click(ui, "sftp-chmod-apply");
    until(ui, "saved real permissions", |ui| {
        ui.update(|_, c| {
            let state = &shell.read(c).sftp_state;
            state.active_modal.is_none() && state.pending_chmod_save.is_none()
        })
    });
    let file = ctrl.session(key).unwrap();
    assert_ne!(
        tracker.block_on(file.stat(&remote)).unwrap().mode & 0o100,
        0
    );
    tracker.block_on(ctrl.delete(key, &dir, true)).unwrap();
    click(ui, "sp-sftp-view");
    click(ui, "sp-sftp-refresh");
    until(ui, "removed isolated fixture", |ui| {
        ui.debug_bounds(selector).is_none()
    });
}

#[::core::prelude::v1::test]
fn native_terminal_upload_cancel_interrupts_only_the_user_started_receiver() {
    verify_native_terminal_upload_cancel(false);
}

#[::core::prelude::v1::test]
fn native_terminal_upload_keyboard_cancels_the_same_receiver() {
    verify_native_terminal_upload_cancel(true);
}

fn verify_native_terminal_upload_cancel(keyboard: bool) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use netcatty_domain::models::{Host, HostProtocol as StoredProtocol, BuiltInHostProtocol};
    let root=tempfile::tempdir().unwrap();
    let upload=root.path().join("explicit-file.txt");
    std::fs::write(&upload,b"only-when-requested").unwrap();
    let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();
    let port=listener.local_addr().unwrap().port();
    let received=Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let transcript=received.clone();
    let peer=std::thread::spawn(move||{
        let(mut conn,_)=listener.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(25))).unwrap();
        conn.write_all(b"test$ ").unwrap();
        loop {
            let mut chunk=[0;1024];
            let n=match conn.read(&mut chunk){Ok(0)|Err(_)=>break,Ok(n)=>n};
            let mut data=transcript.lock().unwrap();
            data.extend_from_slice(&chunk[..n]);
            if data.windows(5).any(|w|w==[0x18;5]){break;}
        }
    });
    let (app,shell,mut ui)=window(root.path());
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let host=Host{id:"desk-drop".into(),hostname:"127.0.0.1".into(),port:Some(port),label:"Isolated Telnet".into(),protocol:Some(StoredProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),..Default::default()};
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"");
        s.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
        s.handle_vault_action(VaultAction::ActivateHost(host.id),w,cx);
    }));
    until(&mut ui,"Telnet target connected",|ui|ui.update(|_,cx|{
        let s=shell.read(cx);s.workspace_controller.focused_session_id(&s.active_tab_id,cx)
            .and_then(|id|s.workspace_controller.sessions.get_session(&id))
            .is_some_and(|t|t.read(cx).status==netcatty_terminal::SessionStatus::Connected)
    }));
    let at=ui.debug_bounds("terminal-file-drop-target").unwrap().center();
    ui.simulate_event(FileDropEvent::Entered{position:at,paths:ExternalPaths(vec![upload.clone()].into())});
    ui.simulate_event(FileDropEvent::Exited);ui.simulate_event(FileDropEvent::Ended);
    assert!(!received.lock().unwrap().windows(5).any(|s|s==b"rz -y"));
    drop_files(&mut ui,at,vec![upload]);
    until(&mut ui,"receiver started from committed drop",|ui|received.lock().unwrap().windows(5).any(|s|s==b"rz -y") && ui.debug_bounds("terminal-file-upload-cancel").is_some());
    if keyboard {
        ui.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        ui.simulate_keystrokes("ctrl-c");
    } else {
        click(&mut ui, "terminal-file-upload-cancel");
    }
    until(&mut ui,"cancel bytes arrived at receiver",|_|received.lock().unwrap().windows(5).any(|s|s==[0x18;5]));
    peer.join().unwrap();
    assert!(!received.lock().unwrap().windows(19).any(|s|s==b"only-when-requested"));
    until(&mut ui,"Telnet exit recorded",|ui|ui.update(|_,cx|!shell.read(cx).vault_subpages.logs.logs.is_empty()));
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "requires the lrzsz sz executable"]
fn native_terminal_zmodem_download_receives_real_sz_and_restores_the_local_shell() {
    let sz = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join("sz"))
        .find(|program| program.is_file())
        .expect("lrzsz sz must be on PATH");
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let destination = root.path().join("destination");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(&destination).unwrap();
    let binary = source.join("bytes.bin");
    let empty = source.join("empty.bin");
    let bytes: Vec<u8> = (0..48_013).map(|index| index as u8).collect();
    std::fs::write(&binary, &bytes).unwrap();
    std::fs::write(&empty, []).unwrap();
    std::fs::write(destination.join("bytes.bin"), b"original").unwrap();
    std::fs::write(destination.join("bytes (1).bin"), b"another file").unwrap();

    let (app, shell, mut ui) = window(&root.path().join("profile"));
    ui.update(|w, cx| shell.update(cx, |shell, cx| {
        shell.on_new_local_shell_action(&NewLocalShellAction, w, cx);
    }));
    until(&mut ui, "local terminal is connected", |ui| ui.update(|_, cx| {
        let shell = shell.read(cx);
        shell.workspace_controller.focused_session_id(&shell.active_tab_id, cx)
            .and_then(|id| shell.workspace_controller.sessions.get_session(&id))
            .is_some_and(|terminal| terminal.read(cx).status == netcatty_terminal::SessionStatus::Connected)
    }));
    let shell_point = ui.debug_bounds("terminal-file-drop-target").unwrap().center();
    let run = |ui: &mut VisualTestContext, marker: &std::path::Path| {
        ui.simulate_mouse_down(shell_point, MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_up(shell_point, MouseButton::Left, Modifiers::default());
        ui.simulate_input(&format!(
            "'{}' -b -q '{}' '{}' ; printf ready > '{}'",
            sz.display(), binary.display(), empty.display(), marker.display(),
        ));
        ui.simulate_keystrokes("enter");
    };

    let cancelled = root.path().join("cancelled-command-returned");
    run(&mut ui, &cancelled);
    until(&mut ui, "remote sz opens the destination prompt", |_| app.did_prompt_for_paths());
    assert!(!cancelled.exists());
    app.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        None
    });
    until(&mut ui, "cancelling the picker returns to the same shell", |ui| {
        cancelled.exists() && ui.debug_bounds("terminal-file-upload-cancel").is_none()
    });
    assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 2);

    let successful = root.path().join("successful-command-returned");
    run(&mut ui, &successful);
    until(&mut ui, "the second sz prompts in the original session", |_| app.did_prompt_for_paths());
    assert!(!successful.exists());
    app.simulate_path_prompt_response(|_| Some(vec![destination.clone()]));
    until(&mut ui, "the real sender finishes and closes the progress panel", |ui| {
        successful.exists() && ui.debug_bounds("terminal-file-upload-cancel").is_none()
    });
    assert_eq!(std::fs::read(destination.join("bytes (2).bin")).unwrap(), bytes);
    assert_eq!(std::fs::read(destination.join("empty.bin")).unwrap(), b"");
    assert_eq!(std::fs::read(destination.join("bytes.bin")).unwrap(), b"original");
    assert_eq!(std::fs::read(destination.join("bytes (1).bin")).unwrap(), b"another file");
    assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 4);
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "requires the lrzsz sz executable"]
fn native_terminal_zmodem_download_and_telnet_login_share_the_same_connection() {
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as Stored};
    use std::{io::{Read, Write}, net::TcpListener, os::fd::OwnedFd, process::{Command, Stdio}};

    let profile = tempfile::tempdir().unwrap();
    let source = profile.path().join("live-telnet.txt");
    let destination = profile.path().join("received");
    let bytes = b"remote file\r\nUsername: \r\nPassword: \0\x18\r\n";
    std::fs::write(&source, bytes).unwrap();
    std::fs::create_dir(&destination).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (resume, resume_rx) = std::sync::mpsc::channel();
    let (authenticated, authenticated_rx) = std::sync::mpsc::channel();
    let peer = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let io = || Stdio::from(OwnedFd::from(stream.try_clone().unwrap()));
        assert!(Command::new("sz").arg("-bq").arg(source)
            .stdin(io()).stdout(io()).stderr(Stdio::null()).status().unwrap().success());
        resume_rx.recv_timeout(Duration::from_secs(6)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(b"\r\nUsername: ").unwrap();
        let mut user = [0; b"transfer-user\r\n".len()];
        stream.read_exact(&mut user).unwrap();
        assert_eq!(&user, b"transfer-user\r\n");
        stream.write_all(b"\r\nPassword: ").unwrap();
        let mut password = [0; b" transfer password \r\n".len()];
        stream.read_exact(&mut password).unwrap();
        assert_eq!(&password, b" transfer password \r\n");
        authenticated.send(()).unwrap();
    });
    let (app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| shell.update(cx, |shell, cx| {
        let host = Host {
            id: "incoming-telnet-file".into(), hostname: "127.0.0.1".into(),
            port: Some(port), label: "Telnet file sender".into(), username: "transfer-user".into(),
            save_password: Some(true), protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)),
            ..Host::default()
        };
        shell.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
        shell.vault_runtime.as_mut().unwrap().save_host_form_with_password(host.clone(), Some(" transfer password ".into())).unwrap();
        shell.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
    }));
    until(&mut ui, "real Telnet sender opened a directory prompt", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![destination.clone()])
    });
    let received = destination.join("live-telnet.txt");
    until(&mut ui, "download complete in Telnet window", |ui| {
        received.exists() && ui.debug_bounds("terminal-file-upload-cancel").is_none()
    });
    assert_eq!(std::fs::read(received).unwrap(), bytes);
    resume.send(()).unwrap();
    until(&mut ui, "same connection completes automatic login", |_| authenticated_rx.try_recv().is_ok());
    peer.join().unwrap();
    app.quit();
}

#[::core::prelude::v1::test]
fn native_zmodem_disconnect_during_a_repeated_offer_closes_progress_before_the_picker_returns() {
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as Stored};
    use netcatty_transport::telnet::{TelnetProtocol, encode_telnet_tx};
    use std::{io::{Read, Write}, net::{Shutdown, TcpListener, TcpStream}};
    use zmodem2::{Action, FileInfo, Position, Sender};

    let profile = tempfile::tempdir().unwrap();
    let destination = profile.path().join("late-destination");
    std::fs::create_dir(&destination).unwrap();
    std::fs::write(destination.join("sentinel.txt"), b"keep").unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (drop_connection, drop_rx) = std::sync::mpsc::channel();
    let peer = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut sender = Sender::new().unwrap();
        let Action::WriteWire(request) = sender.poll() else { panic!("sender did not initiate") };
        let len = request.len();
        socket.write_all(&encode_telnet_tx(request)).unwrap();
        sender.wire_written(len);
        sender.start_file(FileInfo::new(b"unfinished.bin", Some(Position::new(1)))).unwrap();

        let mut telnet = TelnetProtocol::new("xterm".into(), 80, 24);
        let offer = loop {
            match sender.poll() {
                Action::WriteWire(offer) => break encode_telnet_tx(offer),
                Action::Idle => {
                    let mut received = [0; 256];
                    let size = socket.read(&mut received).unwrap();
                    assert_ne!(size, 0);
                    let (payload, response) = telnet.process_rx(&received[..size]);
                    socket.write_all(&response).unwrap();
                    sender.submit_wire(&payload).unwrap();
                }
                action => panic!("unexpected sender action {action:?}"),
            }
        };
        let send_offer = |socket: &mut TcpStream| {
            let mut wire = offer.clone();
            wire.extend_from_slice(b"\xff\xfa\x18\x01\xff\xf0"); // TTYPE SEND
            socket.write_all(&wire).unwrap();
            let mut received = Vec::new();
            while !received.windows(4).any(|prefix| prefix == b"\xff\xfa\x18\x00") { // TTYPE IS
                let mut reply = [0; 128];
                let len = socket.read(&mut reply).unwrap();
                assert_ne!(len, 0, "terminal closed before it received the file offer");
                received.extend_from_slice(&reply[..len]);
            }
        };
        send_offer(&mut socket);
        drop_rx.recv_timeout(Duration::from_secs(6)).unwrap();
        // Retry the offer before disconnecting so the terminal pump must acknowledge
        // another file-protocol chunk while the directory decision is still pending.
        send_offer(&mut socket);
        socket.shutdown(Shutdown::Both).unwrap();
    });

    let (app, shell, mut ui) = window(profile.path());
    let terminal = ui.update(|w, cx| shell.update(cx, |shell, cx| {
        let host = Host {
            id: "waiting-file-sender".into(), hostname: "127.0.0.1".into(),
            port: Some(port), label: "Waiting file sender".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)), ..Host::default()
        };
        shell.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
        shell.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
        shell.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
        let id = shell.workspace_controller.focused_session_id(&shell.active_tab_id, cx).unwrap();
        shell.workspace_controller.sessions.get_session(&id).unwrap()
    }));
    until(&mut ui, "download is waiting for the original directory", |ui| {
        app.did_prompt_for_paths() && ui.debug_bounds("terminal-file-upload-cancel").is_some()
    });
    drop_connection.send(()).unwrap();
    peer.join().unwrap();
    until(&mut ui, "live TCP disconnect closes the download without a directory choice", |ui| {
        ui.read(|cx| {
            let term = terminal.read(cx);
            term.status == netcatty_terminal::SessionStatus::Disconnected && term.file_upload.is_none()
        })
    });
    app.simulate_path_prompt_response(|_| Some(vec![destination.clone()]));
    ui.run_until_parked();
    assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 1);
    assert_eq!(std::fs::read(destination.join("sentinel.txt")).unwrap(), b"keep");
    app.quit();
}

#[::core::prelude::v1::test]
fn native_terminal_picker_tracks_the_session_window_when_settings_take_focus() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    let (original, tab, session, settings) = ui.update(|window, cx| shell.update(cx, |shell, cx| {
        shell.on_new_local_shell_action(&NewLocalShellAction, window, cx);
        let original = window.window_handle().window_id();
        let tab = shell.active_tab_id.clone();
        let session = shell.workspace_controller.focused_session_id(&tab, cx).unwrap();
        shell.open_settings(window, cx);
        let settings = shell.settings_window(cx).unwrap();
        (original, tab, session, settings)
    }));
    assert_ne!(settings.window_id(), original);
    ui.update(|_, cx| {
        settings.update(cx, |_, window, _| window.activate_window()).unwrap();
        shell.update(cx, |shell, cx| {
        assert_eq!(shell.terminal_picker_owner(Some(&session), cx).unwrap().window_id(), original);
            shell.terminal_popups.register(
                Some("picker-test-popup".into()), Some(session.clone()), tab,
                true, Some(settings),
            ).unwrap();
            assert_eq!(shell.terminal_picker_owner(Some(&session), cx).unwrap().window_id(), settings.window_id());
            shell.terminal_popups.remove("picker-test-popup");
        });
        settings.update(cx, |_, window, _| window.remove_window()).unwrap();
    });
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "requires socat and lrzsz lrb/lsb on the host"]
fn manual_serial_file_pickers_transfer_real_bytes_and_preserve_existing_files() {
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as Stored};
    use std::{
        fs::OpenOptions,
        io::{Read, Write},
        process::{Child, Command, Stdio},
    };
    struct Job(Child);
    impl Drop for Job {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let app_port = root.path().join("application-serial");
    let peer_port = root.path().join("lrzsz-serial");
    let peer_dir = root.path().join("device");
    let destination = root.path().join("received");
    std::fs::create_dir(&peer_dir).unwrap();
    std::fs::create_dir(&destination).unwrap();
    let file = root.path().join("serial data.bin");
    let mut body: Vec<u8> = (0..4099).map(|n| (n % 256) as u8).collect();
    body.extend_from_slice(b"\r\nUsername: \r\nPassword: \0\xff");
    std::fs::write(&file, &body).unwrap();
    let _ports = Job(Command::new("socat")
        .arg(format!("PTY,raw,echo=0,link={}", app_port.display()))
        .arg(format!("PTY,raw,echo=0,link={}", peer_port.display()))
        .spawn()
        .unwrap());
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    until(&mut ui, "two isolated serial devices", |_| {
        app_port.exists() && peer_port.exists()
    });
    let serial = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&peer_port)
        .unwrap();
    let run = |program: &str, args: &[&str]| {
        let job = Job(Command::new(program)
            .args(args)
            .current_dir(&peer_dir)
            .stdin(Stdio::from(serial.try_clone().unwrap()))
            .stdout(Stdio::from(serial.try_clone().unwrap()))
            .stderr(Stdio::null())
            .spawn()
            .unwrap());
        #[cfg(target_os = "macos")]
        {
            // Homebrew lrzsz re-enables IEXTEN on BSD PTYs. Wait for its tty setup,
            // then restore transparent binary transport on the fixture's peer only.
            let start = std::time::Instant::now();
            loop {
                let out = Command::new("stty")
                    .arg("-f")
                    .arg(&peer_port)
                    .arg("-a")
                    .output()
                    .unwrap();
                if String::from_utf8_lossy(&out.stdout)
                    .split_whitespace()
                    .any(|token| token == "iexten")
                {
                    break;
                }
                if start.elapsed() > Duration::from_secs(2) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(Command::new("stty")
                .arg("-f")
                .arg(&peer_port)
                .args(["raw", "-echo", "-ixon", "-ixoff"])
                .status()
                .unwrap()
                .success());
        }
        job
    };
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let host = Host{id:"manual-serial".into(),hostname:app_port.to_string_lossy().into_owned(),label:"Isolated serial".into(),protocol:Some(Stored::BuiltIn(BuiltInHostProtocol::Serial)),username:"transfer-user".into(),
            // A PTY has no physical baud rate. macOS rejects applying hardware baud ioctls to it.
            serial_config:Some(serde_json::from_value(serde_json::json!({"path":app_port.to_string_lossy(),"baudRate":0,"localEcho":true,"lineDelayMs":10})).unwrap()),..Default::default()};
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"");
        s.vault_runtime.as_mut().unwrap().save_host_form_with_password(host.clone(), Some(" transfer password ".into())).unwrap();
        s.handle_vault_action(VaultAction::ActivateHost(host.id),w,cx);
    }));
    until(&mut ui, "connected serial transfer toolbar", |ui| {
        ui.debug_bounds("terminal-toolbar-YmodemSend").is_some()
            && ui.update(|_, cx| {
                let s = shell.read(cx);
                s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                    .is_some_and(|t| {
                        t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
            })
    });
    let menu_point = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    ui.simulate_mouse_down(menu_point, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(menu_point, MouseButton::Right, Modifiers::default());
    let send = ui.read(netcatty_ui::i18n::Messages::current).text("terminal.menu.sendYmodem");
    let selector: &'static str = Box::leak(format!("terminal-context-{send}").into_boxed_str());
    until(&mut ui, "serial context menu", |ui| ui.debug_bounds(selector).is_some());
    click(&mut ui, selector);
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.directories && !opts.multiple);
        None
    });
    ui.run_until_parked();
    assert!(!peer_dir.join("serial data.bin").exists());
    let settings_dir = ui.update(|_, cx| shell.read(cx).settings_runtime.as_ref().unwrap().root_dir().to_owned());
    let remembered = || crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(settings_dir.clone()).unwrap()
        .local_ui::<std::path::PathBuf>("netcatty_terminal_ymodem_send_dir_v1");
    assert_eq!(remembered(), None);
    let rx = std::cell::RefCell::new(run("lrb", &["--ymodem", "-b", "-q"]));
    click(&mut ui, "terminal-toolbar-YmodemSend");
    app.simulate_path_prompt_response(|_| Some(vec![file.clone()]));
    ui.run_until_parked();
    until(&mut ui, "original receiver completes", |_| {
        rx.borrow_mut()
            .0
            .try_wait()
            .unwrap()
            .is_some_and(|s| s.success())
    });
    assert_eq!(
        std::fs::read(peer_dir.join("serial data.bin")).unwrap(),
        body
    );
    assert_eq!(remembered().as_deref(), file.parent());
    std::fs::write(destination.join("serial data.bin"), b"existing").unwrap();
    let tx = std::cell::RefCell::new(run("lsb", &["--ymodem", "-b", "-q", "serial data.bin"]));
    click(&mut ui, "terminal-toolbar-YmodemReceive");
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.directories && !opts.files);
        Some(vec![destination.clone()])
    });
    ui.run_until_parked();

    until(&mut ui, "original sender completes", |_| {
        tx.borrow_mut()
            .0
            .try_wait()
            .unwrap()
            .is_some_and(|s| s.success())
    });
    assert_eq!(
        std::fs::read(destination.join("serial data (1).bin")).unwrap(),
        body
    );
    assert_eq!(
        std::fs::read(destination.join("serial data.bin")).unwrap(),
        b"existing"
    );

    assert_eq!(remembered().as_deref(), file.parent());
    // Receive an incomplete user-requested file, then cancel from the terminal keyboard.
    let cancel_dir = root.path().join("cancelled");
    std::fs::create_dir(&cancel_dir).unwrap();
    let option = if cfg!(target_os = "macos") {
        "-f"
    } else {
        "-F"
    };
    assert!(Command::new("stty")
        .arg(option)
        .arg(&peer_port)
        .args(["raw", "-echo", "min", "0", "time", "1"])
        .status()
        .unwrap()
        .success());
    let mut login_peer = serial.try_clone().unwrap();
    for (prompt, expected) in [
        (&b"\r\nUsername: "[..], &b"transfer-user\r"[..]),
        (&b"\r\nPassword: "[..], &b" transfer password \r"[..]),
    ] {
        login_peer.write_all(prompt).unwrap();
        let reply = std::cell::RefCell::new(Vec::new());
        until(&mut ui, "automatic serial login still waiting after both transfers", |_| {
            let mut buffer = [0; 64];
            let len = (&login_peer).read(&mut buffer).unwrap();
            let mut reply = reply.borrow_mut();
            reply.extend_from_slice(&buffer[..len]);
            reply.len() >= expected.len()
        });
        assert_eq!(reply.into_inner(), expected);
    }
    let (stopped, signal) = std::sync::mpsc::channel();
    let (peer_ready, after_retries) = std::sync::mpsc::channel();
    let mut peer = serial.try_clone().unwrap();
    let partial = std::thread::spawn(move || {
        use netcatty_transport::serial::*;
        use std::io::{Read, Write};
        let mut buffered = std::collections::VecDeque::<u8>::new();
        let mut expect = |expected: u8, peer: &mut std::fs::File| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while buffered.is_empty() {
                assert!(std::time::Instant::now() < deadline, "missing serial control {expected}");
                let mut bytes = [0; 128];
                let n = peer.read(&mut bytes).unwrap();
                buffered.extend(&bytes[..n]);
            }
            assert_eq!(buffered.pop_front(), Some(expected));
        };
        let header = build_ymodem_packet(0, b"cancelled.bin\04096\0", false, 0);
        let data = build_ymodem_packet(1, b"part", false, 0x1a);
        expect(YMODEM_CRC_REQ, &mut peer);

        let mut bad_header = header.clone();
        *bad_header.last_mut().unwrap() ^= 1;
        peer.write_all(&bad_header).unwrap();
        expect(YMODEM_NAK, &mut peer);
        expect(YMODEM_CRC_REQ, &mut peer);
        peer.write_all(&header).unwrap();
        expect(YMODEM_ACK, &mut peer);
        expect(YMODEM_CRC_REQ, &mut peer);

        let mut bad_data = data.clone();
        bad_data[2] ^= 1;
        peer.write_all(&bad_data).unwrap();
        expect(YMODEM_NAK, &mut peer);
        peer.write_all(&data).unwrap();
        expect(YMODEM_ACK, &mut peer);
        peer.write_all(&data).unwrap();
        expect(YMODEM_ACK, &mut peer);
        peer_ready.send(()).unwrap();
        for _ in 0..5 {
            expect(YMODEM_CAN, &mut peer);
        }
        stopped.send(true).unwrap();
    });
    click(&mut ui, "terminal-toolbar-YmodemReceive");
    app.simulate_path_prompt_response(|_| Some(vec![cancel_dir.clone()]));
    until(&mut ui, "peer acknowledged retried and duplicate serial data", |_| {
        after_retries.try_recv().is_ok()
    });
    until(&mut ui, "partial serial file staged", |_| {
        std::fs::read_dir(&cancel_dir)
            .unwrap()
            .any(|e| e.unwrap().metadata().unwrap().len() > 0)
    });
    let grid = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    ui.simulate_mouse_down(grid, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(grid, MouseButton::Left, Modifiers::default());
    ui.simulate_keystrokes("ctrl-c");
    until(
        &mut ui,
        "peer receives five serial cancellation bytes",
        |_| signal.try_recv() == Ok(true),
    );
    until(&mut ui, "partial serial file removed", |_| {
        std::fs::read_dir(&cancel_dir).unwrap().next().is_none()
    });
    partial.join().unwrap();

    // A remote double-CAN terminates the request without echoing cancellation into the
    // peer's restored console. A leading isolated CAN must preserve the next header.
    let (done, finish) = std::sync::mpsc::channel();
    let mut peer = serial.try_clone().unwrap();
    let remote_cancel = std::thread::spawn(move || {
        use netcatty_transport::serial::*;
        use std::io::{Read, Write};
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut rx = [0u8; 256];
        loop {
            assert!(std::time::Instant::now() < deadline, "no new YMODEM request");
            let n = peer.read(&mut rx).unwrap();
            if rx[..n].contains(&YMODEM_CRC_REQ) { break; }
        }
        let mut header = vec![YMODEM_CAN];
        header.extend(build_ymodem_packet(0, b"peer-cancel.bin\08\0", false, 0));
        peer.write_all(&header).unwrap();
        let mut reply = Vec::new();
        while !reply.windows(2).any(|w| w == [YMODEM_ACK, YMODEM_CRC_REQ]) {
            assert!(std::time::Instant::now() < deadline, "isolated CAN hid the next header");
            let n = peer.read(&mut rx).unwrap();
            reply.extend_from_slice(&rx[..n]);
        }
        peer.write_all(&[YMODEM_CAN; 2]).unwrap();
        // Wait for the application to restore the console rather than racing its async cleanup.
        let mut reply = Vec::new();
        while !reply.windows(1).any(|w| w == b"x") {
            assert!(std::time::Instant::now() < deadline, "serial keyboard was not restored");
            let n = peer.read(&mut rx).unwrap();
            reply.extend_from_slice(&rx[..n]);
        }
        assert!(!reply.contains(&YMODEM_CAN), "remote cancellation was echoed");
        done.send(()).unwrap();
    });
    click(&mut ui, "terminal-toolbar-YmodemReceive");
    app.simulate_path_prompt_response(|_| Some(vec![cancel_dir.clone()]));
    // The peer answers 'C' with a real file header; local input is blocked until it cancels.
    let grid = ui.debug_bounds("terminal-file-drop-target").unwrap().center();
    ui.simulate_mouse_down(grid, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(grid, MouseButton::Left, Modifiers::default());
    until(&mut ui, "serial keyboard restored after remote cancellation", |ui| {
        ui.simulate_keystrokes("x");
        finish.try_recv().is_ok()
    });
    remote_cancel.join().unwrap();
    assert!(std::fs::read_dir(&cancel_dir).unwrap().next().is_none());
    app.quit();
}
