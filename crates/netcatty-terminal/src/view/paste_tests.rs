use super::wave2_ui_tests::click_selector;
use super::*;
use crate::backend::RecordingByteSink;
use crate::TerminalConfig;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{open_window, TestAppContext, VisualTestContext, WindowOptions};

pub(super) fn with_window(
    check: impl FnOnce(
        &mut VisualTestContext,
        Entity<TerminalView>,
        Entity<TerminalSessionEntity>,
        std::sync::Arc<RecordingByteSink>,
    ),
) {
    with_keyboard_window(false, check);
}

pub(super) fn with_keyboard_window(
    kitty_keyboard_protocol: bool,
    check: impl FnOnce(
        &mut VisualTestContext,
        Entity<TerminalView>,
        Entity<TerminalSessionEntity>,
        std::sync::Arc<RecordingByteSink>,
    ),
) {
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "preview",
                "Local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig {
                    kitty_keyboard_protocol,
                    confirm_before_multiline_paste: true,
                    multiline_paste_min_lines: 2,
                    copy_on_select: false,
                    ..Default::default()
                },
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| TerminalView::new(session, Default::default(), cx))
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let session = ui.update(|w, cx| {
        w.render_frame(cx);
        view.read(cx).session.clone()
    });
    check(&mut ui, view, session, sink);
}

pub(super) fn wait_for_auto_copy(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(80));
    ui.run_until_parked();
}

fn preview(ui: &mut VisualTestContext, session: &Entity<TerminalSessionEntity>, text: &str) {
    ui.update(|_, cx| session.update(cx, |s, cx| s.paste_text(text, false, cx)));
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("terminal-paste-preview").is_some());
}

#[::core::prelude::v1::test]
fn clipboard_whitespace_with_local_image_forwards_ctrl_v_only_for_blank_text() {
    use base64::Engine as _;
    use gpui_kit::{ClipboardEntry, ClipboardItem, Image, ImageFormat};

    with_window(|ui, view, _, sink| {
        for text in ["\u{feff}", " \u{feff}\n", "\u{feff}hello", "\u{85}"] {
            ui.update(|window, cx| {
                let mut item = ClipboardItem::new_string(text.into());
                let png = base64::engine::general_purpose::STANDARD
                    .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aS5QAAAAASUVORK5CYII=")
                    .unwrap();
                let image = Image::from_bytes(ImageFormat::Png, png);
                item.entries.push(ClipboardEntry::Image(image));
                cx.write_to_clipboard(item);
                view.update(cx, |v, cx| v.paste_clipboard(false, window, cx));
            });
        }
        assert_eq!(sink.written_utf8(), "\x16\x16hello\u{85}");
    });
}

