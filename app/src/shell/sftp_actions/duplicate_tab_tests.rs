use super::shortcut_tests::mouse;
use super::*;

#[::core::prelude::v1::test]
fn duplicate_background_tab_by_current_and_default_path_opens_fresh_listings() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let home = root
        .path()
        .join("source/folder")
        .to_str()
        .unwrap()
        .to_owned();
    let source = root.path().join("source").to_str().unwrap().to_owned();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.home_path = home.clone();
            tab.selected_names.insert("report.txt".into());
            tab.filter_query = "report".into();
            cx.notify();
        });
        w.render_frame(cx);
    });
    fs::write(root.path().join("source/added.txt"), "new").unwrap();
    fs::write(root.path().join("source/folder/home.txt"), "home").unwrap();
    let check = |ui: &mut VisualTestContext, count: usize, path: &str, file: &str| {
        wait(ui, "duplicate listed", |ui| {
            ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                let tab = state.left.active_tab().unwrap();
                state.left.tabs.len() == count
                    && !tab.loading
                    && tab.current_path == path
                    && state
                        .raw_entries(LOCAL_FS_KEY, path)
                        .iter()
                        .any(|e| e.name == file)
            })
        });
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.left.active_tab().unwrap();
            assert_eq!(tab.history, [path]);
            assert_eq!(tab.home_path, home);
            assert_eq!(tab.path_input, path);
            assert!(tab.selected_names.is_empty() && tab.filter_query.is_empty());
            assert_ne!(state.left.tabs[0].id, tab.id);
            assert_eq!(state.left.tabs[0].filter_query, "report");
            assert!(state.left.tabs[0].selected_names.contains("report.txt"));
            assert_eq!(state.right.tabs.len(), 1);
            assert!(state.active_popover.is_none());
        });
    };
    mouse(&mut ui, "sftp-tab-left-0", MouseButton::Right, false);
    click(&mut ui, "sftp-tab-menu-default-left");
    check(&mut ui, 2, &home, "home.txt");
    mouse(&mut ui, "sftp-tab-left-0", MouseButton::Right, false);
    click(&mut ui, "sftp-tab-menu-current-left");
    check(&mut ui, 3, &source, "added.txt");
    click(&mut ui, "sftp-tab-left-0");
    ui.simulate_keystrokes("shift-f10");
    wait(&mut ui, "keyboard menu", |ui| {
        ui.debug_bounds("sftp-tab-menu-default-left").is_some()
    });
    ui.simulate_keystrokes("down enter");
    check(&mut ui, 4, &source, "added.txt");
}

#[::core::prelude::v1::test]
fn duplicate_requires_connected_tab_and_remote_host_identity() {
    use crate::chrome::sftp::state::ConnectionStatus;
    let mut state = crate::chrome::sftp::state::SftpWorkspaceState::default();
    state.apply(SftpAction::OpenLocalTab(Right));
    let tab_id = state.right.active_tab_id.clone();
    let copy = SftpAction::DuplicateTab {
        side: Right,
        tab_id: tab_id.clone(),
        current_path: true,
    };
    let t = state.right.active_tab_mut().unwrap();
    t.is_local = false;
    t.fs_key = "host:synthetic".into();
    t.navigate_to("/test/工作");
    t.confirm_directory();
    state.apply(copy.clone());
    assert_eq!(state.right.tabs.len(), 1);
    for status in [
        ConnectionStatus::Idle,
        ConnectionStatus::Connecting,
        ConnectionStatus::Failed,
    ] {
        let t = state.right.active_tab_mut().unwrap();
        t.host_id = Some("synthetic".to_owned());
        t.connection_status = status;
        state.apply(copy.clone());
        assert_eq!(state.right.tabs.len(), 1);
    }
    state.right.active_tab_mut().unwrap().connection_status = ConnectionStatus::Connected;
    state.apply(copy.clone());
    let tab = state.right.active_tab().unwrap();
    assert_eq!(tab.history, ["/test/工作"]);
    assert_eq!(tab.fs_key, "host:synthetic");
    assert_ne!(tab.id, tab_id);
    state.apply(SftpAction::CloseTab {
        side: Right,
        tab_id,
    });
    state.apply(copy);
    assert_eq!(state.right.tabs.len(), 1);
}

#[::core::prelude::v1::test]
fn queue_reveal_copy_and_dismiss_are_keyboard_accessible() {
    use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferStatus};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let file = root.path().join("target/report.txt");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            row.id = "done".into();
            row.direction = SftpTransferDirection::Download;
            row.status = SftpTransferStatus::Completed;
            row.target_path = file.to_string_lossy().into_owned();
            row.details = Default::default();
            row.details.target_connection_id = Some(LOCAL_FS_KEY.into());
            s.sftp_state.transfers = vec![row];
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-tx-title-done");
    let key = |ui: &mut VisualTestContext, key: &'static str| {
        let keystroke = Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    for k in ["tab", "tab", "enter"] {
        key(&mut ui, k);
    }
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some(file.to_string_lossy().into_owned())
    );
    key(&mut ui, "tab");
    key(&mut ui, "space");
    assert!(ui.read(|cx| shell.read(cx).sftp_state.transfers.is_empty()));
    assert_eq!(fs::read(file).unwrap(), b"target");
}

