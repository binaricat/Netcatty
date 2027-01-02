use super::*;
use crate::autocomplete::{PathEntryKind, PathListingRequest, PathQuery};
use crate::{TerminalByteSink, TerminalConfig};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{CursorStyle, TestAppContext, VisualTestContext};
use parking_lot::Mutex;

type Entries = Vec<(String, PathEntryKind)>;

#[::core::prelude::v1::test]
fn folder_navigation_delayed_echo_does_not_authorize_stale_tab() {
    for case in ["blur", "mismatch", "expired", "echo"] {
        fixture(|ui, view, sink| {
            sink.pending.lock().remove(0).try_send(vec![("one".into(), PathEntryKind::File)]).unwrap();
            ui.run_until_parked();
            ui.simulate_keystrokes("right down");
            ui.update(|w, cx| view.update(cx, |v, cx| {
                let c = &mut v.completion;
                assert_eq!(c.focused_folder, Some(0));
                c.pending_echo.as_mut().unwrap().1 -= ECHO_WAIT;
                for frame in ["cat dir/", "cat dir/o", "cat dir/on"] {
                    assert!(c.awaiting_shell_redraw(Some(frame)));
                }
                match case {
                    "blur" => {
                        v.session.update(cx, |s, _| { s.engine.feed_bytes(b"one"); });
                        w.blur(cx);
                    }
                    "mismatch" => {
                        assert!(!c.awaiting_shell_redraw(Some("cat dir/zzz")));
                        v.session.update(cx, |s, _| { s.engine.feed_bytes(b"zzz"); });
                    }
                    "echo" => {
                        assert!(!c.awaiting_shell_redraw(Some("cat dir/one")));
                        v.session.update(cx, |s, _| { s.engine.feed_bytes(b"one"); });
                    }
                    _ => {}
                }
                let event = KeyDownEvent {
                    keystroke: gpui_kit::Keystroke::parse("tab").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                };
                assert_eq!(v.handle_completion_key(&event, w, cx), case == "echo", "{case}");
            }));
            assert_eq!(&*sink.writes.lock(), b"one");
        });
    }
}

#[derive(Default)]
struct Fake {
    writes: Mutex<Vec<u8>>,
    pending: Mutex<Vec<async_channel::Sender<Entries>>>,
}
impl TerminalByteSink for Fake {
    fn send_bytes(&self, data: Bytes) {
        self.writes.lock().extend(data);
    }
    fn completion_paths(&self, _: PathListingRequest) -> Option<async_channel::Receiver<Entries>> {
        let (tx, rx) = async_channel::bounded(1);
        self.pending.lock().push(tx);
        Some(rx)
    }
    fn write_compose(&self, _: Bytes, _: bool) -> async_channel::Receiver<bool> {
        unreachable!()
    }
    fn resize(&self, _: u16, _: u16) {}
    fn close(&self) {}
    fn send_interrupt(&self) {}
}

fn fixture(run: impl FnOnce(&mut VisualTestContext, Entity<TerminalView>, Arc<Fake>)) {
    let mut app = TestAppContext::single();
    let sink = Arc::new(Fake::default());
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Preferences {
            enabled: true,
            popup: true,
            ghost: false,
            ..Default::default()
        });
        let s = cx.new(|cx| {
            TerminalSessionEntity::new(
                "local",
                "local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        s.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        s
    });
    let (view, ui) =
        app.add_window_view(|_, cx| TerminalView::new(session.clone(), Default::default(), cx));
    ui.update(|w, cx| {
        w.render_frame(cx);
        view.read(cx).focus_handle.clone().focus(w, cx);
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            let line = "cat dir/";
            v.session.update(cx, |s, cx| {
                s.engine.feed_bytes(b"user@host:~$ ");
                s.send_input_local_only(Bytes::from_static(line.as_bytes()), cx);
                s.engine.feed_bytes(line.as_bytes());
            });
            let c = &mut v.completion;
            c.visible_line = line.into();
            c.baseline = line.into();
            c.tracker.typed_input_buffer = line.into();
            c.tracker.typed_buffer_reliable = true;
            c.query_policy = Some((v.session.read(cx).completion_os, false, true));
            PathQuery::parse("cat d").unwrap().extend(
                &mut c.suggestions,
                vec![("dir".into(), PathEntryKind::Directory)],
                10,
            );
            c.selected = Some(0);
            let choice = c.suggestions[0].clone();
            v.open_completion_folder(choice, 0, false, cx);
        });
        w.render_frame(cx);
    });
    sink.writes.lock().clear();
    run(ui, view, sink);
}

