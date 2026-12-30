use super::paste_tests::with_window;
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn assist_paste_selection_disarms_enter_on_no_echo_prompt() {
    for source in ["menu", "shortcut", "action"] {
        for bracketed in [false, true] {
            with_window(|ui, view, session, sink| {
                arm(ui, &view, &session, bracketed, false);
                ui.update(|w, cx| {
                    let engine = &session.read(cx).engine;
                    engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
                    engine.update_selection(5, 0, Side::Right);
                    assert_eq!(session.read(cx).copy_selection().as_deref(), Some("manual"));
                    w.render_frame(cx);
                });
                match source {
                    "menu" => {
                        let at = ui
                            .debug_bounds("terminal-file-drop-target")
                            .unwrap()
                            .center();
                        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
                        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
                        ui.run_until_parked();
                        ui.update(|w, cx| {
                            w.render_frame(cx);
                            w.render_frame(cx);
                        });
                        super::wave2_ui_tests::click_selector(
                            ui,
                            "terminal-context-Paste Selection",
                        );
                    }
                    "shortcut" => ui.simulate_keystrokes(if cfg!(target_os = "macos") {
                        "cmd-shift-x"
                    } else {
                        "ctrl-shift-x"
                    }),
                    _ => ui.update(|w, cx| {
                        view.update(cx, |v, cx| {
                            v.handle_chrome_action(TerminalChromeAction::PasteSelection, w, cx)
                        })
                    }),
                }
                ui.update(|w, cx| w.render_frame(cx));
                let expected = if bracketed {
                    "\x1b[200~manual\x1b[201~"
                } else {
                    "manual"
                };
                assert_eq!(sink.written_utf8(), expected);
                ui.simulate_keystrokes("enter");
                assert_eq!(sink.written_utf8(), format!("{expected}\r"), "{source}");
            });
        }
    }
}

fn arm(
    ui: &mut gpui_kit::VisualTestContext,
    view: &Entity<TerminalView>,
    session: &Entity<TerminalSessionEntity>,
    bracketed: bool,
    picker: bool,
) {
    ui.update(|w, cx| {
        PasswordAssistMode::publish(if picker { "picker" } else { "hint" }, cx);
        session.update(cx, |s, _| {
            s.protocol = "ssh".into();
            s.is_ephemeral = false;
            if bracketed {
                s.engine.feed_bytes(b"\x1b[?2004h");
            }
            s.engine.feed_bytes(b"manual\r\ndemo@lab:~$ ");
        });
        view.update(cx, |v, cx| {
            v.callbacks.prompt_credentials = Some(std::rc::Rc::new(|_, full, _| {
                let mut options = vec![PasswordCredential {
                    id: "dummy".into(),
                    label: "Lab".into(),
                    username: "demo".into(),
                    password: "synthetic-unused".into(),
                }];
                if full {
                    options.push(PasswordCredential {
                        id: "other".into(),
                        label: "Other".into(),
                        username: "second".into(),
                        password: "fixture-two".into(),
                    });
                }
                options
            }));
            v.focus_handle.focus(w, cx);
            let command: &[u8] = if picker { b"su" } else { b"sudo id" };
            v.observe_manual_password_text(command, cx);
            session.read(cx).engine.feed_bytes(command);
            v.observe_manual_password_text(b"\r", cx);
            session.read(cx).engine.feed_bytes(if picker {
                b"\r\nPassword: "
            } else {
                b"\r\n[sudo] password for demo: "
            });
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("terminal-password-assist").is_some());
}

#[::core::prelude::v1::test]
fn sudo_assist_checks_the_original_command_row_when_echo_arrives_after_enter() {
    for (echo, visible) in [
        ("sudo su", true),
        ("su", false),
        ("", false),
        ("echo sudo su", false),
        ("sudo su\r\nroot@lab:~# ", false),
    ] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, false);
            ui.update(|w, cx| {
                view.update(cx, |v, cx| {
                    v.observe_password_command(&EncodedKeyAction::Interrupt, cx);
                    session.read(cx).engine.feed_bytes(b"\r\ndemo@lab:~$ ");
                    v.observe_manual_password_text(b"sudo su", cx);
                    v.observe_manual_password_text(b"\r", cx);
                });
                w.render_frame(cx);
                session.read(cx).engine.feed_bytes(
                    format!("{echo}\r\n[sudo] password for demo: ").as_bytes(),
                );
                w.render_frame(cx);
            });
            assert_eq!(ui.debug_bounds("terminal-password-assist").is_some(), visible, "{echo}");
            assert!(sink.written_utf8().is_empty());
        });
    }
}

#[::core::prelude::v1::test]
fn held_enter_is_not_password_confirmation() {
    for picker in [false, true] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, picker);
            let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
            ui.simulate_event(gpui_kit::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: true,
                prefer_character_input: false,
            });
            ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
            assert!(sink.written_utf8().is_empty());
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("terminal-password-assist").is_some());
            if picker {
                ui.simulate_keystrokes("down enter");
                assert!(sink.written_utf8() == "fixture-two\n");
            }
        });
    }
}