#[::core::prelude::v1::test]
fn duplicate_remote_tab_holds_the_registered_filesystem_after_source_closes() {
    check_remote_duplicate(false);
}

#[::core::prelude::v1::test]
fn duplicate_remote_preserves_a_private_encoding_view_and_rejects_a_foreign_endpoint() {
    check_remote_duplicate(true);
}

fn check_remote_duplicate(private_view: bool) {
    use crate::chrome::sftp::state::ConnectionStatus;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let path = root
        .path()
        .join("target/folder")
        .to_string_lossy()
        .into_owned();
    let (id, key) = ui.update(|w, cx| {
        let result = shell.update(cx, |s, cx| {
            let host = HostEntry {
                group: None,
                companion_rdp: false,
                companion_vnc: false,
                vault_index: 0,
                notes: None,
                avatar: None,
                id: "synthetic".into(),
                label: "a".into(),
                hostname: "synthetic.invalid".into(),
                username: "user".into(),
                port: 22,
                distro: String::new(),
                protocol: HostProtocol::Ssh,
                domain: None,
                local_shell_name: None,
                tags: Vec::new(),
                created_at: 0,
            };

            let endpoint = s.sftp_endpoint_key(&host);
            let key = if private_view {
                format!("{endpoint}#enc-{}", uuid::Uuid::new_v4())
            } else {
                endpoint
            };
            s.ungrouped_hosts.push(host.clone());
            s.sftp_controller.register_session(
                key.clone(),
                "fixture",
                std::sync::Arc::new(netcatty_transport::sftp::LocalFsSession::new(Some(
                    root.path().to_owned(),
                ))),
            );
            s.sftp_state
                .apply(SftpAction::OpenHostTab { side: Right, host });
            let t = s.sftp_state.right.active_tab_mut().unwrap();
            t.connection_status = ConnectionStatus::Connected;
            t.fs_key = key.clone();
            t.navigate_to(&path);
            t.confirm_directory();
            let id = t.id.clone();
            cx.notify();
            (id, key)
        });
        w.render_frame(cx);
        result
    });
    if private_view {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                for invalid in [
                    format!("host:other#sftp=unrelated#enc-{}", uuid::Uuid::new_v4()),
                    format!("{key}#enc-{}", uuid::Uuid::new_v4()),
                ] {
                    s.sftp_state.right.active_tab_mut().unwrap().fs_key = invalid;
                    s.handle_sftp_action(SftpAction::DuplicateTab {
                        side: Right, tab_id: id.clone(), current_path: true,
                    }, cx);
                    assert_eq!(s.sftp_state.right.tabs.len(), 2);
                }
                s.sftp_state.right.active_tab_mut().unwrap().fs_key = key.clone();
                cx.notify();
            });
            w.render_frame(cx);
        });
    }
    mouse(&mut ui, "sftp-tab-right-1", MouseButton::Right, false);
    click(&mut ui, "sftp-tab-menu-current-right");
    wait(&mut ui, "remote copy listed", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state.right.tabs.len() == 3
                && state
                    .right
                    .active_tab()
                    .is_some_and(|t| !t.loading && t.error.is_none() && t.fs_key == key)
        })
    });
    fs::write(root.path().join("target/folder/after.txt"), "new").unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::CloseTab {
                    side: Right,
                    tab_id: id,
                },
                cx,
            );
            s.handle_sftp_action(SftpAction::RefreshPane(Right), cx);
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "remote copy survives", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state.right.tabs.len() == 2
                && state
                    .raw_entries(&key, &path)
                    .iter()
                    .any(|e| e.name == "after.txt")
        })
    });

    let home = root.path().join("target").to_string_lossy().into_owned();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.right.active_tab_mut().unwrap();
            tab.home_path = home.clone();
            tab.navigate_to(&format!("{home}/no-longer-present"));
            tab.confirm_directory();
            let tab_id = tab.id.clone();
            s.handle_sftp_action(
                SftpAction::DuplicateTab {
                    side: Right,
                    tab_id,
                    current_path: true,
                },
                cx,
            );
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "missing remote path falls back to home", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.right.active_tab().unwrap();
            state.right.tabs.len() == 3
                && !tab.loading
                && tab.error.is_none()
                && tab.history == [home.as_str()]
                && tab.current_path == home
                && tab.path_input == home
        })
    });
}

