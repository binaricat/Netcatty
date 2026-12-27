use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;

#[::core::prelude::v1::test]
fn switcher_stops_at_edges_and_activates_the_displayed_row() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            for id in ["quill-a", "quill-b"] {
                vault
                    .upsert_host(Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: "localhost".into(),
                        protocol: Some(serde_json::from_value("local".into()).unwrap()),
                        ..Default::default()
                    })
                    .unwrap();
            }
            s.refresh_named_rows();
        });
    });
    let open = |ui: &mut VisualTestContext, query: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
            });
            w.render_frame(cx);
        });
        ui.simulate_input(query);
        ui.update(|w, cx| w.render_frame(cx));
    };
    open(&mut ui, "quill");
    ui.simulate_keystrokes("up");
    assert_eq!(ui.read(|cx| shell.read(cx).quick_switcher_selected), 0);
    ui.simulate_keystrokes("down down down");
    assert_eq!(ui.read(|cx| shell.read(cx).quick_switcher_selected), 1);
    ui.simulate_keystrokes("enter");
    let tab_id = ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.quick_switcher_open);
        assert_eq!(s.tabs.len(), 1, "Enter must launch exactly one connection");
        assert_eq!(
            s.active_work_tab().unwrap().host_id.as_deref(),
            Some("quill-b")
        );
        s.active_tab_id.clone()
    });

    // The focused terminal's displayed title may differ from the title stored on the tab.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let ws = s.workspace_controller.get_workspace(&tab_id).unwrap();
            let sid = ws.read(cx).focused_session_id.clone();
            s.workspace_controller
                .sessions
                .get_session(&sid)
                .unwrap()
                .update(cx, |session, cx| {
                    session.custom_name = Some("mulberry".into());
                    cx.notify();
                });
            s.select_tab(SFTP_TAB_ID.into(), w, cx);
        });
    });
    open(&mut ui, "mulberry");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.quick_switcher_input.read(cx).value().as_ref(), "mulberry");
        assert!(s
            .presented_terminal_tabs(cx)
            .iter()
            .any(|t| t.id == tab_id && t.title == "mulberry"));
    });
    let row = Box::leak(format!("qs-tab-{tab_id}").into_boxed_str());
    assert!(
        ui.debug_bounds(row).is_some(),
        "visible result for {tab_id}"
    );
    ui.simulate_keystrokes("enter");
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), tab_id);

    open(&mut ui, "noquillmatchesanywhere");
    ui.simulate_keystrokes("down up enter");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.quick_switcher_selected, 0);
        assert!(s.quick_switcher_open);
        assert_eq!(s.active_tab_id, tab_id);
    });
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&tab_id, cx)));
    app.quit();
}

#[::core::prelude::v1::test]
fn sftp_picker_filters_consecutive_input_and_keeps_added_tabs_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::ui_test_support::offline_window(dir.path());
    let original = ui.update(|w, cx| {
        let original = shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            for (id, label, hostname) in [
                ("one", "Zulu", "lab-west.invalid"),
                ("two", "Lab East", "east.invalid"),
                ("three", "Alpha", "north.invalid"),
            ] {
                vault.upsert_host(Host {
                    id: id.into(), label: label.into(), hostname: hostname.into(),
                    ..Default::default()
                }).unwrap();
            }
            s.refresh_named_rows();
            s.set_active_tab_id(SFTP_TAB_ID.into());
            cx.notify();
            s.sftp_state.left.active_tab_id.clone()
        });
        w.render_frame(cx);
        original
    });
    let rows = |ui: &mut VisualTestContext, expected: &[&str]| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let mut visible = [
            ("Zulu", "sftp-pick-host-left-one"),
            ("Lab East", "sftp-pick-host-left-two"),
            ("Alpha", "sftp-pick-host-left-three"),
            ("Local", "sftp-pick-local-left"),
        ].into_iter().filter_map(|(name, id)| ui.debug_bounds(id).map(|b| (b.top(), name)))
            .collect::<Vec<_>>();
        visible.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert_eq!(visible.iter().map(|row| row.1).collect::<Vec<_>>(), expected);
    };
    click(&mut ui, "sftp-add-tab-left");
    let added = ui.read(|cx| shell.read(cx).sftp_state.left.active_tab_id.clone());
    assert_ne!(added, original);
    rows(&mut ui, &["Local", "Alpha", "Lab East", "Zulu"]);
    ui.simulate_keystrokes("down down");
    assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.host_picker_selected_index.get()), 2);
    ui.simulate_input("La");
    rows(&mut ui, &["Local", "Lab East", "Zulu"]);
    assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.host_picker_selected_index.get()), 0);
    ui.simulate_input("B-");
    rows(&mut ui, &["Local", "Zulu"]);
    ui.simulate_input("missing");
    rows(&mut ui, &["Local"]);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a backspace" } else { "ctrl-a backspace" });
    rows(&mut ui, &["Local", "Alpha", "Lab East", "Zulu"]);
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "sftp-add-tab-left");
    rows(&mut ui, &["Local", "Alpha", "Lab East", "Zulu"]);
    ui.simulate_input("\u{feff} NoRtH \u{feff}");
    rows(&mut ui, &["Local", "Alpha"]);
    ui.simulate_input("\u{85}");
    rows(&mut ui, &["Local"]);
    ui.simulate_keystrokes("escape");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_popover.is_none());
        assert!(state.right.tabs.is_empty());
        assert_eq!(state.left.tabs.len(), 3);
        assert_eq!(state.left.tabs[0].id, original);
        assert_eq!(state.left.tabs[1].id, added);
        assert_eq!(state.left.tabs[2].id, state.left.active_tab_id);
        assert!(state.left.tabs[1..].iter().all(|tab| tab.is_disconnected_placeholder()));
    });
}

