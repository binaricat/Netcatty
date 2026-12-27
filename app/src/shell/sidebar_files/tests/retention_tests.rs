use super::*;

#[::core::prelude::v1::test]
fn sidebar_close_retains_only_unfinished_work_then_expires_without_losing_directory() {
    use netcatty_transport::sftp::LocalFsSession;
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let sub = home.join("subdir");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("item.txt"), b"example").unwrap();
    let (_app, shell, mut ui) = window(&root.path().join("profile"));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_controller.register_session(
                LOCAL_FS_KEY,
                "local",
                Arc::new(LocalFsSession::new(Some(home.clone()))),
            );
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        })
    });
    until(&mut ui, "connected", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        })
    });
    let open = |ui: &mut VisualTestContext, fresh: bool| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.open_tool(SidePanelTool::Sftp);
                s.sync_sidebar_files(cx);
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("sp-sftp-loading").is_some(), fresh);
        assert_eq!(ui.debug_bounds("sp-sftp-root").is_none(), fresh);
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sp-sftp-loading").is_none());
        assert!(ui.debug_bounds("sp-sftp-root").is_some());
    };
    open(&mut ui, true);
    until(&mut ui, "home", |ui| {
        ui.read(|cx| shell.read(cx).side_panel_state.sftp.cwd == home.to_string_lossy())
    });
    let id = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let id = s.sidebar_files.active.clone().unwrap();
            s.list_sidebar_directory(&id, sub.to_string_lossy().into_owned(), cx);
            id
        })
    });
    let listed = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.side_panel_state.sftp.cwd == sub.to_string_lossy()
                && s.side_panel_state
                    .sftp
                    .entries
                    .iter()
                    .any(|e| e.name == "item.txt")
        })
    };
    until(&mut ui, "subdirectory", listed);
    let list = ui.debug_bounds("sftp-file-list-sidebar").unwrap();
    assert_eq!(list.bottom(), ui.debug_bounds("sp-sftp-root").unwrap().bottom());
    ui.update(|w, cx| {
        shell.update(cx, |s, _| s.side_panel_state.open_tool(SidePanelTool::History));
        w.render_frame(cx);
    });
    open(&mut ui, false);
    let close = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.apply(SidePanelAction::ClosePanel);
                s.sync_sidebar_files(cx);
            })
        })
    };
    let retained = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let s = shell.read(cx);
            let retained = s.sidebar_files.tabs.contains_key(&id);
            assert_eq!(
                retained,
                s.sftp_state
                    .sidebar
                    .tabs
                    .iter()
                    .any(|browser| browser.id == id)
            );
            assert!(s.sftp_controller.session(LOCAL_FS_KEY).is_ok());
            retained
        })
    };
    close(&mut ui);
    assert!(!retained(&mut ui));
    open(&mut ui, true);
    until(&mut ui, "directory after ordinary close", listed);
    let hold = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).sidebar_files.tabs[&id].operations.clone())
    };
    let settle = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| shell.update(cx, |s, cx| s.sync_sidebar_files(cx)))
    };
    let advance = |ui: &mut VisualTestContext, seconds| {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_secs(seconds));
        ui.run_until_parked();
    };
    let guard = hold(&mut ui);
    close(&mut ui);
    assert!(retained(&mut ui));
    drop(guard);
    settle(&mut ui);
    advance(&mut ui, 599);
    assert!(retained(&mut ui));
    open(&mut ui, false);
    advance(&mut ui, 1);
    assert!(retained(&mut ui));
    let guard = hold(&mut ui);
    close(&mut ui);
    drop(guard);
    settle(&mut ui);
    advance(&mut ui, 599);
    let retry = hold(&mut ui);
    settle(&mut ui);
    advance(&mut ui, 1);
    assert!(retained(&mut ui));
    drop(retry);
    settle(&mut ui);
    advance(&mut ui, 599);
    assert!(retained(&mut ui));
    advance(&mut ui, 1);
    assert!(!retained(&mut ui));
    open(&mut ui, true);
    until(&mut ui, "directory after expiry", listed);
}

#[::core::prelude::v1::test]
fn first_file_panel_frame_is_scoped_to_the_workspace_and_cancelled_on_close() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let launch = |ui: &mut VisualTestContext| {
        let id = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            s.active_tab_id.clone()
        }));
        until(ui, "local session connected", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&id, cx)
                .and_then(|sid| s.workspace_controller.sessions.get_session(&sid))
                .is_some_and(|session| session.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        id
    };
    let open = |ui: &mut VisualTestContext| {
        // Render exactly one frame. A simulated click can render again on
        // mouse-up and move past the placeholder before we inspect it.
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(SidePanelAction::OpenTool(SidePanelTool::Sftp), w, cx);
                s.sync_sidebar_files(cx);
            });
            w.render_frame(cx);
        });
        let loading = ui.debug_bounds("sp-sftp-loading").expect("fresh mount");
        assert!(loading.size.width > px(100.) && loading.size.height > px(100.));
        assert!(ui.debug_bounds("sp-sftp-path-bar").is_none());
    };
    let first = launch(&mut ui);
    open(&mut ui);
    // Close before the next frame arrives. Its wakeup must not mark a
    // replacement mount as painted.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.sync_sidebar_files(cx);
        });
        w.render_frame(cx);
        w.simulate_next_frame(cx);
    });
    open(&mut ui);
    until(&mut ui, "first browser", |ui| ui.debug_bounds("sftp-file-list-sidebar").is_some());
    let second = launch(&mut ui);
    assert_ne!(first, second);
    open(&mut ui);
    for tab in [first, second] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.select_tab(tab, w, cx));
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sp-sftp-loading").is_none());
        assert!(ui.debug_bounds("sp-sftp-root").is_some());
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
}