#[::core::prelude::v1::test]
fn sftp_tab_accessibility_keyboard_menu_targets_inactive_tab_and_skips_disabled_copies() {
    use crate::chrome::sftp::state::ConnectionStatus;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let (first, second) = ui.update(|w, cx| {
        let ids = shell.update(cx, |s, cx| {
            let first = s.sftp_state.left.active_tab_id.clone();
            s.sftp_state.apply(SftpAction::DuplicateTab {
                side: Left,
                tab_id: first.clone(),
                current_path: true,
            });
            let pane = &mut s.sftp_state.left;
            pane.tabs[0].label = "A".into();
            pane.tabs[1].label = "a long label ".repeat(10);
            cx.notify();
            (first, pane.active_tab_id.clone())
        });
        w.render_frame(cx);
        ids
    });
    let short = ui.debug_bounds("sftp-tab-left-0").unwrap();
    let long = ui.debug_bounds("sftp-tab-left-1").unwrap();
    assert_eq!(short.size.width, px(100.));
    assert!((px(100.)..=px(180.)).contains(&long.size.width));
    let close = ui.debug_bounds("sftp-tab-close-left-0").unwrap();
    assert_eq!(close.size, size(px(16.), px(16.)));
    assert_eq!(short.right() - close.right(), px(13.));

    click(&mut ui, "sftp-tab-left-1");
    ui.simulate_keystrokes("shift-tab shift-tab contextmenu");
    wait(&mut ui, "inactive tab keyboard menu", |ui| {
        ui.debug_bounds("sftp-tab-menu-default-left").is_some()
    });
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.left.active_tab_id, second);
        assert_eq!(
            state.file_menu_position,
            point(short.left() + px(24.), short.bottom())
        );
    });
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "menu dismissed", |ui| {
        ui.debug_bounds("sftp-tab-menu-default-left").is_none()
    });
    ui.simulate_keystrokes("enter");
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.left.active_tab_id, first));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.left.tabs[1].connection_status = ConnectionStatus::Connecting;
            cx.notify();
        });
        w.render_frame(cx);
    });
    mouse(&mut ui, "sftp-tab-left-1", MouseButton::Right, false);
    let default = ui.debug_bounds("sftp-tab-menu-default-left").unwrap();
    let current = ui.debug_bounds("sftp-tab-menu-current-left").unwrap();
    let menu = ui.debug_bounds("sftp-tab-menu-left").unwrap();
    assert!(menu.size.width >= px(128.));
    assert_eq!(default.size.height, px(32.));
    assert_eq!(current.size.height, px(32.));
    assert_eq!(default.bottom(), current.top());
    click(&mut ui, "sftp-tab-menu-default-left");
    click(&mut ui, "sftp-tab-menu-current-left");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_popover.is_some());
        assert_eq!(state.left.tabs.len(), 2);
        assert_eq!(state.left.active_tab_id, first);
    });
}


#[::core::prelude::v1::test]
fn add_tab_activates_a_new_placeholder_on_either_side_before_host_selection() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    for (side, button, picker) in [
        (Left, "sftp-add-tab-left", "sftp-pick-local-left"),
        (Right, "sftp-add-tab-right", "sftp-pick-local-right"),
    ] {
        assert_eq!(ui.debug_bounds(button).unwrap().size.width, px(31.));
        click(&mut ui, button);
        wait(&mut ui, "new tab picker", |ui| ui.debug_bounds(picker).is_some());
        let id = ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let pane = state.pane(side);
            assert_eq!(pane.tabs.len(), 2);
            assert_eq!(state.focused_side, side);
            let tab = pane.active_tab().unwrap();
            assert!(tab.is_disconnected_placeholder() && !tab.can_duplicate());
            assert_eq!(tab.label, "New Tab");
            tab.id.clone()
        });
        click(&mut ui, picker);
        wait(&mut ui, "picker reuses the new tab", |ui| {
            ui.read(|cx| {
                let pane = shell.read(cx).sftp_state.pane(side);
                pane.tabs.len() == 2 && pane.active_tab().is_some_and(|tab|
                    tab.is_local && tab.id == id && tab.can_duplicate())
            })
        });
    }
}

#[::core::prelude::v1::test]
fn tab_menu_matches_two_electron_actions_and_shift_exposes_connection_actions() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = fixture(root.path(), false);
    for extended in [false, true] {
        super::shortcut_tests::mouse_with_modifiers(
            &mut ui, "sftp-tab-left-0", MouseButton::Right,
            Modifiers { shift: extended, ..Default::default() },
        );
        let menu = ui.debug_bounds("sftp-tab-menu-left").unwrap();
        let first = ui.debug_bounds("sftp-tab-menu-default-left").unwrap();
        let last = ui.debug_bounds("sftp-tab-menu-current-left").unwrap();
        assert_eq!(first.bottom(), last.top());
        if !extended {
            assert_eq!(menu.size.height, px(74.));
        }
        for id in ["sftp-tab-menu-close-left", "sftp-tab-menu-switch-left", "sftp-tab-menu-disconnect-left"] {
            assert_eq!(ui.debug_bounds(id).is_some(), extended, "{id}");
        }
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
    }
}
