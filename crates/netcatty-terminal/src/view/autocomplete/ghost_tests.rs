use super::*;
use crate::{RecordingByteSink, TerminalConfig};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{open_window, TestAppContext, VisualTestContext, WindowOptions};

const FULL: &str = "git checkout feature-one/test";

#[::core::prelude::v1::test]
fn ghost_accepts_successive_words_while_echo_is_pending_or_history_is_untracked() {
    for reliable in [true, false] {
        let app = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let (handle, view) = app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Preferences {
                enabled: true,
                popup: false,
                ghost: true,
                ..Default::default()
            });
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "ghost",
                    "Local",
                    "local",
                    "local",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            open_window(WindowOptions::default(), cx, |w, cx| {
                let v = cx.new(|cx| TerminalView::new(session, Default::default(), cx));
                v.read(cx).focus_handle.clone().focus(w, cx);
                v
            })
            .unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        let typed = if reliable { "gi" } else { "git checkout " };
        ui.update(|w, cx| {
            w.render_frame(cx);
            view.update(cx, |v, cx| {
                v.session.update(cx, |s, cx| {
                    s.engine.feed_bytes(b"user@host:~$ ");
                    s.send_input_local_only(Bytes::from_static(typed.as_bytes()), cx);
                    s.engine.feed_bytes(typed.as_bytes());
                    assert_eq!(s.engine.completion_line().unwrap().0, typed);
                });
                let c = &mut v.completion;
                c.ghost = Some(FULL.to_owned());
                c.visible_line = typed.into();
                c.baseline = typed.into();
                c.tracker.typed_buffer_reliable = reliable;
                if reliable {
                    c.tracker.typed_input_buffer = typed.into();
                }
                c.tracker.ghost.show(typed, FULL, 13 + typed.len(), 0);
            });
            w.render_frame(cx);
        });
        if reliable {
            ui.simulate_input("t");
            ui.simulate_keystrokes("ctrl-right");
            assert_eq!(sink.written_utf8(), "git checkout ");
        }
        ui.simulate_keystrokes("alt-right");
        assert_eq!(sink.written_utf8(), "git checkout feature-");
        ui.read(|cx| {
            let c = &view.read(cx).completion;
            assert_eq!(c.tracker.ghost.ghost_tail(), Some("one/test"));
            assert_eq!(c.tracker.typed_buffer_reliable, reliable);
        });
        ui.simulate_keystrokes("right");
        assert_eq!(sink.written_utf8(), FULL);
        ui.read(|cx| {
            let c = &view.read(cx).completion;
            assert_eq!(
                c.tracker.typed_input_buffer,
                if reliable { FULL } else { "" }
            );
            assert!(c.ghost.is_none());
            assert!(c.tracker.ghost.ghost_tail().is_none());
        });
    }
}