#[::core::prelude::v1::test]
fn preview_dismiss_or_drag_off_send_does_not_submit() {
    with_window(|ui, view, session, sink| {
        preview(ui, &session, "aa\r\n🙂\rbb\n");
        ui.update(|w, cx| {
            assert!(matches!(
                session.read(cx).active_prompt,
                Some(TerminalPrompt::MultilinePasteConfirm {
                    line_count: 3,
                    char_count: 10,
                    ..
                })
            ));
            let input = view.read(cx).prompt_textarea.as_ref().unwrap().read(cx);
            assert_eq!(input.value().to_string(), "aa\n🙂\nbb\n");
            assert!(input.focus_handle(cx).is_focused(w));
        });
        let send = ui.debug_bounds("connection-action-Send").unwrap().center();
        let away = ui.debug_bounds("terminal-paste-preview").unwrap().center();
        ui.simulate_mouse_down(send, MouseButton::Left, Default::default());
        assert_eq!(sink.written_utf8(), "");
        ui.simulate_mouse_up(away, MouseButton::Left, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        click_selector(ui, "terminal-paste-close");
        ui.update(|w, cx| {
            assert!(session.read(cx).active_prompt.is_none());
            assert!(view.read(cx).focus_handle.is_focused(w));
        });
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn preview_submits_only_edited_text_and_preserves_blank_lines() {
    with_window(|ui, view, session, sink| {
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?2004h"));
        preview(ui, &session, "old\ntext");
        ui.update(|w, cx| {
            let ta = view.read(cx).prompt_textarea.clone().unwrap();
            ta.update(cx, |i, cx| i.set_value("edit\ntwo", w, cx));
            w.render_frame(cx);
        });
        click_selector(ui, "connection-action-Send");
        assert_eq!(sink.written_utf8(), "\x1b[200~edit\rtwo\x1b[201~");
        preview(ui, &session, "one\r\n\rtwo\n");
        click_selector(ui, "connection-action-Send line by line");
        ui.run_until_parked();
        for expected in ["one\r", "one\r\r", "one\r\rtwo\r", "one\r\rtwo\r"] {
            assert_eq!(
                sink.written_utf8(),
                format!("\x1b[200~edit\rtwo\x1b[201~{expected}")
            );
            ui.cx
                .background_executor
                .advance_clock(std::time::Duration::from_millis(251));
            ui.run_until_parked();
        }
    });
}

#[::core::prelude::v1::test]
fn pending_right_click_rechecks_mouse_ownership_on_release() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "select-word",
                long_press: true,
                copy_on_select: false,
                ..Default::default()
            }
            .publish(cx);
            session.read(cx).engine.feed_bytes(b"mouse text");
            w.render_frame(cx);
        });
        let at = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
        ui.update(|_, cx| {
            assert!(view.read(cx).right_press.is_some());
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b[?1000h\x1b[?1006h");
        });
        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
        ui.update(|_, cx| {
            assert!(view.read(cx).right_press.is_none());
            assert!(session.read(cx).copy_selection().is_none());
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b[?1000l\x1b[?1006l");
        });
        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
        ui.update(|_, cx| {
            assert!(session
                .read(cx)
                .copy_selection()
                .unwrap()
                .contains("mouse text"))
        });
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn header_respects_right_click_binding_and_shift_override() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "select-word",
                long_press: true,
                copy_on_select: false,
                ..Default::default()
            }
            .publish(cx);
            session.read(cx).engine.feed_bytes(b"title test");
            w.render_frame(cx);
        });
        let at = ui
            .debug_bounds("terminal-host-controls-preview")
            .unwrap()
            .center();
        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
        ui.update(|_, cx| assert!(view.read(cx).right_press.is_some()));
        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
        ui.update(|_, cx| {
            assert!(view.read(cx).context_menu.is_none());
            assert!(session
                .read(cx)
                .copy_selection()
                .is_some_and(|s| s.contains("title test")));
        });
        ui.simulate_mouse_down(
            at,
            MouseButton::Right,
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        ui.update(|_, cx| {
            assert!(matches!(
                view.read(cx).context_menu,
                Some((TerminalContextMenuKind::Canvas, _))
            ))
        });
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn selected_lines_use_confirmation_and_empty_edits_never_resubmit_original() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"line1\r\nline2");
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::SelectAll, w, cx);
                v.handle_chrome_action(TerminalChromeAction::PasteSelection, w, cx);
            });
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.render_frame(cx);
            let ta = view.read(cx).prompt_textarea.clone().unwrap();
            assert!(ta.read(cx).value().contains("line1\nline2"));
            ta.update(cx, |i, cx| i.set_value("", w, cx));
            w.render_frame(cx);
        });
        click_selector(ui, "connection-action-Send");
        assert_eq!(sink.written_utf8(), "");
        assert!(ui.read(|cx| session.read(cx).engine.has_selection()));
        preview(ui, &session, "first\nsecond");
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(session.read(cx).active_prompt.is_none());
            assert!(view.read(cx).focus_handle.is_focused(w));
        });
        assert_eq!(sink.written_utf8(), "");
    });
}

