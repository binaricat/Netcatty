use super::*;
use crate::backend::{BroadcastBus, BroadcastScope, RecordingByteSink};
use crate::compose_snippets::RunOptions;
use crate::input::font_zoom::Bindings;
use crate::{SessionStatus, TerminalConfig};
use gpui_kit::test::TestWindowExt;
use gpui_kit::TestAppContext;
use netcatty_ui::prelude::NcHotkeyScheme;

#[::core::prelude::v1::test]
fn snippet_shortcut_uses_active_pane_and_workspace_unless_recipients_are_explicit() {
    let mut app = TestAppContext::single();
    let bus = BroadcastBus::new();
    let local = RecordingByteSink::new();
    let peer = RecordingByteSink::new();
    let other = RecordingByteSink::new();
    let snippet = ComposeSnippet {
        id: "demo".into(),
        label: "demo".into(),
        command: "one\r\ntwo".into(),
        package: Some("/Ops".into()),
    };
    let sessions = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Bindings {
            mac_wheel: false,
            disabled: true,
            keys: vec![],
            application_keys: vec![],
            menu_scheme: NcHotkeyScheme::Disabled,
            menu_chords: vec![],
        });
        let mut lib = Library::default();
        lib.snippets.push(snippet.clone());
        lib.options.insert(
            snippet.id.clone(),
            RunOptions {
                shortkey: Some(
                    if cfg!(target_os = "macos") {
                        "⌃+⇧+J"
                    } else {
                        "Ctrl+Shift+J"
                    }
                    .into(),
                ),
                target_ids: vec!["other".into()],
                no_auto_run: true,
                ..Default::default()
            },
        );
        cx.set_global(lib);
        [
            ("a", local.clone()),
            ("b", peer.clone()),
            ("other", other.clone()),
        ]
        .map(|(id, sink)| {
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id,
                    id,
                    "fixture",
                    "ssh",
                    sink,
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                s.host_id = Some(id.into());
                s.set_status(SessionStatus::Connected, cx);
                s.attach_broadcast(bus.clone());
            });
            bus.set_session_workspace(
                id,
                Some(if id == "other" { "separate" } else { "pair" }.into()),
            );
            session
        })
    });
    let (view, ui) =
        app.add_window_view(|_, cx| TerminalView::new(sessions[0].clone(), Default::default(), cx));
    ui.update(|w, cx| {
        w.render_frame(cx);
        view.read(cx).focus_handle.clone().focus(w, cx);
        sessions[0].read(cx).engine.feed_bytes(b"\x1b[?2004h");
        w.render_frame(cx);
    });
    let block = "\x1b[200~one\ntwo\x1b[201~";
    ui.simulate_keystrokes("ctrl-shift-j");
    assert_eq!(local.written_utf8(), block);
    assert_eq!(peer.written_utf8(), "");
    assert_eq!(other.written_utf8(), "");
    bus.set_scope(BroadcastScope::Workspace);
    ui.simulate_keystrokes("ctrl-shift-j");
    assert_eq!(local.written_utf8(), block.repeat(2));
    assert_eq!(peer.written_utf8(), block);
    assert_eq!(other.written_utf8(), "");
    ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.send_focused_command(snippet.clone(), w, cx);
            sessions[0].read(cx).engine.set_explicit_sensitive_input(true);
            v.send_focused_command(snippet.clone(), w, cx);
            // A one-pane workspace run is still a bulk operation.
            v.send_library_command(snippet.clone(), vec![sessions[0].clone()], w, cx);
            v.send_library_command(snippet, vec![sessions[2].clone()], w, cx)
        });
    });
    assert_eq!(other.written_utf8(), "one\ntwo");
    assert_eq!(local.written_utf8(), block.repeat(4));
    assert_eq!(peer.written_utf8(), block);
}

