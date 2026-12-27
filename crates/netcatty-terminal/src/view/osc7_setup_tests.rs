use super::wave2_ui_tests::click_selector;
use super::*;
use crate::TerminalConfig;
use crate::backend::RecordingByteSink;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions, open_window};

fn ssh(
    check: impl FnOnce(
        &mut VisualTestContext,
        Entity<TerminalView>,
        Entity<TerminalSessionEntity>,
        std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    ),
) {
    let test = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let runs = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let runs_cb = runs.clone();
    let (handle, session, view) = test.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "osc7-ui",
                "SSH",
                "10.0.0.10",
                "ssh",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        let cbs = TerminalViewCallbacks {
            on_osc7_setup: Some(std::rc::Rc::new(move |sid, _, _| {
                runs_cb.borrow_mut().push(sid.to_owned());
            })),
            ..Default::default()
        };
        let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
            let v = cx.new(|cx| TerminalView::new(session.clone(), cbs, cx));
            v.read(cx).focus_handle.clone().focus(window, cx);
            v
        })
        .unwrap();
        (handle, session, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &test);
    ui.simulate_resize(gpui_kit::size(px(1080.), px(720.)));
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
        w.render_frame(cx);
    });
    check(&mut ui, view, session, runs);
    assert_eq!(sink.written_utf8(), "");
}

fn open(ui: &mut VisualTestContext) {
    click_selector(ui, "terminal-toolbar-overflow");
    click_selector(ui, "terminal-overflow-configure-osc7");
    assert!(ui.debug_bounds("osc7-setup-dialog").is_some());
}

#[::core::prelude::v1::test]
fn overflow_keyboard_and_reopen_while_running() {
    ssh(|ui, view, session, runs| {
        open(ui);
        ui.update(|w, cx| {
            assert!(view.read(cx).osc7_setup_focus.as_ref().unwrap()[0].is_focused(w))
        });
        ui.simulate_keystrokes("x tab");
        ui.update(|w, cx| {
            assert!(view.read(cx).osc7_setup_focus.as_ref().unwrap()[1].is_focused(w))
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(runs.borrow().len(), 1);
        click_selector(ui, "osc7-setup-run");
        ui.simulate_keystrokes("escape");
        assert!(ui.debug_bounds("osc7-setup-dialog").is_none());
        ui.update(|w, cx| {
            assert!(session.read(cx).osc7_setup_running);
            assert!(view.read(cx).focus_handle.is_focused(w));
        });
        open(ui);
        ui.simulate_keystrokes("tab");
        ui.update(|w, cx| {
            assert!(view.read(cx).osc7_setup_focus.as_ref().unwrap()[2].is_focused(w))
        });
        ui.simulate_keystrokes("shift-tab");
        click_selector(ui, "osc7-setup-close");
        assert!(ui.debug_bounds("osc7-setup-dialog").is_none());
        open(ui);
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.osc7_setup_open = false;
                s.osc7_setup_running = false;
                cx.notify();
            });
            w.render_frame(cx);
            assert!(view.read(cx).focus_handle.is_focused(w));
        });
        assert_eq!(runs.borrow().len(), 1);
    });
}

#[::core::prelude::v1::test]
fn stale_confirmation_and_ineligible_transports_cannot_start() {
    ssh(|ui, view, session, runs| {
        open(ui);
        click_selector(ui, "osc7-setup-run");
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                assert!(s.osc7_setup_running);
                s.set_status(SessionStatus::Disconnected, cx);
                assert!(!s.osc7_setup_open && !s.osc7_setup_running);
                s.set_status(SessionStatus::Connected, cx);
            });
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::ConfirmOsc7Setup, w, cx)
            });
            session.update(cx, |s, _| {
                s.osc7_setup_open = true;
                s.osc7_setup_running = true;
                s.replace_sink(RecordingByteSink::new());
                assert!(!s.osc7_setup_open && !s.osc7_setup_running);
            });
            for protocol in ["local", "serial", "telnet", "ssh"] {
                session.update(cx, |s, cx| {
                    s.protocol = protocol.into();
                    s.is_network_device = protocol == "ssh";
                    s.set_status(SessionStatus::Connected, cx)
                });
                view.update(cx, |v, cx| {
                    v.handle_chrome_action(TerminalChromeAction::ConfigureOsc7, w, cx)
                });
                assert!(!session.read(cx).osc7_setup_open);
            }
        });
        assert_eq!(runs.borrow().len(), 1);
    });
}

#[::core::prelude::v1::test]
fn setup_reports_are_atomic_and_exclusively_osc7() {
    ssh(|ui, _, session, _| {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.apply_osc7_setup_output(
                    "\x1b]7;file://node/one\x07\x1b]7;file://node/a%20b\x1b\\",
                    cx,
                );
                assert_eq!(s.cwd.as_deref(), Some("/a b"));
                for suffix in [
                    "text",
                    "\x1b]52;c;ZQ==\x07",
                    "\x1b]7337;hello\x07",
                    "\x1b]7;file://node/o\n\x07",
                    "\x1b]7;file://node/x%0A\x07",
                    "\x1b]7;file://node/x\x1b",
                ] {
                    s.apply_osc7_setup_output(&format!("\x1b]7;file://node/other\x07{suffix}"), cx);
                    assert_eq!(s.cwd.as_deref(), Some("/a b"), "{suffix:?}");
                }
                s.set_status(SessionStatus::Disconnected, cx);
                let cwd = s.cwd.clone();
                s.apply_osc7_setup_output("\x1b]7;file://node/gone\x07", cx);
                assert_eq!(s.cwd, cwd);
            })
        })
    });
}
