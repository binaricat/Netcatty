use super::*;
use crate::chrome::sftp::state::{make_tab, BookmarkMenu, SftpPaneSide::Sidebar, SftpPopover};

#[cfg(unix)]
#[::core::prelude::v1::test]
fn sidebar_bookmarks_navigate_persist_and_restore_focus_after_layout_change() {
    use crate::chrome::sftp::sidebar_toolbar::KEY;

    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("local");
    let child = home.join("child");
    std::fs::create_dir_all(&child).unwrap();
    std::fs::write(child.join("nested.txt"), "child").unwrap();
    let profile = root.path().join("profile");
    let layout = |placement: &str| {
        serde_json::json!({
            "order":["bookmark", "copyPath"],
            "placement":{"bookmark":placement}
        })
    };
    let mut prefs = SettingsRuntime::open_in_dir(profile.clone()).unwrap();
    prefs
        .update_settings(|s| s.sftp_default_view_mode = "list".into())
        .unwrap();
    prefs
        .update_local_ui(KEY, |v: &mut serde_json::Value| *v = layout("show"))
        .unwrap();
    let (app, shell, mut ui) = window(&profile);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_controller.register_session(
                LOCAL_FS_KEY,
                "local",
                Arc::new(netcatty_transport::sftp::LocalFsSession::new(Some(
                    home.clone(),
                ))),
            );
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        })
    });
    until(&mut ui, "connected terminal", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.sidebar_terminal_id(cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        })
    });
    click(&mut ui, "terminal-toolbar-Sftp");
    until(&mut ui, "local home", |ui| {
        ui.debug_bounds("sp-sftp-entry-child").is_some()
    });
    assert!(
        ui.debug_bounds("sp-sftp-bookmarks").is_some(),
        "initial inline toolbar"
    );
    click(&mut ui, "sp-sftp-bookmarks");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_popover.is_none());
        assert_eq!(state.sidebar.bookmarks.len(), 1);
        assert_eq!(state.sidebar.bookmarks, state.local_bookmarks);
        assert_eq!(state.local_bookmarks[0].path, home.to_string_lossy());
    });
    for dismissal in ["same trigger", "escape", "outside"] {
        click(&mut ui, "sp-sftp-bookmarks");
        assert!(
            ui.debug_bounds("sftp-bm-panel-sidebar").is_some(),
            "before {dismissal}"
        );
        match dismissal {
            "same trigger" => click(&mut ui, "sp-sftp-bookmarks"),
            "escape" => ui.simulate_keystrokes("escape"),
            _ => click(&mut ui, "sp-sftp-copy-path"),
        }
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(
            ui.debug_bounds("sftp-bm-panel-sidebar").is_none(),
            "after {dismissal}"
        );
        ui.read(|cx| {
            assert!(
                shell.read(cx).sftp_state.active_popover.is_none(),
                "{dismissal}"
            )
        });
    }
    double(&mut ui, "sp-sftp-entry-child");
    until(&mut ui, "child directory", |ui| {
        ui.debug_bounds("sp-sftp-entry-nested.txt").is_some()
    });
    click(&mut ui, "sp-sftp-bookmarks");
    click(&mut ui, "add-global-sftp-bookmark");
    let (_other, reopened, other_ui) = window(&profile);
    other_ui.read(|cx| {
        let state = &reopened.read(cx).sftp_state;
        assert_eq!(state.global_bookmarks[0].path, child.to_string_lossy());
        assert_eq!(state.local_bookmarks[0].path, home.to_string_lossy());
    });
    click(&mut ui, "sp-sftp-bookmarks");
    click(&mut ui, "sftp-bm-item-sidebar-1");
    until(&mut ui, "bookmarked home", |ui| {
        ui.debug_bounds("sp-sftp-entry-child").is_some()
    });
    click(&mut ui, "sp-sftp-bookmarks");
    click(&mut ui, "sftp-bm-toggle-sidebar");
    assert!(ui.debug_bounds("sftp-bm-panel-sidebar").is_none());
    let place = |ui: &mut VisualTestContext, placement| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SetToolbarLayout(layout(placement)), cx);
            })
        });
        ui.run_until_parked();
    };
    place(&mut ui, "collapse");
    assert!(ui.debug_bounds("sp-sftp-bookmarks").is_none());
    click(&mut ui, "sftp-bm-cancel");
    ui.run_until_parked();
    ui.update(|w, cx| {
        let tab = shell.read(cx).sftp_state.sidebar.active_tab().unwrap();
        assert!(
            tab.bookmark_focus.get().unwrap().is_focused(w),
            "cancel must return focus to More"
        );
    });
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("sp-sftp-bookmarks").is_some(),
        "Enter on More must open overflow"
    );
    click(&mut ui, "sp-sftp-bookmarks");
    click(&mut ui, "sftp-bm-del-sidebar-1");
    assert!(
        ui.debug_bounds("sp-sftp-toolbar-menu").is_none(),
        "delete closes More"
    );
    assert!(ui.debug_bounds("sftp-bm-panel-sidebar").is_none());
    place(&mut ui, "show");
    click(&mut ui, "sftp-bm-confirm");
    ui.run_until_parked();
    ui.update(|w, cx| {
        let tab = shell.read(cx).sftp_state.sidebar.active_tab().unwrap();
        assert!(
            tab.bookmark_focus.get().unwrap().is_focused(w),
            "confirmation must return focus to Bookmarks"
        );
    });
    ui.simulate_keystrokes("space");
    ui.run_until_parked();
    assert!(ui.debug_bounds("sftp-bm-panel-sidebar").is_some());
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.local_bookmarks.is_empty());
        assert_eq!(state.sidebar.bookmarks, state.global_bookmarks);
    });
    click(&mut ui, "sp-sftp-bookmarks");
    place(&mut ui, "collapse");
    click(&mut ui, "sp-sftp-more");
    click(&mut ui, "sp-sftp-bookmarks");
    assert!(
        ui.debug_bounds("sp-sftp-toolbar-menu").is_some(),
        "More stays open until a leaf is selected"
    );
    click(&mut ui, "sftp-bm-item-sidebar-0");
    assert!(
        ui.debug_bounds("sp-sftp-toolbar-menu").is_none(),
        "navigation closes More"
    );
    assert!(ui.debug_bounds("sftp-bm-panel-sidebar").is_none());
    until(&mut ui, "global bookmark", |ui| {
        ui.debug_bounds("sp-sftp-entry-nested.txt").is_some()
    });
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
    app.quit();
}