#[::core::prelude::v1::test]
fn assist_modified_dismiss_and_picker_navigation_never_write_to_prompt() {
    for picker in [false, true] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, picker);
            for key in ["ctrl-backspace", "alt-escape"] {
                ui.simulate_keystrokes(key);
                ui.update(|w, cx| w.render_frame(cx));
                assert_eq!(sink.written_utf8(), "", "{key} leaked into the prompt");
                assert!(ui.debug_bounds("terminal-password-assist").is_none());
                ui.simulate_keystrokes("shift-up");
                ui.update(|w, cx| w.render_frame(cx));
                assert!(ui.debug_bounds("terminal-password-assist").is_some());
                assert_eq!(sink.written_utf8(), "");
                if picker {
                    ui.simulate_keystrokes("shift-down");
                    assert_eq!(sink.written_utf8(), "");
                }
            }
        });
    }
}

#[::core::prelude::v1::test]
fn assist_shift_arrow_changes_picker_but_configured_shift_enter_never_confirms() {
    for (submit, expected) in [("enter", "fixture-two\n"), ("shift-enter", "\x1b\r")] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, true);
            ui.simulate_keystrokes("shift-down");
            assert!(sink.written_utf8().is_empty());
            ui.simulate_keystrokes(submit);
            assert_eq!(sink.written_utf8(), expected);
        });
    }
}

#[::core::prelude::v1::test]
fn assist_su_retry_preserves_the_explicit_choice_and_requires_another_confirmation() {
    for message in [
        "Sorry, try again.",
        "Auth fail",
        "Incorrect   password",
        "Authentication failure",
        "认证失败",
    ] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, true);
            ui.simulate_keystrokes("down enter");
            let once = "fixture-two\n";
            assert!(sink.written_utf8() == once);
            ui.update(|w, cx| {
                session
                    .read(cx)
                    .engine
                    .feed_bytes(format!("\r\n{message}\r\nPassword: ").as_bytes());
                w.render_frame(cx);
            });
            assert!(
                ui.debug_bounds("terminal-password-assist").is_some(),
                "{message}"
            );
            assert!(sink.written_utf8() == once);
            ui.simulate_keystrokes("enter");
            assert!(
                sink.written_utf8() == once.repeat(2),
                "retry chose a different identity"
            );
        });
    }
}

#[::core::prelude::v1::test]
fn assist_su_retry_does_not_offer_a_replacement_or_a_child_program_prompt() {
    for (message, remove) in [
        ("", false),
        ("\x1b[8mAuthentication failure\x1b[0m", false),
        ("auth failover", false),
        ("Authentication failure", true),
    ] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, true);
            ui.simulate_keystrokes("down enter");
            ui.update(|w, cx| {
                if remove {
                    view.update(cx, |v, _| {
                        v.callbacks.prompt_credentials = Some(std::rc::Rc::new(|_, _, _| {
                            vec![PasswordCredential {
                                id: "different".into(),
                                label: "Replacement".into(),
                                username: "replacement".into(),
                                password: "unused-fixture".into(),
                            }]
                        }));
                    });
                }
                session
                    .read(cx)
                    .engine
                    .feed_bytes(format!("\r\n{message}\r\nPassword: ").as_bytes());
                w.render_frame(cx);
            });
            assert!(ui.debug_bounds("terminal-password-assist").is_none());
            ui.simulate_keystrokes("enter");
            assert!(sink.written_utf8() == "fixture-two\n\r");
        });
    }
}

#[::core::prelude::v1::test]
fn assist_retry_reloads_the_same_id_after_reordering_and_expires_on_reconnect() {
    for reconnect in [false, true] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, true);
            ui.simulate_keystrokes("down enter");
            ui.update(|w, cx| {
                view.update(cx, |v, _| {
                    v.callbacks.prompt_credentials = Some(std::rc::Rc::new(|_, _, _| {
                        [("other", "updated-fixture"), ("dummy", "unused-fixture")]
                            .into_iter()
                            .map(|(id, password)| PasswordCredential {
                                id: id.into(),
                                label: id.into(),
                                username: id.into(),
                                password: password.into(),
                            })
                            .collect()
                    }));
                });
                session.update(cx, |s, _| {
                    if reconnect {
                        s.connection_attempt += 1;
                    }
                    s.engine
                        .feed_bytes(b"\r\nAuthentication failed\r\nPassword: ");
                });
                w.render_frame(cx);
            });
            assert_eq!(
                ui.debug_bounds("terminal-password-assist").is_some(),
                !reconnect
            );
            assert!(sink.written_utf8() == "fixture-two\n");
            ui.simulate_keystrokes("enter");
            let expected = if reconnect {
                "fixture-two\n\r"
            } else {
                "fixture-two\nupdated-fixture\n"
            };
            assert!(sink.written_utf8() == expected);
        });
    }
}

#[::core::prelude::v1::test]
fn assist_rechecks_the_rendered_sudo_challenge_before_enter() {
    for (line, visible) in [
        ("[sudo] password for demo: denied", false),
        ("[sudo] passwordless:", false),
        ("Password  for   user postgres:", false),
        ("[sudo: authenticate] 密 码：", true),
        ("Password  for demo:", true),
        ("Input   password:", true),
    ] {
        with_window(|ui, view, session, sink| {
            arm(ui, &view, &session, false, false);
            ui.update(|w, cx| {
                session.read(cx).engine.feed_bytes(format!("\r\x1b[2K{line}").as_bytes());
                w.render_frame(cx);
            });
            assert_eq!(ui.debug_bounds("terminal-password-assist").is_some(), visible, "{line}");
            assert!(sink.written_utf8().is_empty());
            ui.simulate_keystrokes("enter");
            if visible {
                assert!(sink.written_utf8().starts_with("synthetic-unused"), "{line}");
            } else {
                assert_eq!(sink.written_utf8(), "\r", "{line}");
            }
        });
    }
}