#[::core::prelude::v1::test]
fn snippet_confirmation_uses_original_no_auto_run_after_catalog_refresh() {
    let mut app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        let mut lib = Library::default();
        lib.snippets.push(ComposeSnippet {
            id: "demo".into(),
            label: "Demo".into(),
            command: "check {{arg}} {{arg:second}} {{suffix:}}{{.Name}}".into(),
            package: None,
        });
        lib.options.insert(
            "demo".into(),
            RunOptions {
                no_auto_run: true,
                ..Default::default()
            },
        );
        cx.set_global(lib);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "a",
                "a",
                "fixture",
                "ssh",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        session
    });
    let (view, ui) =
        app.add_window_view(|_, cx| TerminalView::new(session.clone(), Default::default(), cx));
    ui.update(|w, cx| {
        w.render_frame(cx);
        view.update(cx, |v, cx| v.activate_snippet_shortcut("demo", w, cx));
        w.render_frame(cx);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("quick-variable-arg").is_some());
    assert!(ui.debug_bounds("quick-variable-suffix").is_some());
    assert!(ui.debug_bounds("quick-variable-.Name").is_none());
    ui.simulate_keystrokes("enter");
    assert_eq!(sink.written_utf8(), "");
    ui.simulate_input("value");
    ui.update(|w, cx| {
        cx.global_mut::<Library>().options.clear();
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert_eq!(sink.written_utf8(), "check value value {{.Name}}");
    ui.update(|_, cx| assert_eq!(cx.global::<Library>().variables["demo"]["arg"], "value"));

    // A delayed confirmation must not answer a replacement connection.
    ui.update(|w, cx| {
        let snippet = cx.global::<Library>().snippets[0].clone();
        session.read(cx).engine.set_explicit_sensitive_input(true);
        view.update(cx, |v, cx| v.send_focused_command(snippet, w, cx));
        w.render_frame(cx);
        session.update(cx, |s, _| s.connection_attempt += 1);
    });
    ui.simulate_input("private");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(ui.debug_bounds("quick-variable-arg").is_none());
    assert_eq!(sink.written_utf8(), "check value value {{.Name}}");
    ui.update(|_, cx| assert_eq!(cx.global::<Library>().variables["demo"]["arg"], "value"));
}

#[::core::prelude::v1::test]
fn snippet_pacing_preserves_final_enter_and_never_scrolls_per_receipt() {
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "a",
                "a",
                "fixture",
                "ssh",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| {
            s.set_status(SessionStatus::Connected, cx);
            s.config.scroll_on_input = true;
            s.config.scroll_on_key_press = false;
            s.engine.feed_bytes(&b"old output\r\n".repeat(160));
            s.engine.scroll_display(15);
            s.send_library_command(
                "one\r\ntwo\n",
                RunOptions {
                    line_delay: true,
                    ..Default::default()
                },
                false,
                cx,
            );
        });
        session
    });
    app.run_until_parked();
    assert_eq!(sink.written_utf8(), "one\r");
    app.update(|cx| {
        let engine = &session.read(cx).engine;
        assert_eq!(engine.snapshot(false).display_offset, 0);
        engine.scroll_display(7);
    });
    for expected in ["one\rtwo\r", "one\rtwo\r\r"] {
        app.background_executor
            .advance_clock(std::time::Duration::from_millis(251));
        app.run_until_parked();
        assert_eq!(sink.written_utf8(), expected);
        app.update(|cx| assert_eq!(session.read(cx).engine.snapshot(false).display_offset, 7));
    }
    app.update(|cx| {
        session.update(cx, |s, cx| {
            s.engine.feed_bytes(b"\x1b[?2004h");
            s.send_library_command("three\rfour", RunOptions::default(), false, cx);
            assert_eq!(s.engine.snapshot(false).display_offset, 7);
            s.config.scroll_on_input = false;
            s.config.scroll_on_key_press = true;
            s.send_library_command("five\nsix", RunOptions::default(), false, cx);
            assert_eq!(s.engine.snapshot(false).display_offset, 0);
        })
    });
    assert_eq!(
        sink.written_utf8(),
        "one\rtwo\r\r\x1b[200~three\nfour\x1b[201~\r\x1b[200~five\nsix\x1b[201~\r"
    );
}

#[::core::prelude::v1::test]
fn history_panel_paste_and_run_share_snippet_framing_scroll_and_broadcast_guards() {
    let app = TestAppContext::single();
    let bus = BroadcastBus::new();
    let local = RecordingByteSink::new();
    let peer = RecordingByteSink::new();
    let other = RecordingByteSink::new();
    let sessions = app.update(|cx| {
        gpui_kit::init(cx);
        [
            ("history-source", local.clone()),
            ("history-peer", peer.clone()),
            ("history-other", other.clone()),
        ]
        .map(|(id, sink)| {
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id,
                    id,
                    "fixture",
                    "ssh",
                    sink,
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                s.set_status(SessionStatus::Connected, cx);
                s.attach_broadcast(bus.clone());
            });
            bus.set_session_workspace(
                id,
                Some(
                    if id == "history-other" {
                        "separate"
                    } else {
                        "pair"
                    }
                    .into(),
                ),
            );
            session
        })
    });
    bus.set_scope(BroadcastScope::Workspace);
    app.update(|cx| {
        sessions[0].update(cx, |s, cx| {
            s.config.scroll_on_input = true;
            s.config.scroll_on_key_press = true;
            s.engine.feed_bytes(&b"old output\r\n".repeat(160));
            s.engine.feed_bytes(b"\x1b[?2004h");
            for (text, run, expected) in [
                ("one", false, "one"),
                ("one", true, "one\r"),
                ("one\r\ntwo", false, "\x1b[200~one\ntwo\x1b[201~"),
                ("one\r\ntwo", true, "\x1b[200~one\ntwo\x1b[201~\r"),
            ] {
                s.engine.scroll_display(12);
                s.insert_history_command(text, run, cx);
                assert_eq!(local.written_utf8(), expected);
                assert_eq!(peer.written_utf8(), expected);
                assert_eq!(other.written_utf8(), "");
                assert_eq!(s.engine.snapshot(false).display_offset, 0);
                local.writes.lock().clear();
                peer.writes.lock().clear();
            }
            s.engine.set_explicit_sensitive_input(true);
            s.insert_history_command("protected", true, cx);
            assert_eq!(peer.written_utf8(), "");
            s.engine.set_explicit_sensitive_input(false);
            sessions[1]
                .read(cx)
                .engine
                .set_explicit_sensitive_input(true);
            s.insert_history_command("draft", false, cx);
            assert_eq!(peer.written_utf8(), "");
            sessions[1]
                .read(cx)
                .engine
                .set_explicit_sensitive_input(false);
            bus.set_scope(BroadcastScope::Off);
            s.config.disable_bracketed_paste = true;
            s.insert_history_command("one\r\ntwo", false, cx);
            assert_eq!(local.written_utf8(), "protected\rdraftone\ntwo");
            local.writes.lock().clear();
            s.config.disable_bracketed_paste = false;
            s.insert_history_command("one\x1b[201~\ntwo", false, cx);
            assert_eq!(local.written_utf8(), "\x1b[200~one␛[201~\ntwo\x1b[201~");
            s.set_status(SessionStatus::Disconnected, cx);
            s.insert_history_command("stale", true, cx);
            assert_eq!(local.writes.lock().len(), 1);
            assert_eq!(peer.written_utf8(), "");
        })
    });
}
