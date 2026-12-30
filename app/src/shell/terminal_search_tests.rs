use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use std::time::{Duration, Instant};

#[cfg(unix)]
#[::core::prelude::v1::test]
fn terminal_search_is_shared_across_live_panes_and_restores_after_restart() {
    let profile = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    vault
        .upsert_host(
            serde_json::from_value(serde_json::json!({
                "id":"search-test", "label":"Search", "protocol":"local", "hostname":"localhost",
                "localShell":"/bin/sh", "localShellArgs":["-i"], "localStartDir":profile.path()
            }))
            .unwrap(),
        )
        .unwrap();
    let (app, shell, mut ui) = window(profile.path());
    let (first, tab) = ui.update(|w, cx| {
        bind_global_keybindings(cx);
        shell.update(cx, |s, cx| {
            s.activate_vault_host("search-test".into(), w, cx);
            let tab = s.active_tab_id.clone();
            let ws = s.workspace_controller.get_workspace(&tab).unwrap();
            let workspace = ws.read(cx);
            (workspace.panes[&workspace.focused_session_id].clone(), tab)
        })
    });
    let session = ui.read(|cx| first.read(cx).session.clone());
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        if ui.update(|w, cx| {
            w.render_frame(cx);
            session.read(cx).status == netcatty_terminal::backend::SessionStatus::Connected
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "local terminal did not open");
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(
                bytes::Bytes::from_static(b"printf 'NCT%s\\n' SEARCHMARK; exec cat >/dev/null\r"),
                cx,
            )
        })
    });
    while !ui.read(|cx| {
        session
            .read(cx)
            .screen_snapshot_text(50)
            .contains("NCTSEARCHMARK")
    }) {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "local shell did not print the marker"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    click(&mut ui, "terminal-toolbar-Search");
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.input("nctsearchmark", cx);
        w.render_frame(cx);
    });
    assert_eq!(
        ui.read(|cx| session.read(cx).copy_selection()).as_deref(),
        Some("NCTSEARCHMARK")
    );
    let first_results = ui.read(|cx| session.read(cx).search.matches.clone());
    ui.update(|_, cx| session.update(cx, |s, cx| s.scroll_lines(1, cx)));
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(250));
    ui.run_until_parked();
    assert!(
        ui.read(|cx| Arc::ptr_eq(&first_results, &session.read(cx).search.matches)),
        "scrolling rebuilt the search results without any new output"
    );
    ui.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(bytes::Bytes::from_static(b"NCTSEARCHMARK\r"), cx)
        })
    });
    let until = Instant::now() + Duration::from_secs(10);
    while !ui.read(|cx| session.read(cx).search.matches.len() > first_results.len()) {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(30));
        ui.run_until_parked();
        assert!(
            Instant::now() < until,
            "new terminal output did not refresh the open search"
        );
        std::thread::sleep(Duration::from_millis(8));
    }
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    ui.simulate_keystrokes(find);
    ui.update(|w, cx| {
        w.render_frame(cx);
        let field = first.read(cx).terminal_search_field().unwrap();
        assert!(field.read(cx).focus_handle(cx).is_focused(w));
        assert_eq!(field.read(cx).selected_range(), 0..13);
    });
    let second = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.workspace_controller
                .split_focused_pane(
                    &tab,
                    "search-second",
                    "Other",
                    "local",
                    TerminalLaunchSpec::Local(LocalPtyConfig {
                        program: Some("/bin/sh".into()),
                        ..Default::default()
                    }),
                    netcatty_terminal::SplitDirection::Vertical,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
                .unwrap();
            let ws = s.workspace_controller.get_workspace(&tab).unwrap();
            cx.notify();
            ws.read(cx).panes["search-second"].clone()
        })
    });
    let other_session = ui.read(|cx| second.read(cx).session.clone());
    let until = Instant::now() + Duration::from_secs(12);
    let mut sent = false;
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(30));
        ui.run_until_parked();
        let ready = ui.update(|w, cx| {
            w.render_frame(cx);
            if !sent
                && other_session.read(cx).status
                    == netcatty_terminal::backend::SessionStatus::Connected
            {
                other_session.update(cx, |s, cx| {
                    s.send_input(
                        bytes::Bytes::from_static(
                            b"printf 'SIB%s\\n' LINGMARK; exec cat >/dev/null\r",
                        ),
                        cx,
                    )
                });
                sent = true;
            }
            other_session
                .read(cx)
                .screen_snapshot_text(50)
                .contains("SIBLINGMARK")
        });
        if ready {
            break;
        }
        assert!(
            Instant::now() < until,
            "second shell did not print its marker"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.update(|w, cx| {
        assert!(other_session.read(cx).search.open);
        assert!(other_session.read(cx).search.query.is_empty());
        let field = second.read(cx).terminal_search_field().unwrap();
        field.read(cx).focus_handle(cx).focus(w, cx);
        w.input("siblingmark", cx);
    });
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(
            other_session.read(cx).copy_selection().as_deref(),
            Some("SIBLINGMARK")
        );
        assert_eq!(session.read(cx).search.query, "nctsearchmark");
        let field = second.read(cx).terminal_search_field().unwrap();
        field.update(cx, |s, cx| s.select_all(w, cx));
    });
    ui.simulate_keystrokes("backspace");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(other_session.read(cx).search.query.is_empty());
        other_session.update(cx, |s, cx| s.select_all(cx));
        assert!(
            other_session
                .read(cx)
                .copy_selection()
                .unwrap()
                .contains("SIBLINGMARK")
        );
        let field = first.read(cx).terminal_search_field().unwrap();
        field.read(cx).focus_handle(cx).focus(w, cx);
        w.render_frame(cx);
        assert!(field.read(cx).focus_handle(cx).is_focused(w));
    });
    let rows_with_search = ui.read(|cx| other_session.read(cx).engine.dimensions().1);
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(!session.read(cx).search.open);
        assert!(session.read(cx).search.matches.is_empty());
        assert!(session.read(cx).copy_selection().is_none());
        let other = second.read(cx).session.read(cx);
        assert!(!other.search.open);
        // Both search bars close. xterm clears even a manual selection when
        // the sibling grid gains rows, but its text remains selectable.
        assert!(other.engine.dimensions().1 > rows_with_search);
        assert!(other.copy_selection().is_none());
        other_session.update(cx, |s, cx| s.select_all(cx));
        assert!(other_session.read(cx).copy_selection()
            .is_some_and(|s| s.contains("SIBLINGMARK")));
        assert!(first.read(cx).focus_handle(cx).is_focused(w));
    });
    ui.simulate_keystrokes(find);
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(
            first
                .read(cx)
                .terminal_search_field()
                .unwrap()
                .read(cx)
                .value()
                .is_empty()
        );
        assert!(second.read(cx).session.read(cx).search.open);
    });
    click(&mut ui, "terminal-toolbar-Search");
    assert!(!ui.read(|cx| session.read(cx).search.open));
    click(&mut ui, "terminal-toolbar-Search");
    assert_eq!(
        SettingsRuntime::open_in_dir(profile.path().into())
            .unwrap()
            .local_ui::<bool>("netcatty_terminal_search_open_v1"),
        Some(true)
    );
    app.quit();
    let (restarted, shell, mut fresh) = window(profile.path());
    fresh.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("search-test".into(), w, cx);
            let ws = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap();
            let workspace = ws.read(cx);
            let restored = workspace.panes[&workspace.focused_session_id]
                .read(cx)
                .session
                .read(cx);
            assert!(restored.search.open);
            assert!(restored.search.query.is_empty());
        })
    });
    restarted.quit();
}

#[cfg(target_os = "macos")]
mod capture;