// TestAppContext::single stores the clipboard in TestPlatform's own in-memory mutex.
#[::core::prelude::v1::test]
fn short_right_and_middle_click_preview_copied_lines_but_holding_opens_menu() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "paste",
                middle: "paste",
                long_press: true,
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            session.read(cx).engine.feed_bytes(b"copy-a\r\ncopy-b");
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::SelectAll, w, cx);
            });
        });
        wait_for_auto_copy(ui);
        ui.update(|w, cx| {
            assert!(cx
                .read_from_clipboard()
                .unwrap()
                .text()
                .unwrap()
                .contains("copy-a\ncopy-b"));
            w.render_frame(cx);
        });
        let grid = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        let title = ui
            .debug_bounds("terminal-host-controls-preview")
            .unwrap()
            .center();
        for (at, button) in [(title, MouseButton::Right), (grid, MouseButton::Middle)] {
            ui.simulate_mouse_down(at, button, Default::default());
            ui.update(|_, cx| assert!(session.read(cx).active_prompt.is_none()));
            ui.simulate_mouse_up(at, button, Default::default());
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                w.render_frame(cx);
                assert!(view
                    .read(cx)
                    .prompt_textarea
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .value()
                    .contains("copy-a\ncopy-b"));
            });
            click_selector(ui, "connection-action-Cancel");
        }
        ui.simulate_mouse_down(grid, MouseButton::Right, Default::default());
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(501));
        ui.run_until_parked();
        ui.simulate_mouse_up(grid, MouseButton::Right, Default::default());
        ui.update(|_, cx| {
            assert!(matches!(
                view.read(cx).context_menu,
                Some((TerminalContextMenuKind::Canvas, _))
            ));
            assert!(session.read(cx).active_prompt.is_none());
        });
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn history_preview_preserves_local_middle_actions_and_forces_the_right_click_menu() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            let rows = (0..80).map(|n| format!("row {n}\r\n")).collect::<String>();
            session.read(cx).engine.feed_bytes(rows.as_bytes());
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006hfull screen");
            cx.write_to_clipboard(ClipboardItem::new_string("alpha\nbeta".into()));
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("shift-pageup");
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(view.read(cx).history_preview.is_some());
        });
        let at = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        for (button, middle, menu) in [
            (MouseButton::Right, "paste", true),
            (MouseButton::Middle, "context-menu", true),
            (MouseButton::Middle, "disabled", false),
            (MouseButton::Middle, "paste", false),
        ] {
            ui.update(|_, cx| {
                crate::input::MousePreferences {
                    right: "paste",
                    middle,
                    long_press: true,
                    ..Default::default()
                }
                .publish(cx);
            });
            ui.simulate_mouse_down(at, button, Default::default());
            ui.simulate_mouse_up(at, button, Default::default());
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                w.render_frame(cx);
            });
            assert_eq!(
                ui.debug_bounds("terminal-context-Clear Buffer").is_some(),
                menu,
                "{button:?} / {middle}"
            );
            let pasted = button == MouseButton::Middle && middle == "paste";
            ui.update(|_, cx| {
                assert_eq!(view.read(cx).history_preview.is_none(), pasted);
                assert_eq!(session.read(cx).active_prompt.is_some(), pasted);
            });
            if menu {
                ui.simulate_keystrokes("escape");
                ui.update(|w, cx| w.render_frame(cx));
            }
        }
        click_selector(ui, "terminal-paste-close");
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn history_menu_falls_back_to_same_pane_selection_without_auto_copying_hidden_text() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            let rows = (0..80).map(|n| format!("row {n}\r\n")).collect::<String>();
            let engine = &session.read(cx).engine;
            engine.feed_bytes(rows.as_bytes());
            engine.feed_bytes(b"\x1b[?1049h\x1b[Hlive selection");
            engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
            engine.update_selection(3, 0, Side::Right);
            assert_eq!(engine.copy_selection(true).as_deref(), Some("live"));
            cx.write_to_clipboard(ClipboardItem::new_string("initial".into()));
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("shift-pageup");
        ui.update(|w, cx| {
            w.render_frame(cx);
            let pane = view.read(cx);
            assert!(pane.history_preview.is_some());
            assert!(pane.display_selection(cx).is_none());
            assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "initial");
        });
        for id in ["terminal-context-Copy", "terminal-context-Paste Selection"] {
            let at = ui.debug_bounds("terminal-file-drop-target").unwrap().center();
            ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
            ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                w.render_frame(cx);
            });
            click_selector(ui, id);
            ui.update(|_, cx| {
                assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "live");
                assert_eq!(view.read(cx).history_preview.is_some(), id == "terminal-context-Copy");
            });
        }
        assert_eq!(sink.written_utf8(), "live");
        ui.simulate_keystrokes("shift-pageup");
        ui.update(|w, cx| {
            w.render_frame(cx);
            session.read(cx).engine.clear_selection();
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::PasteSelection, w, cx);
                assert!(v.history_preview.is_some());
            });
        });
        assert_eq!(sink.written_utf8(), "live");
    });
}