#[::core::prelude::v1::test]
fn sidebar_bookmarks_rebind_host_scope_and_reject_stale_removal_and_rename() {
    use crate::runtime::vault_runtime::VaultRuntime;
    use netcatty_domain::models::{Host, SftpBookmark};

    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    for host in ["first", "second"] {
        vault
            .upsert_host(Host {
                id: host.into(),
                hostname: format!("{host}.test"),
                label: host.into(),
                username: "ops".into(),
                sftp_bookmarks: Some(vec![SftpBookmark {
                    id: "same".into(),
                    label: host.into(),
                    path: "/common".into(),
                    global: None,
                }]),
                ..Default::default()
            })
            .unwrap();
    }
    drop(vault);
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let bind = |state: &mut SftpWorkspaceState, host: &str| {
                state.sidebar.tabs = vec![make_tab(
                    "terminal",
                    host,
                    false,
                    Some(host.into()),
                    host,
                    "/other",
                    false,
                )];
                state.sidebar.active_tab_id = "terminal".into();
                state.refresh_sidebar_bookmarks();
                assert_eq!(state.sidebar.bookmarks[0].label, host);
            };
            let open = SftpAction::TogglePopover(SftpPopover::Bookmarks(Sidebar));
            bind(&mut s.sftp_state, "first");
            s.handle_sftp_action(open.clone(), cx);
            let target = s.sftp_state.sidebar.bookmarks[0].clone();
            s.handle_sftp_action(
                SftpAction::RequestDeleteBookmark {
                    side: Sidebar,
                    bookmark: target,
                },
                cx,
            );
            assert!(s.sftp_state.active_modal.is_some());
            bind(&mut s.sftp_state, "second");
            assert!(s.sftp_state.active_modal.is_none());
            s.handle_sftp_action(
                SftpAction::DeleteBookmark {
                    side: Sidebar,
                    global: false,
                    bookmark_id: "same".into(),
                },
                cx,
            );
            let edit = uuid::Uuid::new_v4();
            s.handle_sftp_action(open, cx);
            s.handle_sftp_action(
                SftpAction::BookmarkMenu(BookmarkMenu::Rename {
                    edit,
                    id: "same".into(),
                    draft: "draft".into(),
                    global: false,
                }),
                cx,
            );
            bind(&mut s.sftp_state, "first");
            assert!(s.sftp_state.active_popover.is_none());
            s.handle_sftp_action(
                SftpAction::RenameBookmark {
                    side: Sidebar,
                    global: false,
                    bookmark_id: "same".into(),
                    label: "wrong".into(),
                    edit,
                },
                cx,
            );
            s.handle_sftp_action(SftpAction::ToggleCurrentBookmark(Sidebar), cx);
            assert_eq!(s.sftp_state.sidebar.bookmarks.len(), 2);
            bind(&mut s.sftp_state, "second");
            assert_eq!(s.sftp_state.sidebar.bookmarks.len(), 1);
            s.sftp_state.sidebar.active_tab_id = "pending-terminal".into();
            s.sftp_state.refresh_sidebar_bookmarks();
            assert!(s.sftp_state.sidebar.bookmarks.is_empty());
        })
    });
    let saved = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    let first = saved.find_domain_host("first").unwrap();
    let items = first.sftp_bookmarks.as_ref().unwrap();
    assert_eq!(items[0].label, "first");
    assert_eq!(items[1].path, "/other");
    let second = saved.find_domain_host("second").unwrap();
    assert_eq!(second.sftp_bookmarks.as_ref().unwrap().len(), 1);
}