#[::core::prelude::v1::test]
fn autocomplete_suggestions_use_pointing_hand_cursor() {
    fixture(|ui, _, sink| {
        sink.pending
            .lock()
            .remove(0)
            .try_send(vec![("one".into(), PathEntryKind::File)])
            .unwrap();
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));

        for selector in ["terminal-completion-0", "terminal-folder-0-0"] {
            let position = ui.debug_bounds(selector).unwrap().center();
            ui.simulate_mouse_move(position, None, Default::default());
            ui.read(|cx| {
                assert_eq!(
                    cx.debug_state()["windows"][0]["cursor_style"],
                    serde_json::json!(CursorStyle::PointingHand),
                    "{selector}"
                );
            });
        }
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_right_only_focuses_left_keeps_panel_escape_removes_it() {
    fixture(|ui, view, sink| {
        sink.pending
            .lock()
            .remove(0)
            .try_send(vec![
                ("one".into(), PathEntryKind::File),
                ("two".into(), PathEntryKind::File),
            ])
            .unwrap();
        ui.run_until_parked();
        ui.update(|_, cx| view.update(cx, |v, _| v.completion.folders[0].selection = 1));
        for (key, focus, panels) in [
            ("right", Some(0), 1),
            ("left", None, 1),
            ("right", Some(0), 1),
            ("escape", None, 0),
        ] {
            ui.simulate_keystrokes(key);
            assert_eq!(&*sink.writes.lock(), b"", "{key} must not edit the command");
            ui.read(|cx| {
                let c = &view.read(cx).completion;
                assert_eq!(c.focused_folder, focus, "{key}");
                assert_eq!(c.folders.len(), panels, "{key}");
                if panels > 0 {
                    assert_eq!(c.folders[0].selection, 0);
                }
                assert!(!c.suggestions.is_empty());
            });
        }
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_empty_listing_does_not_capture_right() {
    fixture(|ui, view, sink| {
        sink.pending.lock().remove(0).try_send(vec![]).unwrap();
        ui.run_until_parked();
        ui.simulate_keystrokes("right");
        assert_eq!(&*sink.writes.lock(), b"\x1b[C");
        ui.read(|cx| assert!(view.read(cx).completion.focused_folder.is_none()));
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_tab_accepts_focused_file_and_tracks_full_command() {
    fixture(|ui, view, sink| {
        sink.pending
            .lock()
            .remove(0)
            .try_send(vec![("one".into(), PathEntryKind::File)])
            .unwrap();
        ui.run_until_parked();
        ui.simulate_keystrokes("right tab");
        assert_eq!(&*sink.writes.lock(), b"one");
        ui.read(|cx| {
            let c = &view.read(cx).completion;
            assert!(c.suggestions.is_empty());
            assert_eq!(c.tracker.typed_input_buffer, "cat dir/one");
            assert!(c.tracker.typed_buffer_reliable);
        });
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_nested_pending_then_escape_unwinds_only_one_level() {
    fixture(|ui, view, sink| {
        sink.pending
            .lock()
            .remove(0)
            .try_send(vec![("child".into(), PathEntryKind::Directory)])
            .unwrap();
        ui.run_until_parked();
        ui.simulate_keystrokes("right right");
        ui.read(|cx| assert_eq!(view.read(cx).completion.focused_folder, Some(0)));
        sink.pending
            .lock()
            .remove(0)
            .try_send(vec![("one".into(), PathEntryKind::File)])
            .unwrap();
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(view.read(cx).completion.focused_folder, Some(1)));
        ui.simulate_keystrokes("escape");
        ui.read(|cx| {
            let c = &view.read(cx).completion;
            assert_eq!(c.focused_folder, Some(0));
            assert_eq!(c.folders.len(), 1);
        });
        assert!(sink.writes.lock().is_empty());
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_shift_enter_without_newline_confirms_directory_then_requeries_after_echo() {
    fixture(|ui, view, sink| {
        ui.update(|_, cx| {
            cx.set_global(crate::input::KeyboardPreferences {
                shift_enter: None,
                ..Default::default()
            })
        });
        sink.pending
            .lock()
            .remove(0)
            .try_send(vec![("child".into(), PathEntryKind::Directory)])
            .unwrap();
        ui.run_until_parked();
        ui.simulate_keystrokes("right shift-enter");
        assert_eq!(&*sink.writes.lock(), b"child/");
        ui.update(|w, cx| {
            let v = view.read(cx);
            assert!(v.completion.suggestions.is_empty());
            assert!(v.completion.dismissed.is_none());
            v.session.read(cx).engine.feed_bytes(b"child/");
            w.render_frame(cx);
            assert_eq!(view.read(cx).completion.baseline, "cat dir/child/");
        });
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_changing_selection_cancels_the_pending_child_and_only_previews_on_down() {
    fixture(|ui, view, sink| {
        sink.pending
            .lock()
            .remove(0)
            .try_send(vec![
                ("child".into(), PathEntryKind::Directory),
                ("two".into(), PathEntryKind::File),
            ])
            .unwrap();
        ui.run_until_parked();
        ui.simulate_keystrokes("right right");
        let old = sink.pending.lock().remove(0);
        assert!(!old.is_closed());
        assert!(sink.writes.lock().is_empty());
        ui.simulate_keystrokes("down");
        ui.run_until_parked();
        assert!(old.is_closed());
        assert_eq!(&*sink.writes.lock(), b"two");
        ui.read(|cx| {
            let c = &view.read(cx).completion;
            assert_eq!(c.focused_folder, Some(0));
            assert_eq!(c.folders.len(), 1);
            assert_eq!(c.tracker.typed_input_buffer, "cat dir/two");
        });
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_fast_arrows_and_confirmation_do_not_leak_to_shell() {
    for confirm in ["tab", "enter"] {
        fixture(|ui, view, sink| {
            sink.pending.lock().remove(0).try_send(vec![
                ("one".into(), PathEntryKind::File),
                ("two".into(), PathEntryKind::File),
            ]).unwrap();
            ui.run_until_parked();
            ui.simulate_keystrokes("right down up");
            ui.simulate_keystrokes(confirm);
            #[cfg(windows)]
            assert_eq!(&*sink.writes.lock(), format!("two{}cat dir/one", "\x08".repeat(11)).as_bytes(), "{confirm}");
            #[cfg(not(windows))]
            assert_eq!(&*sink.writes.lock(), b"two\x15cat dir/one", "{confirm}");
            ui.read(|cx| {
                let c = &view.read(cx).completion;
                assert!(c.suggestions.is_empty());
                assert_eq!(c.tracker.typed_input_buffer, "cat dir/one");
            });
        });
    }
}

#[::core::prelude::v1::test]
fn folder_navigation_fast_escape_dismisses_one_level_before_restoring_input() {
    fixture(|ui, view, sink| {
        sink.pending.lock().remove(0).try_send(vec![
            ("one".into(), PathEntryKind::File),
        ]).unwrap();
        ui.run_until_parked();
        ui.simulate_keystrokes("right down escape");
        assert_eq!(&*sink.writes.lock(), b"one");
        ui.read(|cx| {
            let c = &view.read(cx).completion;
            assert!(c.folders.is_empty());
            assert!(!c.suggestions.is_empty());
        });
        ui.simulate_keystrokes("escape");
        #[cfg(windows)]
        assert_eq!(&*sink.writes.lock(), format!("one{}cat dir/", "\x08".repeat(11)).as_bytes());
        #[cfg(not(windows))]
        assert_eq!(&*sink.writes.lock(), b"one\x15cat dir/");
    });
}

#[::core::prelude::v1::test]
fn folder_navigation_edit_dismisses_the_focused_listing_before_shell_echo() {
    for key in ["backspace", "delete", "home", "end", "x"] {
        fixture(|ui, view, sink| {
            sink.pending
                .lock()
                .remove(0)
                .try_send(vec![("next".into(), PathEntryKind::Directory)])
                .unwrap();
            ui.run_until_parked();
            ui.simulate_keystrokes("right");
            ui.read(|cx| assert_eq!(view.read(cx).completion.focused_folder, Some(0)));
            let pending = sink.pending.lock().remove(0);
            ui.simulate_keystrokes(key);
            ui.read(|cx| {
                let c = &view.read(cx).completion;
                assert_eq!(c.focused_folder, None, "{key}");
                assert!(c.folders.is_empty() && c.suggestions.is_empty(), "{key}");
            });
            assert!(!sink.writes.lock().is_empty(), "{key} must reach the shell");
            let _ = pending.try_send(vec![("late".into(), PathEntryKind::File)]);
            ui.run_until_parked();
            ui.read(|cx| assert!(view.read(cx).completion.folders.is_empty(), "{key}"));
        });
    }
}