#[::core::prelude::v1::test]
fn sftp_picker_arrows_and_enter_target_the_highlight_in_each_pane() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            for id in ["alpha", "beta"] {
                v.upsert_host(Host {
                    id: id.into(),
                    label: id.into(),
                    hostname: "127.0.0.1".into(),
                    port: Some(1),
                    ..Default::default()
                })
                .unwrap();
            }
            s.refresh_named_rows();
            s.select_tab(SFTP_TAB_ID.into(), w, cx);
        });
        w.render_frame(cx);
    });
    let (left_tabs, right_tabs) = ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        (state.left.tabs.len(), state.right.tabs.len())
    });
    click(&mut ui, "sftp-add-tab-left");
    ui.simulate_keystrokes("up enter");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_popover.is_none());
        assert_eq!(state.left.tabs.len(), left_tabs + 1);
        assert!(state.left.active_tab().unwrap().host_id.is_none());
    });
    click(&mut ui, "sftp-empty-select-host-right");
    ui.simulate_keystrokes("down down down");
    assert_eq!(
        ui.read(|cx| shell.read(cx).sftp_state.host_picker_selected_index.get()),
        2
    );
    ui.simulate_input("beta");
    assert_eq!(
        ui.read(|cx| shell.read(cx).sftp_state.host_picker_selected_index.get()),
        0
    );
    ui.simulate_keystrokes("down down enter");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_popover.is_none());
        assert_eq!(state.right.tabs.len(), right_tabs + 1);
        assert_eq!(
            state.right.active_tab().unwrap().host_id.as_deref(),
            Some("beta")
        );
        assert!(state.left.active_tab().unwrap().host_id.is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn alt_enter_on_a_host_row_connects_like_enter_for_non_plugin_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault
                .upsert_host(Host {
                    id: "quill-alt".into(),
                    label: "quill-alt".into(),
                    hostname: "localhost".into(),
                    protocol: Some(serde_json::from_value("local".into()).unwrap()),
                    ..Default::default()
                })
                .unwrap();
            s.refresh_named_rows();
        });
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
        });
        w.render_frame(cx);
    });
    ui.simulate_input("quill-alt");
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_keystrokes("alt-enter");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.quick_switcher_open, "Alt+Enter must act like Enter on a host row");
        assert_eq!(s.tabs.len(), 1, "Alt+Enter must launch exactly one connection");
        assert_eq!(
            s.active_work_tab().unwrap().host_id.as_deref(),
            Some("quill-alt")
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn switcher_keeps_vault_order_across_groups_and_opens_first_tied_host() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts = [None, Some("Zulu"), Some("Alpha"), Some("Zulu")]
                .into_iter().enumerate().map(|(index, group)| Host {
                    id: format!("q{index}"),
                    group: group.map(str::to_owned),
                    label: if index == 3 { "Desk Alpha" } else { "Desk Twin" }.into(),
                    hostname: "localhost".into(),
                    protocol: Some(serde_json::from_value("local".into()).unwrap()),
                    ..Default::default()
                }).collect();
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
        });
        w.render_frame(cx);
    });
    for (query, expected) in [("", "0123"), ("Desk", "3012"), ("Twin", "012")] {
        ui.update(|w, cx| {
            shell.read(cx).quick_switcher_input.clone().update(cx, |i, cx| i.set_value(query, w, cx));
            w.render_frame(cx);
            w.render_frame(cx);
        });
        if query.is_empty() {
            let list = ui.debug_bounds("quick-switcher-list").unwrap();
            let first = ui.debug_bounds("qs-host-q0").unwrap();
            assert_eq!(first.top() - list.top(), px(32.), "header and selected host must be visible");
            assert!(first.bottom() <= list.bottom());
        }
        let mut rows = ["qs-host-q0", "qs-host-q1", "qs-host-q2", "qs-host-q3"]
            .into_iter().zip("0123".chars())
            .filter_map(|(id, n)| ui.debug_bounds(id).map(|b| (b.origin.y, n)))
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert_eq!(rows.iter().map(|(_, n)| *n).collect::<String>(), expected, "{query:?}");
    }
    ui.simulate_keystrokes("enter");
    let tab_id = ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_work_tab().unwrap().host_id.as_deref(), Some("q0"));
        s.active_tab_id.clone()
    });
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&tab_id, cx)));
    app.quit();
}