#[path = "paste_scroll_tests.rs"]
mod paste_scroll_tests;

#[path = "paste_selection_tests.rs"]
mod paste_selection_tests;

#[path = "tracked_click_tests.rs"]
mod tracked_click_tests;

#[path = "mouse_report_tests.rs"]
mod mouse_report_tests;

#[path = "paced_paste_tests.rs"]
mod paced_paste_tests;

#[path = "link_activation_tests.rs"]
mod link_activation_tests;

#[path = "paste_echo_tests.rs"]
mod paste_echo_tests;

#[::core::prelude::v1::test]
fn bracketed_paste_preserves_escape_text_without_forwarding_controls() {
    with_window(|ui, _, session, sink| {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.engine.feed_bytes(b"\x1b[?2004h");
                s.paste_text("a\x1b[31mB\x1b[0m", false, cx);
                s.paste_from_view("c\x1b[201~d", true, cx);
            });
        });
        let first = "\x1b[200~a␛[31mB␛[0m\x1b[201~\x1b[200~c␛[201~d\x1b[201~";
        assert_eq!(sink.written_utf8(), first);
        preview(ui, &session, "e\x1b[200~f\r\ng\x1b[201~");
        assert_eq!(sink.written_utf8(), first);
        click_selector(ui, "connection-action-Send");
        let confirmed = format!("{first}\x1b[200~e␛[200~f\rg␛[201~\x1b[201~");
        assert_eq!(sink.written_utf8(), confirmed);
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.engine.feed_bytes(b"\x1b[?2004l");
                s.paste_text("plain\x1b[31m", false, cx);
            });
        });
        assert_eq!(sink.written_utf8(), format!("{confirmed}plain\x1b[31m"));
    });
}

#[::core::prelude::v1::test]
fn right_press_drag_over_search_cancels_short_paste_and_hold_menu() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "paste",
                long_press: true,
                ..Default::default()
            }
            .publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("local test".into()));
            session.update(cx, |s, cx| s.set_search_open(true, cx));
            w.render_frame(cx);
            w.render_frame(cx);
        });
        let grid = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        let header = ui
            .debug_bounds("terminal-host-controls-preview")
            .unwrap()
            .center();
        let search = ui.debug_bounds("terminal-search-bar").unwrap().center();
        for at in [grid, header] {
            for wait in [100, 501] {
                ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
                ui.update(|w, cx| {
                    assert!(view.read(cx).right_press.is_some());
                    w.render_frame(cx);
                });
                ui.simulate_mouse_move(search, Some(MouseButton::Right), Default::default());
                ui.run_until_parked();
                ui.cx
                    .background_executor
                    .advance_clock(std::time::Duration::from_millis(wait));
                ui.run_until_parked();
                ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
                ui.update(|_, cx| {
                    assert!(view.read(cx).context_menu.is_none());
                    assert!(view.read(cx).right_press.is_none());
                });
                assert_eq!(sink.written_utf8(), "");
            }
        }
        ui.simulate_mouse_down(grid, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(grid, MouseButton::Right, Default::default());
        assert_eq!(sink.written_utf8(), "local test");
    });
}