#[::core::prelude::v1::test]
fn switcher_result_rows_fill_virtual_slot_excluding_scrollbar_gutter() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = super::ui_test_support::offline_window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts = (0..12).map(|index| Host {
                id: format!("fill-{index:02}"),
                label: format!("Fill Row {index:02}"),
                hostname: format!("fill-{index:02}.invalid"),
                username: "lab".into(),
                ..Default::default()
            }).collect();
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
            s.quick_shells = vec![netcatty_transport::LocalShellInfo {
                id: "width-shell".into(),
                name: "Width Shell".into(),
                path: "/bin/sh".into(),
                args: vec![],
                is_default: true,
            }];
        });
        w.render_frame(cx);
    });
    for (query, row_id, gutter) in [
        ("Fill Row 00", "qs-host-fill-00", 0.),
        ("ssh lab@quickswitch.invalid:22", "qs-direct-connect", 0.),
        ("Width Shell", "qs-shell-width-shell", 0.),
        ("Vaults", "qs-tab-vault", 0.),
        ("Fill Row", "qs-host-fill-00", 10.),
    ] {
        ui.update(|w, cx| {
            shell.read(cx).quick_switcher_input.clone().update(cx, |i, cx| i.set_value(query, w, cx));
            w.render_frame(cx);
            w.render_frame(cx);
        });
        let list = ui.debug_bounds("quick-switcher-list").expect("result viewport");
        let row = ui.debug_bounds(row_id).expect(row_id);
        assert!(
            (row.left() - list.left()).abs() < px(1.)
                && (row.right() + px(gutter) - list.right()).abs() < px(1.),
            "{query}: row {row:?}, viewport {list:?}, expected gutter {gutter}"
        );
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn switcher_workspace_button_takes_tab_and_activates_without_opening_a_result() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    for key in ["enter", "space"] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx));
            w.render_frame(cx);
        });
        ui.simulate_input("files");
        ui.simulate_keystrokes("tab");
        let search_focused = |ui: &mut VisualTestContext| ui.update(|w, cx| {
            shell.read(cx).quick_switcher_input.focus_handle(cx).is_focused(w)
        });
        assert!(!search_focused(&mut ui));
        ui.simulate_keystrokes("shift-tab");
        assert!(search_focused(&mut ui));
        ui.simulate_keystrokes("tab");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(!search_focused(&mut ui), "second Tab before {key}");
        let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
        ui.simulate_event(gpui_kit::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
        ui.run_until_parked();
        ui.read(|cx| {
            let s = shell.read(cx);
            assert!(!s.quick_switcher_open, "activating with {key}");
            assert!(s.workspace_add_dialog.is_some());
            assert_ne!(s.active_tab_id, SFTP_TAB_ID);
        });
        click(&mut ui, "workspace-add-cancel");
    }
}
