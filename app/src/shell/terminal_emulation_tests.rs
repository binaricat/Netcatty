use super::ui_test_support::{click, connection_action, scroll_click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_terminal::{backend::SessionStatus, engine::TerminalSessionEntity};
use std::time::{Duration, Instant};
pub(super) use super::ui_test_support::wait;

fn select(ui: &mut VisualTestContext, index: usize) {
    scroll_click(ui, "term-emulation");
    click(
        ui,
        [
            "term-emulation-popover-option-0",
            "term-emulation-popover-option-1",
            "term-emulation-popover-option-2",
        ][index],
    );
}

pub(super) fn activate(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    id: &'static str,
) -> Entity<TerminalSessionEntity> {
    ui.update(|w, cx| w.render_frame(cx));
    if ui.debug_bounds(id).is_none() {
        click(ui, "root-tab-vault");
    }
    click(ui, id);
    ui.update(|_, cx| {
        let shell = shell.read(cx);
        let sid = shell
            .workspace_controller
            .focused_session_id(&shell.active_tab_id, cx)
            .unwrap();
        shell
            .workspace_controller
            .sessions
            .get_session(&sid)
            .unwrap()
    })
}

#[::core::prelude::v1::test]
fn vault_card_focus_direct() {
    card_focus(false, false);
}

#[::core::prelude::v1::test]
fn vault_card_focus_after_editor_close() {
    card_focus(true, false);
}

fn card_focus(edit: bool, fail: bool) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let _listener = (!fail).then_some(listener);
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id": "focus", "label": "Focus", "protocol": "telnet",
        "hostname": "127.0.0.1", "port": port, "telnetPort": port,
    })).unwrap()).unwrap();
    let (app, shell, mut ui) = window(root.path());
    if edit {
        for action in [VaultAction::EditHost("focus".into()), VaultAction::CloseAside] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.handle_vault_action(action, w, cx));
                w.render_frame(cx);
            });
        }
    }
    let session = activate(&mut ui, &shell, "vault-host-card-focus");
    ui.update(|w, cx| {
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let pane = ws.read(cx).target_pane().unwrap();
        assert!(pane.read(cx).focus_handle.is_focused(w));
    });
    click(&mut ui, "root-tab-vault");
    ui.update(|w, cx| shell.read(cx).vault_search_input.focus_handle(cx).focus(w, cx));
    wait(&mut ui, "background Telnet connection settles", |ui| {
        ui.read(|cx| {
            let status = &session.read(cx).status;
            if fail {
                matches!(status, SessionStatus::Error | SessionStatus::Disconnected)
            } else {
                *status == SessionStatus::Connected
            }
        })
    });
    ui.update(|w, cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        assert!(s.vault_search_input.focus_handle(cx).is_focused(w));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_card_focus_connection_failure_after_switch() {
    card_focus(false, true);
}

#[::core::prelude::v1::test]
fn toolbar_encoding_switch_updates_telnet_auto_login_on_the_live_connection() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id": "encoded-telnet", "label": "Encoded Telnet", "protocol": "telnet",
        "hostname": "127.0.0.1", "port": port, "telnetPort": port, "charset": "GBK",
        "telnetUsername": "测试户", "telnetPassword": "口令甲",
    })).unwrap()).unwrap();
    let (app, shell, mut ui) = window(root.path());
    let session = activate(&mut ui, &shell, "vault-host-card-encoded-telnet");
    let mut peer = None;
    wait(&mut ui, "saved Telnet host attaches to the real TCP socket", |ui| {
        if peer.is_none() {
            match listener.accept() {
                Ok((socket, _)) => peer = Some(socket),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => panic!("Telnet fixture accept: {error}"),
            }
        }
        peer.is_some() && ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    let mut peer = peer.unwrap();
    assert_eq!(ui.read(|cx| session.read(cx).encoding.clone()), "gb18030");
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(30));
    ui.run_until_parked();
    peer.set_nonblocking(true).unwrap();
    let mut probe_byte = [0u8; 1];
    assert!(
        matches!(peer.read(&mut probe_byte), Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "lazy IAC must not emit upfront negotiation before peer sends 0xFF"
    );
    peer.set_nonblocking(false).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    peer.write_all(&[255, 241]).unwrap();
    let mut negotiation = [0; 9];
    peer.read_exact(&mut negotiation).unwrap();
    assert_eq!(negotiation, [255, 253, 3, 255, 251, 24, 255, 251, 31]);

    let gb_prompt = encoding_rs::GB18030.encode("用户名：").0;
    peer.write_all(&gb_prompt[..5]).unwrap();
    wait(&mut ui, "first GB18030 fragment is visible on the terminal", |ui| {
        ui.read(|cx| session.read(cx).screen_snapshot_text(120).contains("用户"))
    });
    peer.write_all(&gb_prompt[5..]).unwrap();
    let mut gb_reply = [0; 8];
    peer.read_exact(&mut gb_reply).unwrap();
    assert_eq!(gb_reply, [0xb2, 0xe2, 0xca, 0xd4, 0xbb, 0xa7, b'\r', b'\n']);

    click(&mut ui, "terminal-toolbar-overflow");
    assert!(ui.debug_bounds("terminal-context-Encoding").is_some());
    click(&mut ui, "terminal-toolbar-overflow");
    assert!(ui.debug_bounds("terminal-context-Encoding").is_none(), "terminal-toolbar-overflow should close on second click");
    click(&mut ui, "terminal-toolbar-overflow");
    click(&mut ui, "terminal-context-Encoding");
    click(&mut ui, "terminal-context-UTF-8");
    assert_eq!(ui.read(|cx| session.read(cx).encoding.clone()), "utf-8");

    let prefix = "\r\n密".as_bytes();
    let utf8_prompt = "\r\n密码：".as_bytes();
    let split = prefix.len() + 1;
    peer.write_all(&utf8_prompt[..split]).unwrap();
    wait(&mut ui, "first UTF-8 fragment is visible after the toolbar switch", |ui| {
        ui.read(|cx| session.read(cx).screen_snapshot_text(120).contains("密"))
    });
    peer.write_all(&utf8_prompt[split..]).unwrap();
    let expected = "口令甲\r\n".as_bytes();
    let mut reply = vec![0; expected.len()];
    peer.read_exact(&mut reply).unwrap();
    assert_eq!(reply, expected);
    app.quit();
}

fn probe(
    ui: &mut VisualTestContext,
    session: &Entity<TerminalSessionEntity>,
    marker: &str,
    expected: &str,
    local: bool,
) {
    wait(ui, "shell connected", |ui| {
        ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected)
    });
    let command = if local {
        format!("printf '\\nNCT%s-%s=%s/%s!\\n' '{}' ENV \"$TERM\" \"$COLORTERM\"\r", marker)
    } else {
        format!("printf '\\nNCT%s-%s=%s/%s/%s!\\n' '{}' ENV \"$TERM\" \"$COLORTERM\" \"$NCT_TEST_ENV\"\r",marker)
    };
    ui.update(|_, cx| session.update(cx, |s, cx| s.send_input(bytes::Bytes::from(command), cx)));
    let prefix = format!("NCT{marker}-ENV=");
    let mut got = String::new();
    wait(ui, "environment probe returned", |ui| {
        let text = ui.update(|_, cx| session.read(cx).engine.screen_snapshot_text(60));
        if let Some(rest) = text.split(&prefix).nth(1) {
            if let Some(value) = rest.split_once('!') {
                got = value.0.into();
                return true;
            }
        }
        false
    });
    assert_eq!(got, expected, "{marker}");
}

#[::core::prelude::v1::test]
fn native_local_shells_keep_bridge_terminal_colors_when_settings_change() {
    let root = tempfile::tempdir().unwrap();
    // Reopen the same settings without automatically spawning a copy of the first shell.
    let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    open().update_settings(|settings| {
        settings.extras.insert(
            "systemPrefs".into(),
            serde_json::json!({"restorePreviousSession": false}),
        );
    }).unwrap();
    assert!(!open().restore_previous_session());
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"local-term","label":"TERM","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":root.path(),"environmentVariables":[{"name":"TERM","value":"host-override"}]})).unwrap()).unwrap();
    let (app, shell, mut main) = crate::shell::ui_test_support::offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    select(&mut settings, 1);
    let saved_type = || open().settings().terminal_settings.terminal_emulation_type.clone();
    assert_eq!(saved_type(), "xterm-16color");
    let first = activate(&mut main, &shell, "vault-host-card-local-term");
    probe(&mut main, &first, "FIRST", "xterm-256color/truecolor", true);
    select(&mut settings, 2);
    assert_eq!(saved_type(), "xterm");
    probe(&mut main, &first, "AGAIN", "xterm-256color/truecolor", true);
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.read(|cx| {
        let reopened = shell.read(cx).settings_runtime.as_ref().unwrap();
        assert!(!reopened.restore_previous_session());
        assert_eq!(reopened.settings().terminal_settings.terminal_emulation_type, "xterm");
    });
    let second = activate(&mut ui, &shell, "vault-host-card-local-term");
    probe(&mut ui, &second, "SECOND", "xterm-256color/truecolor", true);
}

#[::core::prelude::v1::test]
#[ignore = "requires paired OpenSSH servers and the Electron reference results"]
fn native_ssh_terminal_environment_matches_electron_on_openssh() {
    let fixtures: serde_json::Value =
        serde_json::from_str(&std::env::var("NETCATTY_TERM_REFERENCE").unwrap()).unwrap();
    for fixture in fixtures.as_array().unwrap() {
        let root = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
        vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"ssh-term","label":"TERM SSH","protocol":"ssh","hostname":"127.0.0.1","port":fixture["port"],"username":"termtest","authMethod":"password","password":std::env::var("NETCATTY_TERM_PASSWORD").unwrap(),"environmentVariables":fixture["variables"],"singleChannelSsh":fixture["single"]})).unwrap()).unwrap();
        let (app, shell, mut ui) = window(root.path());
        let h = ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.open_settings(w, cx));
            shell.read(cx).settings_window(cx).unwrap()
        });
        let mut settings = VisualTestContext::from_window(h, &app);
        settings.update(|w, cx| w.render_frame(cx));
        scroll_click(&mut settings, "settings-tab-terminal");
        select(&mut settings, 2);
        let session = activate(&mut ui, &shell, "vault-host-card-ssh-term");
        wait(&mut ui, "first use verification", |ui| {
            ui.debug_bounds("connection-action-Continue").is_some()
        });
        click(&mut ui, "connection-action-Continue");
        probe(
            &mut ui,
            &session,
            fixture["name"].as_str().unwrap(),
            fixture["result"].as_str().unwrap(),
            false,
        );
    }
}

#[::core::prelude::v1::test]
fn keyboard_settings_change_bytes_and_keep_each_open_pty_protocol() {
    for enhanced in [false, true] {
        verify_keyboard_session(enhanced);
    }
}

fn verify_keyboard_session(enhanced: bool) {
    let root = tempfile::tempdir().unwrap();
    crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into())
        .unwrap()
        .update_settings(|s| s.terminal_settings.kitty_keyboard_protocol_enabled = false)
        .unwrap();
    // The child owns the actual terminal. Send protocol requests through stdout
    // and capture the terminal's replies and keyboard input together on stdin.
    std::fs::write(
        root.path().join("keys.py"),
        r#"
import os, select, sys, time, tty
from pathlib import Path
tty.setraw(0)
for i in range(48):
    request = Path("request" + str(i))
    end = time.monotonic() + 30
    while not request.exists():
        if time.monotonic() >= end: sys.exit(0)
        time.sleep(.005)
    os.write(1, bytes.fromhex(request.read_text()))
    Path("ready" + str(i)).touch()
    data = b""
    wait = 7
    while select.select([0], [], [], wait)[0]:
        packet = os.read(0, 256)
        if not packet: sys.exit(0)
        data += packet
        wait = .04
    part = Path("response.tmp")
    part.write_bytes(data)
    part.rename("response" + str(i))
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"raw-keys","label":"Keyboard","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":root.path()})).unwrap()).unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    if enhanced {
        scroll_click(&mut settings, "term-kitty-protocol");
    }
    let session = activate(&mut main, &shell, "vault-host-card-raw-keys");
    wait(&mut main, "local shell opened", |ui| {
        ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected)
    });
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(bytes::Bytes::from_static(b"exec python3 keys.py\r"), cx)
        })
    });
    let pane = main.update(|_, cx| {
        let s = shell.read(cx);
        let sid = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        let pane = s
            .workspace_controller
            .get_workspace(&s.active_tab_id)
            .unwrap()
            .read(cx)
            .panes[&sid]
            .clone();
        pane
    });
    let mut i = 0;
    let mut exchange = |request: &[u8], key: Option<&'static str>, expected: &[u8]| {
        let name = |prefix: &str| root.path().join(format!("{prefix}{i}"));
        let hex = request
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let part = root.path().join("next");
        std::fs::write(&part, hex).unwrap();
        std::fs::rename(part, name("request")).unwrap();
        wait(&mut main, "raw keyboard reader ready", |_| {
            name("ready").exists()
        });
        if let Some(key) = key {
            main.update(|w, cx| {
                w.activate_window();
                let focus = pane.read(cx).focus_handle.clone();
                w.focus(&focus, cx);
                w.render_frame(cx);
            });
            if key == "option-click-two-right" {
                wait(&mut main, "program positions its cursor", |ui| {
                    ui.update(|_, cx| {
                        let snap = session.read(cx).engine.snapshot(false);
                        snap.cursor_row == 1 && snap.cursor_col == 4
                    })
                });
                let cursor = main.update(|w, cx| {
                    pane.update(cx, |v, cx| {
                        gpui_kit::EntityInputHandler::bounds_for_range(
                            v,
                            0..0,
                            Bounds::default(),
                            w,
                            cx,
                        )
                        .unwrap()
                    })
                });
                let position = cursor.center() + point(cursor.size.width * 2., px(0.));
                let mods = Modifiers {
                    alt: true,
                    ..Default::default()
                };
                main.simulate_mouse_down(position, MouseButton::Left, mods);
                main.simulate_mouse_up(position, MouseButton::Left, mods);
            } else if key == "option-underscore" {
                let mut stroke = gpui_kit::Keystroke::parse("alt-shift-s").unwrap();
                stroke.key = "-".into();
                stroke.key_char = Some("—".into());
                main.simulate_event(gpui_kit::KeyDownEvent {
                    keystroke: stroke,
                    is_held: false,
                    prefer_character_input: false,
                });
            } else if key == "option-s-typed" {
                let mut stroke = gpui_kit::Keystroke::parse("alt-s").unwrap();
                stroke.key_char = Some("ß".into());
                main.simulate_event(gpui_kit::KeyDownEvent {
                    keystroke: stroke,
                    is_held: false,
                    prefer_character_input: false,
                });
            } else if let Some(key) = key.strip_prefix("release:") {
                main.simulate_event(gpui_kit::KeyUpEvent {
                    keystroke: gpui_kit::Keystroke::parse(key).unwrap(),
                });
            } else if let Some(key) = key.strip_prefix("repeat:") {
                main.simulate_event(gpui_kit::KeyDownEvent {
                    keystroke: gpui_kit::Keystroke::parse(key).unwrap(),
                    is_held: true,
                    prefer_character_input: false,
                });
            } else {
                main.simulate_keystrokes(key);
            }
        }
        wait(&mut main, "reply arrived from raw keyboard reader", |_| {
            name("response").exists()
        });
        assert_eq!(
            std::fs::read(name("response")).unwrap(),
            expected,
            "packet {i}, key {key:?}"
        );
        i += 1;
    };
    exchange(b"\x1b[?u", None, b"\x1b[?0u");
    exchange(
        b"\x1b[2;5H",
        Some("option-click-two-right"),
        b"\x1b[C\x1b[C",
    );
    exchange(
        b"\x1b[?1049h\x1b[?1h\x1b[2;5H",
        Some("option-click-two-right"),
        b"\x1bOC\x1bOC",
    );
    exchange(b"\x1b[?1049l\x1b[?1l\x1b[?u", None, b"\x1b[?0u");
    exchange(b"", Some("alt-backspace"), b"\x1b\x7f");
    exchange(
        b"",
        Some("option-s-typed"),
        if cfg!(target_os = "macos") {
            "ß".as_bytes()
        } else {
            b"\x1bs"
        },
    );
    if cfg!(target_os = "macos") {
        exchange(b"", Some("alt-."), b"\x1b.");
        exchange(b"", Some("option-underscore"), b"\x1b_");
    }
    scroll_click(&mut settings, "term-alt-meta");
    exchange(b"", Some("option-s-typed"), b"\x1bs");
    exchange(b"", Some("alt-backspace"), b"\x1b\x7f");
    if cfg!(target_os = "macos") {
        exchange(b"", Some("cmd-left"), b"\x01");
        exchange(b"", Some("cmd-right"), b"\x05");
        exchange(b"", Some("alt-left"), b"\x1b[1;3D");
        scroll_click(&mut settings, "term-option-arrow");
        exchange(b"", Some("alt-left"), b"\x1bb");
        exchange(b"", Some("alt-shift-left"), b"\x1b[1;4D");
    }
    scroll_click(&mut settings, "term-kitty-protocol");
    exchange(b"\x1b[?u", None, b"\x1b[?0u");
    exchange(b"", Some("shift-enter"), b"\x1b\r");
    scroll_click(&mut settings, "term-shift-enter-text");
    settings.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    settings.simulate_input(r"next\n");
    settings.run_until_parked();
    exchange(b"", Some("shift-enter"), b"next\n");
    scroll_click(&mut settings, "term-shift-enter");
    exchange(b"", Some("shift-enter"), b"\r");
    scroll_click(&mut settings, "term-shift-enter");
    scroll_click(&mut settings, "term-shift-force");

    exchange(b"\x1b[>1u\x1b[?u", None, b"\x1b[?1u");
    exchange(b"", Some("shift-enter"), b"\x1b[13;2u");
    exchange(b"", Some("ctrl-c"), b"\x1b[99;5u");
    exchange(b"", Some("escape"), b"\x1b[27u");
    exchange(b"\x1b[>27u\x1b[?u", None, b"\x1b[?27u");
    exchange(b"", Some("a"), b"\x1b[97;;97u");
    exchange(
        b"",
        Some("repeat:a"),
        if enhanced {
            b"\x1b[97;1:2;97u"
        } else {
            b"\x1b[97;;97u"
        },
    );
    exchange(b"", Some("release:a"), b"\x1b[97;1:3u");
    if enhanced {
        // Query before typing: the PTY writing a screen switch doesn't mean
        // the terminal has parsed it yet. Only the main screen requests text.
        exchange(b"\x1b[?1049h\x1b[?u", None, b"\x1b[?0u");
        exchange(b"\x1b[>10u\x1b[?u", None, b"\x1b[?10u");
        exchange(b"", Some("a"), b"\x1b[97u");
        exchange(b"", Some("repeat:a"), b"\x1b[97;1:2u");
        exchange(b"", Some("release:a"), b"\x1b[97;1:3u");
        exchange(b"\x1b[?1049l\x1b[?u", None, b"\x1b[?27u");
        exchange(b"", Some("a"), b"\x1b[97;;97u");
        exchange(b"", Some("repeat:a"), b"\x1b[97;1:2;97u");
        exchange(b"", Some("release:a"), b"\x1b[97;1:3u");
        exchange(b"\x1b[?1049h\x1b[?u", None, b"\x1b[?10u");
        exchange(b"\x1b[<u\x1b[?u", None, b"\x1b[?0u");
        exchange(b"\x1b[?1049l\x1b[?u", None, b"\x1b[?27u");
    }
    exchange(b"\x1b[<u\x1b[?u", None, b"\x1b[?1u");

    exchange(b"\x1b[=4u\x1b[>1u\x1b[<2u\x1b[?u", None, b"\x1b[?0u");
    let restored = if enhanced { b"\x1b[?4u" } else { b"\x1b[?0u" };
    exchange(b"\x1b[=4u\x1b[>1u\x1b[<u\x1b[?u", None, restored);
    exchange(b"\x1b[?1049h\x1b[?u", None, b"\x1b[?0u");
    exchange(b"\x1b[=2u\x1b[?1049l\x1b[?u", None, restored);
    exchange(b"\x1b[=4u\x1b[=3;2u\x1b[=1;3u\x1b[?u", None, b"\x1b[?6u");
    exchange(b"\x1bc\x1b[?u", None, b"\x1b[?0u");
    let (_app, _shell, mut reopened) = window(root.path());
    reopened.update(|_, cx| {
        let prefs = cx.global::<netcatty_terminal::input::KeyboardPreferences>();
        assert!(prefs.alt_as_meta);
        assert_eq!(prefs.shift_enter.as_deref(), Some("next\n"));
        assert_eq!(prefs.kitty_protocol, !enhanced);
        assert_eq!(prefs.option_arrow_word_jump, cfg!(target_os = "macos"));
    });
}

#[::core::prelude::v1::test]
fn hidden_terminal_policy_controls_persist_when_disabled() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    let read = || SettingsRuntime::open_in_dir(root.path().into()).unwrap().settings().terminal_settings.clone();
    assert!(settings.debug_bounds("term-hibernate-delay").is_none());
    scroll_click(&mut settings, "term-hibernate-hidden-tabs");
    scroll_click(&mut settings, "term-hibernate-delay");
    settings.simulate_keystrokes("down");
    settings.run_until_parked();
    assert_eq!(read().hibernate_hidden_tabs_delay_sec, 5);
    let before = main.update(|_, cx| *cx.global::<netcatty_terminal::view::HiddenTabs>());
    settings.simulate_keystrokes("up");
    settings.run_until_parked();
    assert!(main.update(|_, cx| *cx.global::<netcatty_terminal::view::HiddenTabs>() != before));
    assert_eq!(read().hibernate_keep_renderer_count, 2);
    scroll_click(&mut settings, "term-hibernate-keep");
    let all = if cfg!(target_os="macos") {"cmd-a"} else {"ctrl-a"};
    settings.simulate_keystrokes(all);
    settings.simulate_input("0");
    settings.simulate_keystrokes("down");
    settings.run_until_parked();
    assert_eq!(read().hibernate_keep_renderer_count, 0);
    settings.simulate_keystrokes(all);
    settings.simulate_input("12");
    settings.simulate_keystrokes("up");
    settings.run_until_parked();
    scroll_click(&mut settings, "term-hibernate-replay");
    settings.simulate_keystrokes("up");
    settings.run_until_parked();
    assert_eq!(read().extras["hibernateReplayChunkBytes"], 17408);
    click(&mut settings, "term-hibernate-replay-down");
    assert_eq!(read().extras["hibernateReplayChunkBytes"], 16384);
    click(&mut settings, "term-hibernate-replay-up");
    scroll_click(&mut settings, "term-hibernate-wasm");
    assert_eq!(read().hibernate_keep_renderer_count, 12);
    scroll_click(&mut settings, "term-hibernate-skip-alt-screen");
    assert!(read().hibernate_hidden_tabs);
    scroll_click(&mut settings, "term-hibernate-hidden-tabs");
    settings.update(|w, cx| w.render_frame(cx));
    assert!(settings.debug_bounds("term-hibernate-delay").is_none());
    let saved = read();
    assert!(!saved.hibernate_hidden_tabs);
    assert_eq!(saved.hibernate_keep_renderer_count, 12);
    assert_eq!(saved.hibernate_hidden_tabs_delay_sec, 6);
    assert!(!saved.hibernate_skip_alt_screen);
    assert_eq!(saved.extras["hibernateReplayChunkBytes"], 17408);
    assert_eq!(saved.extras["hibernatePreferWasmSerialize"], true);
    scroll_click(&mut settings, "term-confirm-multiline-paste-min-lines");
    for (key, expected) in [("up", 3), ("down", 2)] {
        settings.simulate_keystrokes(key);
        settings.run_until_parked();
        assert_eq!(read().multiline_paste_confirm_min_lines, expected);
    }
}

#[::core::prelude::v1::test]
fn settings_search_scrolls_to_keyboard_rows_and_focuses_the_control() {
    check_keyboard_search(None);
    check_keyboard_search(Some(gpui_kit::size(px(1100.), px(900.))));
}

fn check_keyboard_search(window_size: Option<gpui_kit::Size<Pixels>>) {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    if let Some(size) = window_size {
        settings.simulate_resize(size);
    }
    settings.update(|w, cx| w.render_frame(cx));
    for (query, hit, row) in [
        (
            "Kitty",
            "settings-search-hit-terminal-kitty-protocol",
            "terminal-kitty-protocol",
        ),
        (
            "Shift+Enter text",
            "settings-search-hit-terminal-shift-enter-newline-text",
            "terminal-shift-enter-newline-text",
        ),
        (
            "Middle-click",
            "settings-search-hit-terminal-middle-click",
            "terminal-middle-click",
        ),
        (
            "Normalize terminal text on copy",
            "settings-search-hit-terminal-normalize-text-on-copy",
            "terminal-normalize-text-on-copy",
        ),
    ] {
        click(&mut settings, "settings-search-open");
        settings.simulate_input(query);
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
        click(&mut settings, hit);
        wait(
            &mut settings,
            row,
            |ui| {
                let target = ui.debug_bounds(row);
                let pane = ui.debug_bounds("settings-scroll-pane");
                target
                    .zip(pane)
                    .is_some_and(|(row, pane)| (row.top() - pane.top() - px(24.)).abs() < px(2.))
            },
        );
        // Scroll alignment can already be true before the anchor's deferred
        // focus runs. Park so the key reaches the control. GPUI activates a
        // focused switch on key-up, so a bare key-down is not enough.
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
        let pane = settings.debug_bounds("settings-scroll-pane").unwrap();
        let target = settings.debug_bounds(row).unwrap();
        let inset = target.top() - pane.top();
        assert!((inset - px(24.)).abs() < px(2.), "{row}: {inset:?}");
        let activate = |settings: &mut VisualTestContext, key: &'static str| {
            let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
            settings.simulate_event(gpui_kit::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            settings.simulate_event(gpui_kit::KeyUpEvent { keystroke });
            settings.run_until_parked();
        };
        if query == "Kitty" || query == "Normalize terminal text on copy" {
            activate(&mut settings, "space");
        } else if row == "terminal-middle-click" {
            activate(&mut settings, "enter");
            settings.update(|w, cx| w.render_frame(cx));
            click(&mut settings, "term-middle-click-popover-option-2");
        } else {
            settings.simulate_keystrokes(if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            });
            settings.simulate_input("saved by keyboard");
        }
        settings.run_until_parked();
    }
    let runtime =
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().to_owned())
            .unwrap();
    assert_eq!(
        runtime.settings().terminal_settings.middle_click_action(),
        "disabled"
    );
    assert!(!runtime.settings().terminal_settings.normalize_text_on_copy);
    assert!(
        !runtime
            .settings()
            .terminal_settings
            .kitty_keyboard_protocol_enabled
    );
    assert_eq!(
        runtime
            .settings()
            .terminal_settings
            .shift_enter_newline_text,
        "saved by keyboard"
    );
}

#[::core::prelude::v1::test]
fn keyboard_broadcast_encodes_each_live_pty_and_pairs_held_keys() {
    use netcatty_terminal::backend::BroadcastScope;
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(path.into())
        .unwrap()
        .update_settings(|s| s.terminal_settings.kitty_keyboard_protocol_enabled = true)
        .unwrap();

    std::fs::write(
        path.join("capture.py"),
        r#"
import os, select, sys, time, tty
from pathlib import Path
name, flags = sys.argv[1:]
tty.setraw(0)
os.write(1, ('\x1b[=' + flags + 'u\x1b[?u').encode())
buf = b''
until = time.monotonic() + 15
while not buf.endswith(b'u') and time.monotonic() < until:
    if select.select([0], [], [], .1)[0]: buf += os.read(0,128)
Path(name+'.ready').write_bytes(buf)
with open(name+'.keys','ab',buffering=0) as captured:
    while Path('capture.py').exists():
        if Path(name+'.password').exists():
            Path(name+'.password').unlink()
            os.write(1,b'\r\nPassword: ')
        if Path(name+'.ordinary').exists():
            Path(name+'.ordinary').unlink()
            os.write(1,b'\x1b[=0u\r\nfixture$ ')
        if select.select([0],[],[],.02)[0]:
            packet=os.read(0,4096)
            if not packet: break
            captured.write(packet)
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(path.into(), true).unwrap();
    for id in ["user", "peer"] {
        vault.upsert_host(serde_json::from_value(serde_json::json!({"id":id,"label":id,"protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":path})).unwrap()).unwrap();
    }
    let (_app, shell, mut main) = window(path);
    let origin = activate(&mut main, &shell, "vault-host-card-user");
    let source_tab = main.update(|_, cx| shell.read(cx).active_tab_id.clone());
    let peer = activate(&mut main, &shell, "vault-host-card-peer");
    for (session, id, flags) in [(&origin, "user", 0), (&peer, "peer", 27)] {
        wait(&mut main, "probe session connected", |ui| {
            ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected)
        });
        let cmd = format!("exec python3 capture.py {id} {flags}\r");
        main.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.send_input_local_only(bytes::Bytes::from(cmd), cx)
            })
        });
        let expected = format!("\x1b[?{flags}u").into_bytes();
        wait(
            &mut main,
            "program confirmed its independently negotiated flags",
            |_| std::fs::read(path.join(format!("{id}.ready"))).is_ok_and(|b| b == expected),
        );
    }
    main.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(source_tab.clone(), w, cx)));
    main.update(|w, cx| w.render_frame(cx));
    {
        let label = "terminal-context-Broadcast Input";
        let expected = BroadcastScope::Global;
        if main.debug_bounds(label).is_none() {
            let at = main
                .debug_bounds("terminal-file-drop-target")
                .unwrap()
                .center();
            main.simulate_mouse_down(at, MouseButton::Right, Default::default());
            main.simulate_mouse_up(at, MouseButton::Right, Default::default());
            main.update(|w, cx| w.render_frame(cx));
        }
        click(&mut main, label);
        main.update(|_, cx| {
            assert_eq!(
                origin.read(cx).broadcast.as_ref().unwrap().scope(),
                expected
            )
        });
    }
    let pane = main.update(|w, cx| {
        let s = shell.read(cx);
        let id = origin.read(cx).session_id.clone();
        let pane = s
            .workspace_controller
            .get_workspace(&source_tab)
            .unwrap()
            .read(cx)
            .panes[&id]
            .clone();
        let focus = pane.read(cx).focus_handle.clone();
        w.focus(&focus, cx);
        pane
    });
    // A legacy origin sends literal a. The receiving TUI requests CSI-u, text
    // and key-up; changing the broadcast scope must not strand its held key.
    main.simulate_keystrokes("a");
    let keys = |id: &str| std::fs::read(path.join(format!("{id}.keys"))).unwrap_or_default();
    wait(
        &mut main,
        "each application saw its requested press format",
        |_| keys("user") == b"a" && keys("peer") == b"\x1b[97;;97u",
    );
    let set_scope = |main: &mut VisualTestContext, scope| {
        main.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.workspace_controller
                    .set_broadcast_scope(&source_tab, scope, cx)
            })
        })
    };
    set_scope(&mut main, BroadcastScope::Off);
    main.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("a").unwrap(),
    });
    wait(
        &mut main,
        "release goes only to the recipient of the original press",
        |_| keys("peer") == b"\x1b[97;;97u\x1b[97;1:3u",
    );
    set_scope(&mut main, BroadcastScope::Global);
    main.simulate_keystrokes("b");
    wait(
        &mut main,
        "peer received the held key before switching views",
        |_| keys("peer").ends_with(b"\x1b[98;;98u"),
    );
    click(&mut main, "root-tab-vault");
    main.update(|_, cx| assert_eq!(shell.read(cx).active_tab_id, VAULT_TAB_ID));
    wait(&mut main, "switching away sends the paired release", |_| {
        keys("peer").ends_with(b"\x1b[98;;98u\x1b[98;1:3u")
    });
    main.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(source_tab.clone(), w, cx)));
    main.update(|w, cx| w.render_frame(cx));
    main.update(|w, cx| {
        let handle = pane.read(cx).focus_handle.clone();
        w.focus(&handle, cx);
    });
    main.update(|w, cx| {
        pane.update(cx, |view, cx| {
            use gpui_kit::EntityInputHandler;
            view.replace_and_mark_text_in_range(None, "输", Some(1..1), w, cx);
            view.replace_text_in_range(None, "输入", w, cx);
        })
    });
    wait(
        &mut main,
        "composed text resolves independently at both terminals",
        |_| {
            keys("user").ends_with("输入".as_bytes())
                && keys("peer").ends_with(b"\x1b[0;;36755:20837u")
        },
    );
    std::fs::write(path.join("peer.password"), "").unwrap();
    wait(
        &mut main,
        "receiving shell password prompt is classified",
        |ui| {
            ui.update(|_, cx| {
                peer.read(cx)
                    .engine
                    .screen_snapshot_text(300)
                    .contains("Password:")
            })
        },
    );
    let before = keys("peer");
    main.simulate_keystrokes("x y");
    wait(
        &mut main,
        "origin keeps taking input during peer password challenge",
        |_| keys("user").ends_with(b"xy"),
    );
    assert_eq!(keys("peer"), before);
    main.update(|_, cx| {
        origin.update(cx, |s, cx| {
            s.compose.open = true;
            cx.notify();
        })
    });
    main.update(|w, cx| w.render_frame(cx));
    let toggle_bypass = |ui: &mut VisualTestContext| {
        let point = ui.debug_bounds("compose-send-target").unwrap().center();
        ui.simulate_mouse_down(point, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(point, MouseButton::Right, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        click(ui, "compose-broadcast-passwords");
        assert!(ui.debug_bounds("compose-context-menu").is_none());
    };
    toggle_bypass(&mut main);
    main.update(|w, cx| {
        assert!(origin.read(cx).compose.allow_broadcast_during_password);
        assert!(peer.read(cx).compose.allow_broadcast_during_password);
        assert_eq!(
            origin.read(cx).broadcast.as_ref().unwrap().scope(),
            BroadcastScope::Global,
            "privacy checkbox preserves the source broadcast scope"
        );
        let focus = pane.read(cx).focus_handle.clone();
        w.focus(&focus, cx);
    });
    main.simulate_keystrokes("z");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        main.run_until_parked();
        let user_keys = keys("user");
        let peer_keys = keys("peer");
        if user_keys.ends_with(b"z") && peer_keys.windows(10).any(|chunk| chunk == b"\x1b[122;;122")
        {
            break;
        }
        assert!(Instant::now()<deadline, "expected opted-in synthetic z at both running fixtures. Origin {user_keys:x?}, recipient {peer_keys:x?}");
        std::thread::sleep(Duration::from_millis(12));
    }
    std::fs::write(path.join("user.password"), "").unwrap();
    std::fs::write(path.join("peer.ordinary"), "").unwrap();
    wait(
        &mut main,
        "source asks for a password while the receiving shell returns to an ordinary prompt",
        |ui| {
            ui.update(|_, cx| {
                origin
                    .read(cx)
                    .screen_snapshot_text(300)
                    .contains("Password:")
                    && peer.read(cx).screen_snapshot_text(300).contains("fixture$")
            })
        },
    );
    let (recorder, origin_id, peer_id) = main.update(|_, cx| {
        (
            shell.read(cx).script_recorder.clone(),
            origin.read(cx).session_id.clone(),
            peer.read(cx).session_id.clone(),
        )
    });
    recorder.start(&origin_id);
    recorder.start(&peer_id);
    // Compose can reclaim focus while the prompts settle. Test keyboard input, not Compose submission.
    main.update(|w, cx| w.focus(&pane.read(cx).focus_handle.clone(), cx));
    main.simulate_keystrokes("q enter");
    wait(
        &mut main,
        "same synthetic protected line reaches both programs",
        |_| keys("user").ends_with(b"q\r") && keys("peer").ends_with(b"q\r"),
    );
    // PTY output can precede the write callbacks that commit the recorded lines.
    wait(&mut main, "both recorders committed the line", |_| {
        [&origin_id, &peer_id].iter().all(|id| {
            !recorder.active(id).unwrap().lock().steps().is_empty()
        })
    });
    for id in [&origin_id, &peer_id] {
        let steps = recorder.stop(id).unwrap();
        assert!(steps.iter().any(|step|matches!(step,netcatty_transport::script_runner::RecordedStep::SendLine{value,sensitive:true} if value.is_empty())),"actual program accepted the line but the saved recording must redact its text: {steps:?}");
    }
    let (_app, restarted, mut window_again) = window(path);
    let additional = activate(&mut window_again, &restarted, "vault-host-card-user");
    window_again
        .update(|_, cx| assert!(additional.read(cx).compose.allow_broadcast_during_password));
    toggle_bypass(&mut main);
    main.update(|_, cx| assert!(!peer.read(cx).compose.allow_broadcast_during_password));
}

#[::core::prelude::v1::test]
fn live_mouse_preferences_keep_pastes_and_application_button_pairs_distinct() {
    use gpui_kit::{ClipboardItem, Modifiers};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut vault = VaultRuntime::open_in_dir(path.to_owned(), true).unwrap();
    vault
        .upsert_host(
            serde_json::from_value(serde_json::json!({
                "id":"mouse","label":"mouse","protocol":"local","hostname":"localhost",
                "localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":path
            }))
            .unwrap(),
        )
        .unwrap();
    std::fs::write(
        path.join("mouse.py"),
        r#"
import os, select, time, tty
from pathlib import Path
tty.setraw(0)
os.write(1,'\r\nfirst\u00a0pointer line   \r\nsecond pointer line'.encode())
with open('keys','ab', buffering=0) as out:
    while True:
        if Path('track').exists():
            Path('track').unlink()
            os.write(1,b'\x1b[?1000h\x1b[?1006h\r\nmouse tracking ready')
        if Path('drag').exists():
            Path('drag').unlink()
            os.write(1,b'\x1b[?1002h\r\ndrag reporting ready')
        if select.select([0],[],[],.025)[0]:
            data=os.read(0,4096)
            if not data: break
            out.write(data)
"#,
    )
    .unwrap();
    let (app, shell, mut main) = window(path);
    let session = activate(&mut main, &shell, "vault-host-card-mouse");
    wait(&mut main, "terminal connected", |ui| {
        ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected)
    });
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input_local_only(bytes::Bytes::from_static(b"exec python3 mouse.py\r"), cx)
        })
    });
    wait(&mut main, "test application ready", |_| {
        path.join("keys").exists()
    });
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    let surface = main
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    let click_mouse = |ui: &mut VisualTestContext, button, mods| {
        ui.simulate_mouse_down(surface, button, mods);
        ui.simulate_mouse_up(surface, button, mods);
        ui.update(|w, cx| w.render_frame(cx));
    };
    let read = || std::fs::read(path.join("keys")).unwrap();
    main.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("middle".into())));
    click_mouse(&mut main, MouseButton::Middle, Default::default());
    wait(&mut main, "middle button pastes clipboard", |_| {
        read() == b"middle"
    });
    scroll_click(&mut settings, "term-middle-click");
    click(&mut settings, "term-middle-click-popover-option-2");
    main.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("right".into())));
    click_mouse(&mut main, MouseButton::Middle, Default::default());
    scroll_click(&mut settings, "term-right-click");
    click(&mut settings, "term-right-click-popover-option-1");
    scroll_click(&mut settings, "term-long-press-menu");
    click_mouse(&mut main, MouseButton::Right, Default::default());
    wait(
        &mut main,
        "only short right click pastes after disabling middle",
        |_| read() == b"middleright",
    );
    main.simulate_mouse_down(surface, MouseButton::Right, Default::default());
    main.cx
        .background_executor
        .advance_clock(Duration::from_millis(510));
    main.run_until_parked();
    main.update(|w, cx| w.render_frame(cx));
    assert!(
        main.debug_bounds("terminal-context-Clear Buffer")
            .is_some(),
        "holding right opens the menu"
    );
    main.simulate_mouse_up(surface, MouseButton::Right, Default::default());
    main.simulate_keystrokes("escape");
    main.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "term-right-click");
    click(&mut settings, "term-right-click-popover-option-2");
    main.update(|_, cx| {
        assert_eq!(
            cx.global::<netcatty_terminal::input::MousePreferences>()
                .right,
            "select-word",
            "selected action applied to terminal"
        )
    });
    assert!(
        main.debug_bounds("terminal-context-Clear Buffer")
            .is_none(),
        "long press menu dismissed"
    );
    scroll_click(&mut settings, "term-copy-on-select");
    click_mouse(&mut main, MouseButton::Right, Default::default());
    let selected = main.update(|_, cx| {
        session
            .read(cx)
            .copy_selection()
            .expect("right click selected terminal contents")
    });
    assert!(selected.contains("first pointer line") && selected.contains("second pointer line"));
    let clipboard = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            cx.read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default()
        })
    };
    // Match the automatic selection copy debounce in selection_drag.rs.
    assert_eq!(clipboard(&mut main), "right");
    main.cx.background_executor.advance_clock(Duration::from_millis(81));
    main.run_until_parked();
    let logical = clipboard(&mut main).replace("\r\n", "\n");
    assert!(logical.contains("first pointer line\nsecond pointer line"), "copied text {logical:?}, selected {selected:?}");
    scroll_click(&mut settings, "term-normalize-copy");
    click_mouse(&mut main, MouseButton::Right, Default::default());
    // xterm's own getSelection replaces NBSP even with normalization off.
    // The actual setting determines whether written row padding survives.
    main.cx.background_executor.advance_clock(Duration::from_millis(81));
    main.run_until_parked();
    let raw = clipboard(&mut main).replace("\r\n", "\n");
    assert!(raw.contains("first pointer line   \nsecond pointer line"));
    assert!(!raw.contains('\u{a0}'));
    std::fs::write(path.join("track"), "").unwrap();
    wait(&mut main, "application requested SGR mouse reports", |ui| {
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .screen_snapshot_text(300)
                .contains("mouse tracking ready")
        })
    });
    main.simulate_mouse_down(surface, MouseButton::Right, Default::default());
    main.simulate_mouse_up(
        surface,
        MouseButton::Right,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    wait(
        &mut main,
        "application receives press and release even when Shift changes",
        |_| {
            let b = read();
            b.starts_with(b"middleright\x1b[<2;") && b.contains(&b'M') && b.ends_with(b"m")
        },
    );
    let before = read();
    main.simulate_mouse_down(
        surface,
        MouseButton::Right,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    main.simulate_mouse_up(surface, MouseButton::Right, Default::default());
    main.update(|w, cx| w.render_frame(cx));
    assert!(main
        .debug_bounds("terminal-context-Clear Buffer")
        .is_some());
    main.simulate_keystrokes("escape");
    scroll_click(&mut settings, "term-middle-click");
    click(&mut settings, "term-middle-click-popover-option-0");
    click_mouse(&mut main, MouseButton::Middle, Default::default());
    assert!(main
        .debug_bounds("terminal-context-Clear Buffer")
        .is_some());
    main.simulate_keystrokes("escape");
    scroll_click(&mut settings, "term-right-click");
    click(&mut settings, "term-right-click-popover-option-0");
    scroll_click(&mut settings, "term-fullscreen-menu");
    click_mouse(&mut main, MouseButton::Right, Default::default());
    assert!(main
        .debug_bounds("terminal-context-Clear Buffer")
        .is_some());
    assert_eq!(read(), before);
    main.simulate_keystrokes("escape");
    std::fs::write(path.join("drag"), "").unwrap();
    wait(
        &mut main,
        "application enabled button motion reports",
        |ui| {
            ui.update(|_, cx| {
                session
                    .read(cx)
                    .screen_snapshot_text(300)
                    .contains("drag reporting ready")
            })
        },
    );
    let to = point(surface.x + px(32.), surface.y);
    main.simulate_mouse_down(surface, MouseButton::Left, Default::default());
    main.simulate_event(MouseMoveEvent {
        position: to,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    main.simulate_mouse_up(
        to,
        MouseButton::Left,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    wait(
        &mut main,
        "application sees its held button move and release",
        |_| {
            let data = read();
            data[before.len()..].windows(5).any(|s| s == b"\x1b[<32") && data.ends_with(b"m")
        },
    );
    let after_drag = read();
    let select_modifiers = if cfg!(target_os = "macos") {
        Modifiers {
            alt: true,
            ..Default::default()
        }
    } else {
        Modifiers {
            shift: true,
            ..Default::default()
        }
    };
    let cell = main.update(|w, cx| {
        let s = shell.read(cx);
        let id = session.read(cx).session_id.clone();
        let pane = s
            .workspace_controller
            .get_workspace(&s.active_tab_id)
            .unwrap()
            .read(cx)
            .panes[&id]
            .clone();
        pane.update(cx, |v, cx| {
            gpui_kit::EntityInputHandler::bounds_for_range(
                v,
                0..0,
                gpui_kit::Bounds::default(),
                w,
                cx,
            )
            .unwrap()
        })
    });
    let selection_end = cell.center();
    let selection_start = point(selection_end.x - cell.size.width * 4., selection_end.y);
    main.simulate_mouse_down(selection_start, MouseButton::Left, select_modifiers);
    main.simulate_event(MouseMoveEvent {
        position: selection_end,
        pressed_button: Some(MouseButton::Left),
        modifiers: select_modifiers,
        ..Default::default()
    });
    main.simulate_mouse_up(selection_end, MouseButton::Left, select_modifiers);
    assert_eq!(
        after_drag,
        read(),
        "force-selecting locally does not send a drag into the application"
    );
    let saved =
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(path.to_owned()).unwrap();
    assert_eq!(
        saved.settings().terminal_settings.middle_click_action(),
        "context-menu"
    );
    assert!(
        saved
            .settings()
            .terminal_settings
            .show_context_menu_over_fullscreen_apps
    );
}

fn select_word_before_cursor(
    main: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    session: &Entity<TerminalSessionEntity>,
    before_cursor: f32,
) -> String {
    let cursor = main.update(|w, cx| {
        let root = shell.read(cx);
        let id = session.read(cx).session_id.clone();
        let pane = root
            .workspace_controller
            .get_workspace(&root.active_tab_id)
            .unwrap()
            .read(cx)
            .panes[&id]
            .clone();
        pane.update(cx, |v, cx| {
            gpui_kit::EntityInputHandler::bounds_for_range(
                v,
                0..0,
                gpui_kit::Bounds::default(),
                w,
                cx,
            )
            .unwrap()
        })
    });
    let at = point(
        cursor.center().x - cursor.size.width * before_cursor,
        cursor.center().y,
    );
    main.simulate_event(MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    main.simulate_mouse_up(at, MouseButton::Left, Default::default());
    main.update(|_, cx| session.read(cx).copy_selection().unwrap())
}

#[::core::prelude::v1::test]
fn double_click_word_separators_update_existing_terminal_and_restore_on_restart() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"words","label":"words","protocol":"local","hostname":"localhost","localShell":"/bin/sh",
        "localShellArgs":["-i"],"localStartDir":root.path()
    })).unwrap()).unwrap();
    let (app, shell, mut main) = window(root.path());
    let terminal_text = |main: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
        let session = activate(main, shell, "vault-host-card-words");
        wait(main, "word selection shell connected", |ui| {
            ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected)
        });
        main.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.send_input_local_only(
                    bytes::Bytes::from_static(b"printf '\\r\\nalpha:beta'; exec /bin/cat\r"),
                    cx,
                )
            })
        });
        wait(
            main,
            "word selection text printed at known cursor position",
            |ui| {
                ui.update(|_, cx| {
                    let engine = &session.read(cx).engine;
                    engine.snapshot(false).cursor_col == 10
                        && engine.screen_snapshot_text(300).ends_with("alpha:beta")
                })
            },
        );
        session
    };
    let session = terminal_text(&mut main, &shell);
    assert_eq!(
        select_word_before_cursor(&mut main, &shell, &session, 2.),
        "alpha:beta"
    );
    let settings = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(settings, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "term-word-separators");
    settings.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    settings.simulate_input(" :");
    settings.run_until_parked();
    assert_eq!(
        select_word_before_cursor(&mut main, &shell, &session, 2.),
        "beta"
    );
    assert_eq!(
        select_word_before_cursor(&mut main, &shell, &session, 5.),
        "alpha:beta"
    );
    let (_again, shell, mut second) = window(root.path());
    let reopened = terminal_text(&mut second, &shell);
    assert_eq!(
        select_word_before_cursor(&mut second, &shell, &reopened, 2.),
        "beta"
    );
}

#[::core::prelude::v1::test]
fn ordinary_paste_keeps_emoji_preserves_privacy_and_paces_confirmed_lines() {
    use gpui_kit::ClipboardItem;
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let mut vault = VaultRuntime::open_in_dir(path.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"paste","label":"paste","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":path})).unwrap()).unwrap();
    std::fs::write(
        path.join("paste.py"),
        r#"
import os, select, tty
from pathlib import Path
tty.setraw(0)
os.write(1,b'\x1b[?2004h\r\nbracketed ready')
with open('pasted','ab',buffering=0) as out:
    while Path('paste.py').exists():
        for flag,text in [('private',b'\r\nPassword: '),('clear',b'\r\nsafe$ ')]:
            if Path(flag).exists():
                Path(flag).unlink()
                os.write(1,text)
        if select.select([0],[],[],.02)[0]:
            data=os.read(0,4096)
            if not data: break
            out.write(data)
"#,
    )
    .unwrap();
    let (app, shell, mut main) = window(path);
    let session = activate(&mut main, &shell, "vault-host-card-paste");
    wait(&mut main, "paste shell connected", |ui| {
        ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected)
    });
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input_local_only(bytes::Bytes::from_static(b"exec python3 paste.py\r"), cx)
        })
    });
    let screen =
        |ui: &mut VisualTestContext| ui.update(|_, cx| session.read(cx).screen_snapshot_text(300));
    wait(&mut main, "application enabled bracketed paste", |ui| {
        screen(ui).ends_with("bracketed ready")
    });
    let paste = |ui: &mut VisualTestContext, text: &str| {
        ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
        let at = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        ui.simulate_mouse_down(at, MouseButton::Middle, Default::default());
        ui.simulate_mouse_up(at, MouseButton::Middle, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
    };
    let get = || std::fs::read(path.join("pasted")).unwrap_or_default();
    paste(&mut main, "👩‍💻\u{200b}\r\nب\u{200c}ب");
    wait(
        &mut main,
        "default multi-line paste preserves ZWJ and ZWNJ",
        |_| get() == "\x1b[200~👩‍💻\rب\u{200c}ب\x1b[201~".as_bytes(),
    );
    let opts = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(opts, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "term-bracketed-paste");
    scroll_click(&mut settings, "term-confirm-multiline-paste");
    scroll_click(&mut settings, "term-confirm-multiline-paste-min-lines");
    settings.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    settings.simulate_input("1");
    settings.run_until_parked();
    let source_tab = main.update(|_, cx| shell.read(cx).active_tab_id.clone());
    paste(&mut main, "tab change");
    main.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    main.update(|w, cx| w.render_frame(cx));
    let backdrop = main.debug_bounds("terminal-paste-backdrop").unwrap();
    let size = main.update(|w, _| w.viewport_size());
    assert!(
        backdrop.size.width >= size.width - px(2.) && backdrop.size.height >= size.height - px(2.),
        "paste review remains on top of the complete window when tabs change"
    );
    let outside = point(backdrop.left() + px(8.), backdrop.top() + px(8.));
    main.simulate_mouse_down(outside, MouseButton::Left, Default::default());
    main.simulate_mouse_up(outside, MouseButton::Left, Default::default());
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("terminal-paste-backdrop").is_none());
    main.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(source_tab.clone(), w, cx)));
    main.update(|w, cx| w.render_frame(cx));
    let before = get();
    paste(&mut main, "single");
    main.update(|_, cx| {
        assert!(matches!(
            session.read(cx).active_prompt,
            Some(
                netcatty_terminal::backend::TerminalPrompt::MultilinePasteConfirm {
                    line_count: 1,
                    ..
                }
            )
        ))
    });
    main.update(|_, cx| session.update(cx, |s, cx| s.paste_text("latest", false, cx)));
    main.update(|w, cx| w.render_frame(cx));
    main.simulate_keystrokes("escape");
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("terminal-paste-backdrop").is_none());
    paste(&mut main, "cancel");
    let cancel = connection_action(&mut main, "terminal.pasteConfirm.cancel");
    let send = connection_action(&mut main, "terminal.pasteConfirm.send");
    let send_lines = connection_action(&mut main, "terminal.pasteConfirm.sendLineByLine");
    click(&mut main, cancel);
    assert_eq!(get(), before);
    paste(&mut main, "second");
    main.update(|_, cx| session.update(cx, |s, cx| s.paste_text("newest", false, cx)));
    main.update(|w, cx| w.render_frame(cx));
    main.update(|_, cx| {
        assert!(matches!(
            session.read(cx).active_prompt,
            Some(
                netcatty_terminal::backend::TerminalPrompt::MultilinePasteConfirm {
                    sensitive: false,
                    ..
                }
            )
        ))
    });
    click(&mut main, send);
    wait(
        &mut main,
        "explicit send honors disabled bracketed framing",
        |_| get().ends_with(b"newest"),
    );
    std::fs::write(path.join("private"), "").unwrap();
    wait(&mut main, "application asks for a private value", |ui| {
        screen(ui).contains("Password:")
    });
    let sid = main.update(|_, cx| session.read(cx).session_id.clone());
    let recorder = main.update(|_, cx| shell.read(cx).script_recorder.clone());
    recorder.start(&sid);
    paste(&mut main, "old\npreview");
    std::fs::write(path.join("clear"), "").unwrap();
    wait(&mut main, "application meanwhile clears the prompt", |ui| {
        screen(ui).contains("safe$")
    });
    click(&mut main, "terminal-paste-preview");
    main.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    main.simulate_input("protected");
    main.update(|w, cx| w.render_frame(cx));
    click(&mut main, send_lines);
    wait(&mut main, "edited private preview is submitted", |_| {
        get().ends_with(b"protected\r")
    });
    let steps = recorder.stop(&sid).unwrap();
    assert!(steps.iter().any(|v|matches!(v,netcatty_transport::script_runner::RecordedStep::SendLine{value,sensitive:true} if value.is_empty())));
    paste(&mut main, "one\rtwo");
    click(&mut main, send_lines);
    let end = Instant::now() + Duration::from_secs(7);
    while !get().ends_with(b"one\r") {
        main.run_until_parked();
        assert!(
            Instant::now() < end,
            "first submitted line arrives before the timer"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    main.run_until_parked();
    main.cx
        .background_executor
        .advance_clock(Duration::from_millis(249));
    main.run_until_parked();
    assert!(get().ends_with(b"one\r"));
    wait(
        &mut main,
        "last line is executed only after pacing interval",
        |_| get().ends_with(b"one\rtwo\r"),
    );
    let before_disconnect = get();
    paste(&mut main, "after disconnect");
    std::fs::remove_file(path.join("paste.py")).unwrap();
    wait(&mut main, "source disconnected during review", |ui| {
        ui.update(|_, cx| session.read(cx).status == SessionStatus::Disconnected)
    });
    if main.debug_bounds(send).is_some() {
        click(&mut main, send);
    }
    assert_eq!(get(), before_disconnect);
}

#[::core::prelude::v1::test]
fn clipboard_files_and_images_reach_the_local_program_in_priority_order() {
    use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths};
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"clipboard","label":"Clipboard","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":root.path()})).unwrap()).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id": "ssh-loopback-clipboard", "label": "SSH loopback clipboard",
        "protocol": "ssh", "hostname": "localhost", "username": "netcatty",
    })).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let term = activate(&mut ui, &shell, "vault-host-card-clipboard");
    wait(&mut ui, "connected", |ui| {
        ui.update(|_, cx| term.read(cx).status == SessionStatus::Connected)
    });
    ui.update(|_, cx| {
        term.update(cx, |s, cx| {
            s.send_input_local_only(
                bytes::Bytes::from_static(
                    b"stty raw -echo; printf '\\r\\nraw.ready'; cat > receipt\r",
                ),
                cx,
            )
        })
    });
    wait(&mut ui, "raw shell", |u| {
        u.update(|_, cx| {
            term.read(cx)
                .screen_snapshot_text(100)
                .ends_with("raw.ready")
        })
    });
    let photo = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, vec![1, 2, 3]);
    let file = root.path().join("wip notes.txt");
    std::fs::write(&file, b"test").unwrap();
    let paste = |ui: &mut VisualTestContext, item: ClipboardItem| {
        ui.update(|_, cx| cx.write_to_clipboard(item));
        let pos = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        ui.simulate_mouse_down(pos, MouseButton::Middle, Default::default());
        ui.simulate_mouse_up(pos, MouseButton::Middle, Default::default());
        ui.run_until_parked();
    };
    let clipboard = |text: &str, paths: bool| {
        let mut item = ClipboardItem::new_string(text.into());
        item.entries
            .extend(ClipboardItem::new_image(&photo).entries);
        if paths {
            item.entries
                .push(ClipboardEntry::ExternalPaths(ExternalPaths(
                    vec![file.clone(), file.clone()].into(),
                )));
        }
        item
    };
    paste(&mut ui, clipboard("fallback", true));
    paste(&mut ui, clipboard("visible", false));
    paste(&mut ui, clipboard("  ", false));
    let expected = format!("\"{}\"visible\x16", file.display());
    wait(
        &mut ui,
        "unique roots then text then the local image shortcut",
        |_| std::fs::read(root.path().join("receipt")).is_ok_and(|v| v == expected.as_bytes()),
    );
    let selected = ui.update(|_, cx| {
        term.update(cx, |s, cx| {
            s.select_all(cx);
            s.copy_selection().unwrap()
        })
    });
    ui.simulate_keystrokes("ctrl-insert");
    ui.run_until_parked();
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text())),
        Some(selected.clone())
    );
    let at = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
    ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
    let paste_selection = terminal_menu_item(&mut ui, "terminal.menu.pasteSelection");
    ui.update(|w, cx| w.click(paste_selection, cx));
    let snapshot = selected.replace("\r\n", "\r").replace('\n', "\r");
    wait(&mut ui, "menu pastes the selected rows", |_| {
        std::fs::read(root.path().join("receipt"))
            .is_ok_and(|v| v == format!("{expected}{snapshot}").as_bytes())
    });
    // The default input preference clears the selection after the menu paste.
    ui.update(|_, cx| {
        term.update(cx, |s, cx| {
            assert!(s.copy_selection().is_none());
            s.select_all(cx);
            assert_eq!(s.copy_selection().as_ref(), Some(&selected));
        });
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-shift-x"
    } else {
        "ctrl-shift-x"
    });
    wait(&mut ui, "keyboard pastes the selected rows", |_| {
        std::fs::read(root.path().join("receipt"))
            .is_ok_and(|v| v == format!("{expected}{snapshot}{snapshot}").as_bytes())
    });

    let loopback = activate(&mut ui, &shell, "vault-host-card-ssh-loopback-clipboard");
    wait(&mut ui, "SSH localhost connected to a local PTY", |ui| {
        ui.update(|_, cx| {
            let session = loopback.read(cx);
            session.status == SessionStatus::Connected && session.protocol == "local"
        })
    });
    let receipt = root.path().join("ssh-loopback-receipt");
    let raw = format!("stty raw -echo; printf '\\r\\nloopback.ready'; cat > '{}'\r", receipt.display());
    ui.update(|_, cx| {
        loopback.update(cx, |term, cx| term.send_input_local_only(bytes::Bytes::from(raw), cx))
    });
    wait(&mut ui, "SSH localhost foreground reader", |ui| {
        ui.update(|_, cx| loopback.read(cx).screen_snapshot_text(100).ends_with("loopback.ready"))
    });
    paste(&mut ui, clipboard("SSH text", true));
    wait(&mut ui, "SSH localhost inserted the clipboard text into the PTY", |_| {
        std::fs::read(&receipt).is_ok_and(|bytes| bytes == b"SSH text")
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated OpenSSH/SFTP server"]
fn ssh_clipboard_image_uploads_from_the_menu_and_live_preference() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let host = netcatty_domain::models::Host {
        id: "ssh-clipboard".into(),
        label: "SSH clipboard".into(),
        hostname: "127.0.0.1".into(),
        username: "testuser".into(),
        port: Some(22222),
        auth_method: Some(netcatty_domain::models::HostAuthMethod::Password),
        ..Default::default()
    };
    vault.upsert_host(host).unwrap();
    let (app, shell, mut ui) = window(root.path());
    let term = activate(&mut ui, &shell, "vault-host-card-ssh-clipboard");
    wait(&mut ui, "verify fixture", |ui| {
        ui.debug_bounds("connection-action-Continue").is_some()
    });
    click(&mut ui, "connection-action-Continue");
    wait(&mut ui, "SSH password", |ui| {
        ui.debug_bounds("connection-password-input").is_some()
    });
    click(&mut ui, "connection-password-input");
    ui.simulate_input(&std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap());
    ui.update(|w, cx| w.render_frame(cx));
    if ui.debug_bounds("connection-auth-continue").is_some() {
        click(&mut ui, "connection-auth-continue");
    } else {
        click(&mut ui, "connection-action-Continue");
    }
    wait(&mut ui, "connected", |ui| {
        ui.update(|_, cx| term.read(cx).status == SessionStatus::Connected)
    });
    let send = |ui: &mut VisualTestContext, data: String| {
        ui.update(|_, cx| {
            term.update(cx, |s, cx| {
                s.send_input_local_only(bytes::Bytes::from(data), cx)
            })
        })
    };
    let dir = format!("/tmp/nct clip {}", uuid::Uuid::new_v4().simple());
    send(
        &mut ui,
        format!(
            "mkdir '{dir}' && cd '{dir}' && printf '\\033]7;file://localhost%s\\007' \"$PWD\"\r"
        ),
    );
    wait(&mut ui, "remote has reported the chosen directory", |ui| {
        ui.update(|_, cx| term.read(cx).cwd.as_deref() == Some(&dir))
    });
    let mut encoded = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 2)
        .write_to(&mut encoded, image::ImageFormat::Jpeg)
        .unwrap();
    let img = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Jpeg, encoded.into_inner());
    for n in 1..=2 {
        let marker = format!("PNG{n}");
        send(
            &mut ui,
            format!("printf '{marker}=%s\\n' \"$(od -An -N8 -tx1 "),
        );
        if n == 2 {
            let settings_handle = ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.open_settings(w, cx));
                shell.read(cx).settings_window(cx).unwrap()
            });
            let mut settings = VisualTestContext::from_window(settings_handle, &app);
            settings.update(|w, cx| w.render_frame(cx));
            scroll_click(&mut settings, "settings-tab-terminal");
            scroll_click(&mut settings, "term-auto-upload-clipboard-image");
        }
        ui.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&img)));
        let center = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        let button = if n == 1 {
            MouseButton::Right
        } else {
            MouseButton::Middle
        };
        ui.simulate_mouse_down(center, button, Default::default());
        ui.simulate_mouse_up(center, button, Default::default());
        if n == 1 {
            click(&mut ui, "terminal-context-Upload clipboard image");
        }
        wait(
            &mut ui,
            "verified upload inserts a quoted image path",
            |ui| {
                ui.update(|_, cx| {
                    term.read(cx)
                        .screen_snapshot_text(100)
                        .lines()
                        .last()
                        .is_some_and(|l| l.contains(".png'"))
                })
            },
        );
        send(&mut ui, ")\"\r".into());
        wait(
            &mut ui,
            "remote program reads the converted PNG header",
            |ui| {
                ui.update(|_, cx| {
                    term.read(cx)
                        .screen_snapshot_text(100)
                        .contains(&format!("{marker}= 89 50 4e 47 0d 0a 1a 0a"))
                })
            },
        );
    }
    send(
        &mut ui,
        format!("cd / && rm -r -- '{dir}' && printf '\\n%sdone\\n' clean\r"),
    );
    wait(&mut ui, "fixture cleanup", |ui| {
        ui.update(|_, cx| {
            term.read(cx)
                .screen_snapshot_text(100)
                .lines()
                .any(|l| l == "cleandone")
        })
    });
}

#[::core::prelude::v1::test]
fn timestamp_width_follows_the_saved_hosts_font_and_alternate_screen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("clock-layout.py"),
        r#"
import os,tty
tty.setraw(0)
os.write(1,b'ready-for-clock\r\n')
while True:
    ch=os.read(0,1)
    if ch==b'a': os.write(1,b'\033[?1049h\033[H')
    if ch==b'm': os.write(1,b'\033[?1049l')
    if not ch: break
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"clock-layout","label":"Clock layout","hostname":"localhost","protocol":"local","fontSize":12,"fontSizeOverride":true,"localShell":"/bin/sh","localShellArgs":["-c","exec python3 clock-layout.py"],"localStartDir":root})).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-clock-layout");
    wait(&mut ui, "initial terminal row printed", |ui| {
        ui.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(300)
                .contains("ready-for-clock")
        })
    });
    let cursor = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
        ui.update(|w, cx| {
            let s = shell.read(cx);
            let ws = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap()
                .read(cx);
            let view = ws.panes[&ws.focused_session_id].clone();
            view.update(cx, |v, cx| {
                gpui_kit::EntityInputHandler::bounds_for_range(v, 0..0, Bounds::default(), w, cx)
                    .unwrap()
            })
        })
    };
    let left = cursor(&mut ui, &shell).left();
    click(&mut ui, "terminal-info-Clock3");
    let small = cursor(&mut ui, &shell).left() - left;
    assert!(small >= px(56.));
    assert_eq!(
        vault
            .reopen()
            .unwrap()
            .find_domain_host("clock-layout")
            .unwrap()
            .show_line_timestamps,
        Some(true)
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            let mut h = v.find_domain_host("clock-layout").unwrap().clone();
            h.font_size = Some(28.);
            v.upsert_host(h.clone()).unwrap();
            s.refresh_host_terminal_appearance(&h, cx);
            cx.notify();
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    let large = cursor(&mut ui, &shell).left() - left;
    assert!(
        large > small + px(25.),
        "font change must resize the timestamp column: {small:?} → {large:?}"
    );
    for (key, alt, offset) in [(b'a', true, px(0.)), (b'm', false, large)] {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.send_input_local_only(bytes::Bytes::from(vec![key]), cx)
            })
        });
        wait(&mut ui, "real shell switched its screen", |ui| {
            ui.update(|_, cx| session.read(cx).engine.snapshot(false).alt_screen == alt)
        });
        assert_eq!(cursor(&mut ui, &shell).left() - left, offset);
    }
    let (_app, reopened, mut second) = window(root);
    let next = activate(&mut second, &reopened, "vault-host-card-clock-layout");
    wait(&mut second, "reopened terminal row printed", |ui| {
        ui.update(|_, cx| {
            next.read(cx)
                .screen_snapshot_text(300)
                .contains("ready-for-clock")
        })
    });
    assert_eq!(cursor(&mut second, &reopened).left() - left, large);
    click(&mut second, "terminal-info-Clock3");
    assert_eq!(cursor(&mut second, &reopened).left(), left);
    assert_eq!(
        vault
            .reopen()
            .unwrap()
            .find_domain_host("clock-layout")
            .unwrap()
            .show_line_timestamps,
        Some(false)
    );
}

#[::core::prelude::v1::test]
fn host_editor_timestamps_update_existing_telnet_panes_after_save() {
    use std::io::Write;
    use std::net::TcpListener;

    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let id = "clock-telnet";
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id": id, "label": "Clock Telnet", "hostname": "127.0.0.1",
        "protocol": "telnet", "port": port, "telnetPort": port
    })).unwrap()).unwrap();

    let (app, shell, mut ui) = window(root.path());
    let first = activate(&mut ui, &shell, "vault-host-card-clock-telnet");
    let receive = |ui: &mut VisualTestContext, session: &Entity<TerminalSessionEntity>| {
        let mut peer = None;
        wait(ui, "Telnet pane read the server's timestamp fixture", |ui| {
            if peer.is_none() {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.write_all(b"real clock output\r\n").unwrap();
                        peer = Some(stream);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(err) => panic!("Telnet accept failed: {err}"),
                }
            }
            ui.update(|_, cx| session.read(cx).screen_snapshot_text(80).contains("real clock output"))
        });
        peer.unwrap()
    };
    let _first_wire = receive(&mut ui, &first);
    let second = super::ui_test_support::split_right(&mut ui, &shell, &first);
    assert_ne!(first.entity_id(), second.entity_id());
    let _second_wire = receive(&mut ui, &second);

    let read_saved = || vault.reopen().unwrap().find_domain_host(id).unwrap().show_line_timestamps;
    let check_panes = |ui: &mut VisualTestContext, enabled| {
        ui.update(|_, cx| {
            for pane in [&first, &second] {
                assert_eq!(pane.read(cx).config.show_line_timestamps, enabled);
                assert!(pane.read(cx).screen_snapshot_text(80).contains("real clock output"));
            }
        });
    };
    let open_editor = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.edit_host_from_overlay(id, w, cx));
            w.render_frame(cx);
        });
    };

    click(&mut ui, "root-tab-vault");
    open_editor(&mut ui);
    scroll_click(&mut ui, "host-show-line-timestamps");
    check_panes(&mut ui, false);
    assert_eq!(read_saved(), None);
    click(&mut ui, "host-aside-save-footer");
    check_panes(&mut ui, true);
    assert_eq!(read_saved(), Some(true));

    let session_tab = ui.update(|_, cx| {
        shell.read(cx).tabs.iter().find(|tab| tab.host_id.as_deref() == Some(id)).unwrap().id.clone()
    });
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(session_tab.clone(), w, cx)));
    open_editor(&mut ui);
    let draft_timestamp = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).show_line_timestamps)
    };
    scroll_click(&mut ui, "host-show-line-timestamps");
    assert_eq!(draft_timestamp(&mut ui), Some(false));
    for (key, expected) in [("space", true), ("enter", false)] {
        let keystroke = Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(draft_timestamp(&mut ui), Some(expected));
    }
    check_panes(&mut ui, true);
    click(&mut ui, "host-aside-save-footer");
    assert_eq!(read_saved(), Some(false));
    check_panes(&mut ui, false);
    app.quit();
}

#[::core::prelude::v1::test]
fn native_resizes_keep_the_reading_position_in_wide_live_shell_output() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("reflow.py"), r#"
import os, signal, tty
tty.setraw(0)
def record_size(*_):
    with open('columns.tmp','w') as f:
        f.write(str(os.get_terminal_size().columns))
    os.replace('columns.tmp','columns')
signal.signal(signal.SIGWINCH,record_size)
record_size()
os.write(1,b'reflow-ready\r\n')
os.read(0,1)
text=''.join(chr(0x4e00+i) for i in range(900))
os.write(1,('\r\n'+text+'\r\n'+''.join('row %d\r\n'%i for i in range(85))+'reflow-end\r\n').encode('utf-8'))
os.read(0,1)
"#).unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"read-history","label":"Read history","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 reflow.py"],"localStartDir":root})).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root);
    let term = activate(&mut ui, &shell, "vault-host-card-read-history");
    let geometry =
        |ui: &mut VisualTestContext| ui.update(|_, cx| term.read(cx).engine.dimensions());
    let upstream = || {
        std::fs::read_to_string(root.join("columns"))
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
    };
    wait(
        &mut ui,
        "local program measured the same terminal as the window",
        |ui| {
            upstream() == Some(geometry(ui).0)
                && ui.update(|_, cx| {
                    term.read(cx)
                        .screen_snapshot_text(300)
                        .contains("reflow-ready")
                })
        },
    );
    ui.update(|_, cx| {
        term.update(cx, |s, cx| {
            s.send_input_local_only(bytes::Bytes::from_static(b"g"), cx)
        })
    });
    wait(
        &mut ui,
        "local process finished writing the historical paragraph",
        |ui| {
            ui.update(|_, cx| {
                term.read(cx)
                    .screen_snapshot_text(300)
                    .contains("reflow-end")
            })
        },
    );
    let first_row = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            term.read(cx).engine.snapshot(false).visible_rows[0]
                .cells
                .iter()
                .map(|cell| cell.c)
                .filter(|c| ('一'..='鿿').contains(c))
                .collect::<String>()
        })
    };
    let mut found = false;
    for _ in 0..150 {
        let row = first_row(&mut ui);
        if row
            .chars()
            .next()
            .is_some_and(|c| (0x4e00 + 150..0x4e00 + 690).contains(&(c as u32)))
        {
            found = true;
            break;
        }
        ui.update(|_, cx| term.update(cx, |s, cx| s.scroll_lines(1, cx)));
    }
    assert!(
        found,
        "unable to find the chosen part of the original paragraph"
    );
    let before = first_row(&mut ui);
    let symbol = before.chars().next().unwrap();
    let original_window = ui.update(|w, _| w.viewport_size());
    let original_columns = geometry(&mut ui).0;
    for width in [
        original_window.width - px(239.),
        original_window.width + px(83.),
        original_window.width,
    ] {
        let previous = geometry(&mut ui).0;
        ui.simulate_resize(gpui_kit::size(width, original_window.height));
        wait(
            &mut ui,
            "the local PTY applied the window's new width",
            |ui| {
                let columns = geometry(ui).0;
                columns != previous && upstream() == Some(columns)
            },
        );
        let row = first_row(&mut ui);
        assert!(
            row.contains(symbol),
            "resize lost {symbol} from displayed row {row:?}"
        );
    }
    assert_eq!(geometry(&mut ui).0, original_columns);
    assert_eq!(first_row(&mut ui), before);
}

#[::core::prelude::v1::test]
fn saved_bold_colors_ligatures_and_line_height_apply_to_a_running_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    SettingsRuntime::open_in_dir(root.into())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings.draw_bold_in_bright_colors = false;
            s.terminal_settings.font_ligatures = false;
            s.terminal_settings.line_padding = 0.;
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    let script = r#"printf '\033]4;1;#214365\a\033]4;9;#eac417\a\033[1;7;31mFONT-RENDER\033[0m\r\n'; exec /bin/sh -i"#;
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"paint-font","label":"Paint font","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c",script],"localStartDir":root})).unwrap()).unwrap();
    let (app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-paint-font");
    let has_color = |ui: &mut VisualTestContext, color: u32| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            let wanted: Hsla = rgb(color).into();
            w.painted_quads()
                .iter()
                .any(|q| q.background.as_solid() == Some(wanted))
        })
    };
    wait(
        &mut ui,
        "the existing preference must paint SGR 1;7;31 in ordinary red",
        |ui| has_color(ui, 0x214365),
    );
    let rows = ui.update(|_, cx| session.read(cx).engine.dimensions().1);
    let handle = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "term-font-ligatures");
    scroll_click(&mut settings, "term-line-padding");
    wait(
        &mut ui,
        "font ligatures and row height update the existing shell",
        |ui| {
            ui.update(|_, cx| {
                let term = session.read(cx);
                let actual = term.resolved_config(cx);
                actual.font_ligatures
                    && actual.line_padding > 0.
                    && term.engine.dimensions().1 < rows
            })
        },
    );
    scroll_click(&mut settings, "term-bold-as-bright");
    wait(
        &mut ui,
        "the already printed inverse red cell must switch to its bright color",
        |ui| has_color(ui, 0xeac417),
    );
    assert!(!has_color(&mut ui, 0x214365));
    click(&mut settings, "term-bold-as-bright");
    wait(
        &mut ui,
        "the existing cell must switch back to ordinary red",
        |ui| has_color(ui, 0x214365),
    );
    let disk = SettingsRuntime::open_in_dir(root.into()).unwrap();
    let saved = &disk.settings().terminal_settings;
    assert!(!saved.draw_bold_in_bright_colors && saved.font_ligatures && saved.line_padding > 0.);
}

#[::core::prelude::v1::test]
fn window_resizes_wait_for_the_live_programs_synchronized_frame_or_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("synchronized-output.py"),
        r#"
import os,signal,tty
tty.setraw(0)
def save(*_):
    with open('sync-size.tmp','w') as f: f.write(str(os.get_terminal_size().columns))
    os.replace('sync-size.tmp','sync-size')
signal.signal(signal.SIGWINCH,save)
save()
os.write(1,b'frame-ready\r\n')
while True:
    ch=os.read(0,1)
    if ch==b'a': os.write(1,b'\x1b[?25;2026hFRAME-A')
    elif ch==b'b': os.write(1,b' FRAME-B\x1b[?2026l\r\n')
    elif ch==b'c': os.write(1,b'\x1b[?2026hUNFINISHED-FRAME')
    elif not ch: break
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"synced-fit","label":"Synced fit","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 synchronized-output.py"],"localStartDir":root})).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-synced-fit");
    let cols =
        |ui: &mut VisualTestContext| ui.update(|_, cx| session.read(cx).engine.dimensions().0);
    let actual_size = || {
        std::fs::read_to_string(root.join("sync-size"))
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
    };
    let ready = |ui: &mut VisualTestContext, text: &str| {
        ui.update(|_, cx| session.read(cx).screen_snapshot_text(100).contains(text))
    };
    let active = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| session.read(cx).engine.synchronized_output())
    };
    let send = |ui: &mut VisualTestContext, key: u8| {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.send_input_local_only(bytes::Bytes::from(vec![key]), cx)
            })
        })
    };
    wait(
        &mut ui,
        "child terminal starts at the displayed size",
        |ui| ready(ui, "frame-ready") && actual_size() == Some(cols(ui)),
    );
    let viewport = ui.update(|w, _| w.viewport_size());
    let original = cols(&mut ui);
    send(&mut ui, b'a');
    wait(
        &mut ui,
        "terminal application began a synchronized frame",
        active,
    );
    ui.simulate_resize(gpui_kit::size(viewport.width - px(80.), viewport.height));
    ui.simulate_resize(gpui_kit::size(viewport.width - px(240.), viewport.height));
    for _ in 0..3 {
        ui.update(|w, cx| w.render_frame(cx));
    }
    assert_eq!(cols(&mut ui), original);
    assert_eq!(actual_size(), Some(original));
    assert!(!ready(&mut ui, "FRAME-A"));
    send(&mut ui, b'b');
    wait(
        &mut ui,
        "only the completed frame is shown and the PTY uses the final width",
        |ui| {
            !active(ui)
                && cols(ui) < original
                && actual_size() == Some(cols(ui))
                && ready(ui, "FRAME-A FRAME-B")
        },
    );
    let reduced = cols(&mut ui);
    send(&mut ui, b'c');
    wait(
        &mut ui,
        "an unfinished frame holds the second resize",
        active,
    );
    ui.simulate_resize(viewport);
    for _ in 0..3 {
        ui.update(|w, cx| w.render_frame(cx));
    }
    assert_eq!(cols(&mut ui), reduced);
    assert!(!ready(&mut ui, "UNFINISHED-FRAME"));
    wait(
        &mut ui,
        "an idle, unfinished frame releases output and restores upstream size",
        |ui| {
            !active(ui)
                && actual_size() == Some(original)
                && cols(ui) == original
                && ready(ui, "UNFINISHED-FRAME")
        },
    );
}

#[::core::prelude::v1::test]
fn live_scrollback_respects_input_output_paste_and_smooth_wheel_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("scroll.py"),
        r#"
import os,select,tty
tty.setraw(0)
os.write(1,b''.join(('scroll row %d\r\n'%i).encode() for i in range(200)))
os.write(1,b'SCROLL-READY')
while True:
    rf,_,_=select.select([0],[],[],0.008)
    if rf:
        ch=os.read(0,256)
        if not ch: break
        with open('keys','ab') as f: f.write(ch)
    if os.path.exists('emit'):
        with open('emit') as f: tag=f.read()
        os.remove('emit')
        if tag.startswith('CLEAR-'):
            os.write(1,b'\x1b[H\x1b[2J\x1b[3J')
        os.write(1, ('\r\n'+tag).encode())
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"scroll","label":"Scroll","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 scroll.py"],"localStartDir":root})).unwrap()).unwrap();
    let (app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-scroll");
    wait(&mut ui, "reading plenty of real terminal history", |u| {
        u.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(300)
                .contains("SCROLL-READY")
        })
    });
    let tab = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    let grid = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    let worktab = Box::leak(format!("work-tab-{tab}").into_boxed_str());
    let focus = |u: &mut VisualTestContext| {
        u.update(|w, cx| {
            w.activate_window();
            let s = shell.read(cx);
            let id = &session.read(cx).session_id;
            let pane = s
                .workspace_controller
                .get_workspace(&tab)
                .unwrap()
                .read(cx)
                .panes[id]
                .clone();
            let focus = pane.read(cx).focus_handle.clone();
            w.focus(&focus, cx);
            w.render_frame(cx);
        })
    };
    let offset = |u: &mut VisualTestContext| {
        u.update(|_, cx| session.read(cx).engine.snapshot(false).display_offset)
    };
    let wheel = |u: &mut VisualTestContext, dy: f32| {
        u.simulate_event(ScrollEvent {
            position: grid,
            delta: ScrollDelta::Lines(point(0., dy)),
            ..Default::default()
        });
        u.update(|w, cx| w.render_frame(cx));
    };
    let send = |u: &mut VisualTestContext, key: &'static str, bytes: &[u8]| {
        let keys = || std::fs::read(root.join("keys")).unwrap_or_default();
        let before = keys().len();
        focus(u);
        u.simulate_keystrokes(key);
        wait(u, "the local program received the physical key", |_| {
            keys().get(before..) == Some(bytes)
        });
    };
    let emit = |u: &mut VisualTestContext, tag: &str| {
        let temp = root.join("trigger.tmp");
        std::fs::write(&temp, tag).unwrap();
        std::fs::rename(temp, root.join("emit")).unwrap();
        wait(u, "asynchronous output reached the terminal buffer", |u| {
            u.update(|_, cx| session.read(cx).screen_snapshot_text(300).contains(tag))
        });
    };
    let paste = |u: &mut VisualTestContext, text: &str| {
        u.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
        u.simulate_mouse_down(grid, MouseButton::Middle, Default::default());
        u.simulate_mouse_up(grid, MouseButton::Middle, Default::default());
        wait(u, "local program received clipboard", |_| {
            std::fs::read(root.join("keys"))
                .unwrap_or_default()
                .ends_with(text.as_bytes())
        });
    };
    wheel(&mut ui, 20.);
    assert_eq!(offset(&mut ui), 20);
    // xterm scrolls the originating keyboard before onData sees the escape sequence.
    send(&mut ui, "up", b"\x1b[A");
    assert_eq!(offset(&mut ui), 0);
    wheel(&mut ui, 20.);
    assert_eq!(offset(&mut ui), 20);
    emit(&mut ui, "DISABLED-OUTPUT");
    assert!(offset(&mut ui) >= 20);
    send(&mut ui, "a", b"a");
    assert_eq!(offset(&mut ui), 0);
    wheel(&mut ui, 15.);
    send(&mut ui, "ctrl-c", b"\x03");
    assert_eq!(offset(&mut ui), 0);
    wheel(&mut ui, 15.);
    paste(&mut ui, "first-paste");
    assert_eq!(offset(&mut ui), 0);

    let handle = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    for row in [
        "term-scroll-on-input",
        "term-scroll-on-output",
        "term-scroll-on-key-press",
        "term-scroll-on-paste",
        "term-smooth-scrolling",
    ] {
        scroll_click(&mut settings, row);
    }
    let disk = SettingsRuntime::open_in_dir(root.into()).unwrap();
    let saved = &disk.settings().terminal_settings;
    assert!(
        !saved.scroll_on_input
            && saved.scroll_on_output
            && saved.scroll_on_key_press
            && !saved.scroll_on_paste
            && saved.smooth_scrolling
    );
    focus(&mut ui);
    wheel(&mut ui, 32.);
    let first = offset(&mut ui);
    assert!(first < 32, "animated scroll jumped directly to {first}");
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(34));
    ui.update(|w, cx| w.render_frame(cx));
    let middle = offset(&mut ui);
    assert!(
        first < middle && middle < 32,
        "first {first}, middle {middle}"
    );
    wait(&mut ui, "smooth scroll reaches target", |u| offset(u) == 32);
    send(&mut ui, "b", b"b");
    assert_eq!(offset(&mut ui), 32);
    paste(&mut ui, "second-paste");
    assert_eq!(offset(&mut ui), 32);
    send(&mut ui, "enter", b"\r");
    assert_eq!(offset(&mut ui), 0);
    wheel(&mut ui, 20.);
    wait(&mut ui, "reached history", |u| offset(u) == 20);
    emit(&mut ui, "VISIBLE-OUTPUT");
    assert_eq!(offset(&mut ui), 0);
    wheel(&mut ui, 20.);
    wait(&mut ui, "history before tab change", |u| offset(u) == 20);
    click(&mut ui, "root-tab-vault");
    emit(&mut ui, "HIDDEN-OUTPUT");
    assert!(
        offset(&mut ui) >= 20,
        "background tab consumed its pending scroll"
    );
    click(&mut ui, worktab);
    wait(&mut ui, "returning tab follows newest output", |u| {
        offset(u) == 0
    });
    // Exercise clear from the running PTY rather than the local menu action.
    for (tag, wipe) in [("CLEAR-KEEP", false), ("CLEAR-WIPE", true)] {
        scroll_click(&mut settings, "term-clear-wipes-scrollback");
        let saved = SettingsRuntime::open_in_dir(root.into()).unwrap();
        assert_eq!(saved.settings().terminal_settings.clear_wipes_scrollback, wipe);
        focus(&mut ui);
        emit(&mut ui, tag);
        let buffer = ui.update(|_, cx| session.read(cx).screen_snapshot_text(300));
        assert_eq!(buffer.contains("scroll row 180"), !wipe);
        assert_eq!(buffer.contains("HIDDEN-OUTPUT"), !wipe);
    }
}

#[::core::prelude::v1::test]
fn selection_survives_typing_and_ime_only_when_enabled_without_copying_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("selected.py"),
        r#"
import os,tty
tty.setraw(0)
os.write(1,b'\r\nselected-word')
while True:
    data=os.read(0,256)
    if not data: break
    with open('selection-input','ab') as f: f.write(data)
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"keep-selection","label":"Selection","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 selected.py"],"localStartDir":root})).unwrap()).unwrap();
    let (app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-keep-selection");
    wait(&mut ui, "selection target printed", |u| {
        u.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(300)
                .ends_with("selected-word")
        })
    });
    let select = |u: &mut VisualTestContext| select_word_before_cursor(u, &shell, &session, 2.);
    let selected = |u: &mut VisualTestContext| u.update(|_, cx| session.read(cx).copy_selection());
    let commit = |u: &mut VisualTestContext, text: &str| {
        u.update(|w, cx| {
            w.activate_window();
            let s = shell.read(cx);
            let pane = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap()
                .read(cx)
                .panes[&session.read(cx).session_id]
                .clone();
            pane.update(cx, |v, cx| {
                gpui_kit::EntityInputHandler::replace_text_in_range(v, None, text, w, cx)
            });
        })
    };
    let input = || std::fs::read(root.join("selection-input")).unwrap_or_default();
    select(&mut ui);
    ui.simulate_keystrokes("a");
    wait(&mut ui, "ordinary key reached local program", |_| {
        input() == b"a"
    });
    assert_eq!(selected(&mut ui), None);
    select(&mut ui);
    commit(&mut ui, "界");
    wait(&mut ui, "IME commit reached local program", |_| {
        input() == "a界".as_bytes()
    });
    assert_eq!(selected(&mut ui), None);
    let handle = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "term-copy-on-select");
    scroll_click(&mut settings, "term-preserve-selection");
    let original = select(&mut ui);
    assert!(!original.is_empty());
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("clipboard stays".into())));
    ui.simulate_keystrokes("b");
    commit(&mut ui, "字");
    wait(&mut ui, "both preserved inputs reached program", |_| {
        input() == "a界b字".as_bytes()
    });
    assert_eq!(selected(&mut ui), Some(original));
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some("clipboard stays")
    );
    assert!(
        SettingsRuntime::open_in_dir(root.into())
            .unwrap()
            .settings()
            .terminal_settings
            .preserve_selection_on_input
    );
}

#[::core::prelude::v1::test]
fn themed_scrollbar_tracks_live_history_through_pointer_click_and_drag() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("slider.py"),
        r#"
import os,tty
tty.setraw(0)
os.write(1,b''.join(('HISTORY-%03d\r\n'%i).encode() for i in range(340))+b'SLIDER-READY')
while True:
    data=os.read(0,1)
    if data==b'a': os.write(1,b'\x1b[?1049hALT')
    if data==b'b': os.write(1,b'\x1b[?1049l')
    if not data: break
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"slider","label":"Scroll","hostname":"localhost","protocol":"local","theme":"dracula","themeOverride":true,"localShell":"/bin/sh","localShellArgs":["-c","exec python3 slider.py"],"localStartDir":root})).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-slider");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            if s.appearance.read(cx).follow_app_terminal_theme {
                s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx);
            }
        })
    });
    wait(&mut ui, "local program printed its saved scrollback", |u| {
        u.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(600)
                .ends_with("SLIDER-READY")
        })
    });
    let grid = ui.debug_bounds("terminal-file-drop-target").unwrap();
    let move_to = |u: &mut VisualTestContext, pos, pressed| {
        u.simulate_event(MouseMoveEvent {
            position: pos,
            pressed_button: pressed,
            ..Default::default()
        });
        u.update(|w, cx| w.render_frame(cx));
    };
    move_to(&mut ui, grid.center(), None);
    let paint = |u: &mut VisualTestContext, id: &str, alpha: f32| {
        let expected = netcatty_terminal::themes::theme_by_id(id)
            .unwrap()
            .palette()
            .foreground
            .alpha(alpha);
        u.update(|w, cx| {
            w.render_frame(cx);
            w.painted_quads().iter().any(|q| {
                let width = q.bounds.size.width.0 / w.scale_factor();
                (width - 14.).abs() < 0.1 && q.background.as_solid() == Some(expected)
            })
        })
    };
    wait(
        &mut ui,
        "Dracula scrollbar painted at its ordinary opacity",
        |u| paint(u, "dracula", 0.2),
    );
    let track = ui.debug_bounds("terminal-scroll-track").unwrap();
    let thumb = ui.debug_bounds("terminal-scroll-thumb").unwrap();
    assert_eq!(track.size.width, px(14.));
    assert_eq!(thumb.size.width, track.size.width);
    let snap = ui.update(|_, cx| session.read(cx).engine.snapshot(false));
    let expected = (track.size.height.as_f32() * snap.rows as f32
        / (snap.history_size + snap.rows) as f32)
        .floor()
        .max(20.);
    assert_eq!(thumb.size.height, px(expected));
    assert!((thumb.bottom() - track.bottom()).abs() < px(1.1));
    move_to(&mut ui, thumb.center(), None);
    wait(&mut ui, "hovered thumb reflects its host foreground", |u| {
        paint(u, "dracula", 0.4)
    });
    ui.simulate_mouse_down(thumb.center(), MouseButton::Left, Default::default());
    wait(
        &mut ui,
        "pressed thumb painted at its active opacity",
        |u| paint(u, "dracula", 128. / 255.),
    );
    let first = point(track.center().x, track.top());
    move_to(&mut ui, first, Some(MouseButton::Left));
    let offset = |u: &mut VisualTestContext| {
        u.update(|_, cx| session.read(cx).engine.snapshot(false).display_offset)
    };
    assert_eq!(offset(&mut ui), snap.history_size);
    assert!(ui.update(|_, cx| session
        .read(cx)
        .engine
        .snapshot(false)
        .visible_rows
        .iter()
        .any(|r| r
            .cells
            .iter()
            .map(|c| c.c)
            .collect::<String>()
            .contains("HISTORY-000"))));
    ui.simulate_mouse_up(first, MouseButton::Left, Default::default());
    let middle = track.center();
    ui.simulate_mouse_down(middle, MouseButton::Left, Default::default());
    ui.simulate_mouse_up(middle, MouseButton::Left, Default::default());
    let current = offset(&mut ui);
    assert!(
        current.abs_diff(snap.history_size / 2) <= 1,
        "track click landed at {current}"
    );
    move_to(&mut ui, grid.center(), None);
    let following = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx);
            s.current_terminal_theme(cx).id
        })
    });
    assert_ne!(following, "dracula");
    wait(
        &mut ui,
        "changing this terminal theme recolored existing slider",
        |u| paint(u, &following, 0.2),
    );
    ui.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input_local_only(bytes::Bytes::from_static(b"a"), cx)
        })
    });
    wait(&mut ui, "alternate screen hides scroll track", |u| {
        u.update(|_, cx| session.read(cx).engine.snapshot(false).alt_screen)
            && u.debug_bounds("terminal-scroll-track").is_none()
    });
    ui.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input_local_only(bytes::Bytes::from_static(b"b"), cx)
        })
    });
    wait(&mut ui, "main buffer's history restores the slider", |u| {
        u.debug_bounds("terminal-scroll-thumb").is_some()
    });
    move_to(&mut ui, point(px(5.), px(5.)), None);
    wait(&mut ui, "slider fades out after the pointer leaves", |u| {
        u.debug_bounds("terminal-scroll-track").is_none()
    });
}

#[::core::prelude::v1::test]
fn shift_history_keys_and_wheel_bypass_live_program_mouse_tracking() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("history.py"), r#"
import os,tty
tty.setraw(0)
os.write(1,b''.join(('ROW %03d\r\n'%i).encode() for i in range(360))+b'\x1b[?1000h\x1b[?1006hHISTORY-READY')
while True:
    b=os.read(0,64)
    if not b: break
    with open('received','ab') as f: f.write(b)
    if b==b'!': os.write(1,b'\x1b[?47h\x1b[HFull-screen app')
    if b==b'~': os.write(1,b'\x1b[?47l')
"#).unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"history","label":"History","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 history.py"],"localStartDir":root})).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-history");
    wait(&mut ui, "live program enabled mouse tracking", |u| {
        u.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(3)
                .contains("HISTORY-READY")
        })
    });
    let grid = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    let snapshot =
        |u: &mut VisualTestContext| u.update(|_, cx| session.read(cx).engine.snapshot(false));
    ui.update(|w, cx| {
        w.activate_window();
        let s = shell.read(cx);
        let pane = s
            .workspace_controller
            .get_workspace(&s.active_tab_id)
            .unwrap()
            .read(cx)
            .panes[&session.read(cx).session_id]
            .clone();
        let focus = pane.read(cx).focus_handle.clone();
        w.focus(&focus, cx);
        w.render_frame(cx);
    });
    let before = snapshot(&mut ui);
    let page = before.rows - 1;
    ui.simulate_keystrokes("shift-pageup");
    assert_eq!(snapshot(&mut ui).display_offset, page);
    let wheel = |u: &mut VisualTestContext, delta, shift| {
        u.simulate_event(ScrollEvent {
            position: grid,
            delta,
            modifiers: Modifiers {
                shift,
                ..Default::default()
            },
            ..Default::default()
        });
        u.update(|w, cx| w.render_frame(cx));
    };
    wheel(&mut ui, ScrollDelta::Lines(point(0., 1.6)), true);
    assert_eq!(snapshot(&mut ui).display_offset, page + 2);
    wheel(&mut ui, ScrollDelta::Pixels(point(px(0.), px(-60.))), true);
    assert_eq!(snapshot(&mut ui).display_offset, page - 1);
    ui.simulate_keystrokes("shift-pagedown");
    assert_eq!(snapshot(&mut ui).display_offset, 0);
    wheel(&mut ui, ScrollDelta::Lines(point(0., 1.)), false);
    ui.simulate_keystrokes("x");
    wait(
        &mut ui,
        "ordinary mouse report and keyboard reached the PTY",
        |_| {
            std::fs::read(root.join("received"))
                .unwrap_or_default()
                .ends_with(b"x")
        },
    );
    let received = std::fs::read(root.join("received")).unwrap();
    assert!(
        received.starts_with(b"\x1b[<64;") && received.ends_with(b"Mx"),
        "{received:?}"
    );
    assert_eq!(
        received.iter().filter(|&&b| b == 27).count(),
        1,
        "only unmodified wheel reached the PTY"
    );
    ui.simulate_keystrokes("!");
    wait(
        &mut ui,
        "full-screen program replaced the visible grid",
        |u| snapshot(u).alt_screen,
    );
    ui.simulate_keystrokes("shift-pageup");
    wait(
        &mut ui,
        "history preview covered the live full-screen program",
        |u| u.debug_bounds("terminal-history-preview").is_some(),
    );
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-shift-a"
    });
    ui.simulate_keystrokes("ctrl-insert");
    let copied = ui.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default()
    });
    assert!(copied.contains("ROW "), "copied history page: {copied:?}");
    assert!(!copied.contains("Full-screen app"));
    assert!(ui
        .update(|_, cx| session.read(cx).engine.copy_selection(true))
        .is_none());
    assert!(ui.debug_bounds("terminal-history-preview").is_some());
    ui.simulate_mouse_down(grid, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(grid, MouseButton::Left, Modifiers::default());
    wait(&mut ui, "click dismissed preview", |u| {
        u.debug_bounds("terminal-history-preview").is_none()
    });
    wheel(&mut ui, ScrollDelta::Lines(point(0., 3.)), true);
    assert!(ui.debug_bounds("terminal-history-preview").is_some());
    ui.simulate_keystrokes("y");
    wait(
        &mut ui,
        "typing returned focus to the full-screen app",
        |u| {
            u.debug_bounds("terminal-history-preview").is_none()
                && std::fs::read(root.join("received"))
                    .unwrap_or_default()
                    .ends_with(b"!y")
        },
    );
}

#[::core::prelude::v1::test]
fn full_screen_history_recovers_redrawn_program_output_without_primary_scrollback() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("early.py"),
        r#"
import os,tty
tty.setraw(0)
os.write(1,b'\x1b[?1047h\x1b[?1000h\x1b[H')
os.write(1,('SPAN'+('界'*160)+'END\r\n').encode())
for n in range(160):
    os.write(1,('line-%03d downloading 100%%\rline-%03d done\x1b[K\r\n'%(n,n)).encode())
os.write(1,b'\x1b[2J\x1b[HLIVE-END')
while True:
    ch=os.read(0,128)
    if not ch: break
    with open('wire','ab') as f: f.write(ch)
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"early","label":"Early","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 early.py"],"localStartDir":root})).unwrap()).unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
    settings
        .update_settings(|s| {
            s.extras.insert("hotkeyScheme".into(), "pc".into());
            for (id, chord) in [
                ("select-all", "Ctrl + Alt + F11"),
                ("copy", "Ctrl + Alt + F12"),
            ] {
                s.custom_key_bindings.insert(
                    id.into(),
                    serde_json::from_value(serde_json::json!({"pc":chord})).unwrap(),
                );
            }
        })
        .unwrap();
    let (_app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-early");
    wait(
        &mut ui,
        "full-screen program discarded its old display",
        |u| u.update(|_, cx| session.read(cx).screen_snapshot_text(300) == "LIVE-END"),
    );
    let grid = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    ui.update(|w, cx| {
        w.activate_window();
        let s = shell.read(cx);
        let pane = s
            .workspace_controller
            .get_workspace(&s.active_tab_id)
            .unwrap()
            .read(cx)
            .panes[&session.read(cx).session_id]
            .clone();
        let focus = pane.read(cx).focus_handle.clone();
        w.focus(&focus, cx);
        w.render_frame(cx);
    });
    ui.simulate_event(ScrollEvent {
        position: grid,
        delta: ScrollDelta::Lines(point(0., 1000.)),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    });
    wait(&mut ui, "alternate output preview was painted", |u| {
        u.debug_bounds("terminal-history-preview").is_some()
    });
    let area = ui.debug_bounds("terminal-file-drop-target").unwrap();
    let (cols, rows) = ui.update(|_, cx| session.read(cx).engine.dimensions());
    let line_height = (area.size.height.as_f32() - 8.) / rows as f32;
    let cell_width = (area.size.width.as_f32() - 8.) / cols as f32;
    let at = |col: f32| {
        point(
            area.origin.x + px(6. + col * cell_width),
            area.origin.y + px(10.5 * line_height),
        )
    };
    ui.simulate_mouse_down(at(0.15), MouseButton::Left, Modifiers::default());
    // The history overlay selects text up to the nearest insertion point.
    let end = at(3.8);
    ui.simulate_event(MouseMoveEvent {
        position: end,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    ui.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_down(end, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(end, MouseButton::Right, Modifiers::default());
    wait(&mut ui, "history selection opened its Copy menu", |u| {
        u.debug_bounds("terminal-context-Copy").is_some()
    });
    click(&mut ui, "terminal-context-Copy");
    let selected = ui.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    });
    assert_eq!(selected, "line");
    assert!(ui.debug_bounds("terminal-history-preview").is_some());
    ui.simulate_keystrokes("ctrl-alt-f11");
    ui.simulate_keystrokes("ctrl-alt-f12");
    let text = ui.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default()
    });
    assert!(text.contains("line-000 done\nline-001 done"), "{text:?}");
    assert!(
        text.contains(&format!("SPAN{}END", "界".repeat(160))),
        "soft-wrap copy: {text:?}"
    );
    assert!(!text.contains("downloading"));
    assert!(!root.join("wire").exists());
    ui.simulate_keystrokes("z");
    wait(
        &mut ui,
        "typing returned exclusively to the running program",
        |u| {
            u.debug_bounds("terminal-history-preview").is_none()
                && std::fs::read(root.join("wire")).unwrap_or_default() == b"z"
        },
    );
}

#[::core::prelude::v1::test]
fn live_cursor_row_resize_keeps_the_ordinary_and_full_screen_projections() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("row.py"),
        r#"
import os,tty,signal
tty.setraw(0)
def resize(*args):
    w=os.get_terminal_size(0).columns
    with open('columns-new','w') as f: f.write(str(w))
    os.replace('columns-new','columns')
signal.signal(signal.SIGWINCH,resize);resize()
os.write(1,b'ROW-READY')
while True:
    key=os.read(0,1)
    if not key: break
    if key not in [b'n',b'a']: continue
    width=os.get_terminal_size(0).columns
    line=(key*max(0,width-5))+b'TAIL'
    os.write(1,(b'\x1b[?1049h' if key==b'a' else b'')+b'\x1b[2J\x1b[H'+line)
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"rowfit","label":"Row","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 row.py"],"localStartDir":root})).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-rowfit");
    let row = |u: &mut VisualTestContext| {
        u.update(|_, cx| {
            let snap = session.read(cx).engine.snapshot(false);
            snap.visible_rows[0]
                .cells
                .iter()
                .map(|cell| cell.c)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
    };
    let cols = |u: &mut VisualTestContext| u.update(|_, cx| session.read(cx).engine.dimensions().0);
    let backend = || {
        std::fs::read_to_string(root.join("columns"))
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
    };
    wait(&mut ui, "live shell wrote initial row", |u| {
        u.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(100)
                .contains("ROW-READY")
        }) && backend() == Some(cols(u))
    });
    let area = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    ui.simulate_mouse_down(area, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(area, MouseButton::Left, Modifiers::default());
    let viewport = ui.update(|w, _| w.viewport_size());
    let start = cols(&mut ui);
    for key in ["n", "a"] {
        ui.simulate_keystrokes(key);
        wait(&mut ui, "program wrote the wide cursor row", |u| {
            row(u).starts_with(key) && row(u).ends_with("TAIL")
        });
        let wide = row(&mut ui);
        ui.simulate_resize(gpui_kit::size(viewport.width - px(240.), viewport.height));
        wait(
            &mut ui,
            "local program received narrower terminal geometry",
            |u| cols(u) < start && backend() == Some(cols(u)),
        );
        let narrow = wide[..cols(&mut ui)].to_owned();
        assert_eq!(row(&mut ui), narrow);
        ui.simulate_resize(viewport);
        wait(
            &mut ui,
            "local program received its original terminal geometry",
            |u| cols(u) == start && backend() == Some(start),
        );
        assert_eq!(row(&mut ui), if key == "a" { wide } else { narrow });
    }
}

fn terminal_menu_item(ui: &mut VisualTestContext, key: &'static str) -> SharedString {
    let messages = ui.read(netcatty_ui::i18n::Messages::current);
    let label = messages.text(key);
    SharedString::from(format!("terminal-context-{label}"))
}

#[::core::prelude::v1::test]
fn save_screen_context_menu_captures_visible_rows_before_dialog_and_exports_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("save.py"),
        r#"
import os,tty,select
tty.setraw(0)
os.write(1,b''.join(('history <%03d> &\r\n'%i).encode() for i in range(140))+b'CELL <before> &')
while True:
    if os.path.exists('refresh'):
        os.unlink('refresh');os.write(1,b'\r\nAFTER-SNAPSHOT')
    if select.select([0],[],[],.02)[0]:
        k=os.read(0,128)
        if not k: break
        if k==b'a': os.write(1,b'\x1b[?1049h\x1b[?1000h\x1b[2J\x1b[HLIVE-FULLSCREEN')
"#,
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"save-screen","label":"Shelf","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 save.py"],"localStartDir":root})).unwrap()).unwrap();
    let (app, shell, mut ui) = window(root);
    let session = activate(&mut ui, &shell, "vault-host-card-save-screen");
    wait(&mut ui, "shell printed the initial screen", |u| {
        u.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(100)
                .contains("CELL <before> &")
        })
    });
    let grid = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    let save_screen = terminal_menu_item(&mut ui, "terminal.menu.saveScreen");
    let menu = |u: &mut VisualTestContext| {
        u.simulate_mouse_down(grid, MouseButton::Right, Modifiers::default());
        u.simulate_mouse_up(grid, MouseButton::Right, Modifiers::default());
        wait(u, "save screen menu item", |u| {
            u.update(|w, _| w.try_find(save_screen.clone()).is_some())
        });
    };
    let save = |u: &mut VisualTestContext| {
        menu(u);
        u.update(|w, cx| w.click(save_screen.clone(), cx));
        wait(u, "system file picker opened", |_| {
            app.did_prompt_for_new_path()
        });
    };
    let idle = |u: &mut VisualTestContext| {
        u.update(|_, cx| shell.read(cx).terminal_screen_exports.is_empty())
    };
    save(&mut ui);
    // Re-enter through the menu while the first chooser is outstanding.
    menu(&mut ui);
    ui.update(|w, cx| w.click(save_screen.clone(), cx));
    app.simulate_new_path_selection(|_| None);
    wait(&mut ui, "canceled export released dialog guard", idle);
    assert!(
        !app.did_prompt_for_new_path(),
        "duplicate save dialog remained after cancel"
    );
    let invalid = root.join("unwritable-target");
    std::fs::create_dir(&invalid).unwrap();
    let save_error = ui.read(netcatty_ui::i18n::Messages::current).text("terminal.saveScreen.failed");
    let known = crate::chrome::overlays::ToastHub::global()
        .snapshot()
        .into_iter()
        .map(|t| t.id)
        .collect::<std::collections::HashSet<_>>();
    save(&mut ui);
    app.simulate_new_path_selection(|_| Some(invalid.clone()));
    wait(
        &mut ui,
        "failed file replacement produced the localized error and released the guard",
        |u| {
            idle(u)
                && crate::chrome::overlays::ToastHub::global()
                    .snapshot()
                    .iter()
                    .any(|t| {
                        !known.contains(&t.id) && t.message == save_error
                    })
        },
    );
    let before = ui.update(|_, cx| {
        let e = &session.read(cx).engine;
        e.read_screen_context("viewport", 0, e.dimensions().1)
            .content
    });
    save(&mut ui);
    std::fs::write(root.join("refresh"), "").unwrap();
    wait(
        &mut ui,
        "program changed its displayed output while chooser was open",
        |u| {
            u.update(|_, cx| {
                session
                    .read(cx)
                    .screen_snapshot_text(100)
                    .contains("AFTER-SNAPSHOT")
            })
        },
    );
    let file = root.join("saved.txt");
    app.simulate_new_path_selection(|_| Some(file.clone()));
    wait(&mut ui, "plain screen was saved", |u| {
        idle(u) && file.is_file()
    });
    assert_eq!(std::fs::read_to_string(file).unwrap(), before);
    ui.simulate_mouse_down(grid, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(grid, MouseButton::Left, Modifiers::default());
    ui.simulate_keystrokes("a");
    wait(&mut ui, "full-screen program is active", |u| {
        u.update(|_, cx| session.read(cx).engine.snapshot(false).alt_screen)
    });
    ui.simulate_event(ScrollEvent {
        position: grid,
        delta: ScrollDelta::Lines(point(0., 900.)),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    });
    wait(&mut ui, "primary history page is visible", |u| {
        u.debug_bounds("terminal-history-preview").is_some()
    });
    save(&mut ui);
    let file = root.join("preview.html");
    app.simulate_new_path_selection(|_| Some(file.clone()));
    wait(&mut ui, "HTML history page was saved", |u| {
        idle(u) && file.is_file()
    });
    let html = std::fs::read_to_string(&file).unwrap();
    assert!(
        html.contains("history &lt;000&gt; &amp;")
            && html.contains("<html>")
            && !html.contains("LIVE-FULLSCREEN")
    );
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-shift-a"
    });
    menu(&mut ui);
    click(&mut ui, "terminal-context-Add to Conversation");
    wait(
        &mut ui,
        "history selection became an attachment in the current Catty draft",
        |u| u.debug_bounds("ai-draft-file-label-0").is_some(),
    );
}

#[::core::prelude::v1::test]
fn real_terminal_titles_follow_live_settings_in_tabs_panes_and_save_dialogs() {
    use netcatty_terminal::session_title::Mode;
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path();
    std::fs::write(root.join("title.py"),r#"
import os, tty
tty.setraw(0)
labels={b'a':'user@shell:/home/one', b'b':'⠋ Codex: fixing reports', b'c':'Project update', b'd':'zsh', b'e':'user@shell:/tmp'}
os.write(1,b'TITLE-READY')
while True:
 k=os.read(0,1)
 if not k: break
 if k in labels: os.write(1, ('\033]2;'+labels[k]+'\a').encode())
"#).unwrap();
    let mut store=VaultRuntime::open_in_dir(root.into(),true).unwrap();
    store.upsert_host(serde_json::from_value(serde_json::json!({"id":"title-source","label":"My shell","hostname":"localhost","protocol":"local","localShell":"/bin/sh","localShellArgs":["-c","exec python3 title.py"],"localStartDir":root})).unwrap()).unwrap();
    let (app,shell,mut ui)=window(root);
    let session=activate(&mut ui,&shell,"vault-host-card-title-source");
    wait(&mut ui,"program ready",|u|u.update(|_,cx|session.read(cx).screen_snapshot_text(150).contains("TITLE-READY")));
    let report=|u:&mut VisualTestContext,ch: &'static [u8],raw:&str,expected:&str| {
        u.update(|_,cx|session.update(cx,|s,cx|s.send_input(bytes::Bytes::from_static(ch),cx)));
        wait(u,"OSC title reached the pane and tab",|u|u.update(|_,cx|{
            let s=session.read(cx);
            let owner=shell.read(cx);
            let tab=owner.presented_terminal_tabs(cx).into_iter().find(|t|t.id==owner.active_tab_id).unwrap();
            s.title.as_deref()==Some(raw)&&s.display_title(cx)==expected&&tab.title==expected
        }));
    };
    report(&mut ui,b"a","user@shell:/home/one","My shell");
    report(&mut ui,b"b","⠋ Codex: fixing reports","Codex: fixing reports");
    report(&mut ui,b"c","Project update","Project update");
    let switcher_match = |u: &mut VisualTestContext, query: &'static str| {
        u.update(|w, cx| {
            shell.read(cx).quick_switcher_input.clone().update(cx, |input, cx| input.set_value(query, w, cx));
            let owner = shell.read(cx);
            owner.quick_switcher_items(&[], &owner.presented_terminal_tabs(cx), cx)
                .into_iter().find_map(|item| match item {
                    QuickSwitcherItem::SelectTab { tab_id, title, .. } if tab_id == owner.active_tab_id => Some(title),
                    _ => None,
                })
        })
    };
    assert_eq!(switcher_match(&mut ui, "My shell").as_deref(), Some("My shell"));
    assert_eq!(switcher_match(&mut ui, "Project update"), None);
    let grid=ui.debug_bounds("terminal-file-drop-target").unwrap().center();
    ui.simulate_mouse_down(grid,MouseButton::Right,Modifiers::default());
    ui.simulate_mouse_up(grid,MouseButton::Right,Modifiers::default());
    let save_screen = terminal_menu_item(&mut ui, "terminal.menu.saveScreen");
    ui.update(|w, cx| w.click(save_screen.clone(), cx));
    wait(&mut ui,"save screen opened",|_|app.did_prompt_for_new_path());
    let export = root.join("screen.html");
    app.simulate_new_path_selection(|_| Some(export.clone()));
    wait(&mut ui, "export uses the current terminal title", |_| {
        std::fs::read_to_string(&export).is_ok_and(|html|html.contains("<title>Session Log - Project update</title>"))
    });
    report(&mut ui,b"d","zsh","My shell");
    let handle=ui.update(|w,cx|{shell.update(cx,|s,cx|s.open_settings(w,cx));shell.read(cx).settings_window(cx).unwrap()});
    let mut settings=VisualTestContext::from_window(handle,&app);
    settings.update(|w,cx|w.render_frame(cx));
    scroll_click(&mut settings,"settings-tab-terminal");
    let select=|settings:&mut VisualTestContext,item:&'static str|{
        scroll_click(settings,"term-dynamic-tab-title");
        click(settings,item);
    };
    select(&mut settings,"term-dynamic-tab-title-popover-option-2");
    assert_eq!(settings.update(|_,cx|Mode::current(cx).id()),"all");
    report(&mut ui,b"e","user@shell:/tmp","user@shell:/tmp");
    let tab_id=ui.update(|_,cx|shell.read(cx).active_tab_id.clone());
    let tab = SharedString::from(tab_id.clone());
    let rename = |u: &mut VisualTestContext| {
        u.update(|w, cx| w.right_click(tab.clone(), cx));
        click(u, "tab-ctx-rename");
        click(u, "tab-inline-rename");
        u.simulate_keystrokes(if cfg!(target_os="macos"){"cmd-a"}else{"ctrl-a"});
    };
    rename(&mut ui);
    ui.simulate_input("discard");
    ui.simulate_keystrokes("escape");
    report(&mut ui,b"a","user@shell:/home/one","user@shell:/home/one");
    rename(&mut ui);
    ui.simulate_input("  Deploy  ");
    ui.simulate_keystrokes("enter");
    report(&mut ui,b"c","Project update","Deploy");
    assert_eq!(switcher_match(&mut ui, "Deploy").as_deref(), Some("Deploy"));
    assert_eq!(switcher_match(&mut ui, "My shell"), None);
    let persisted = SettingsRuntime::open_in_dir(root.into()).unwrap().load_session_restore().unwrap();
    assert_eq!(persisted.workspaces[&tab_id].session_names.values().next().map(String::as_str),Some("Deploy"));
    select(&mut settings,"term-dynamic-tab-title-popover-option-0");
    report(&mut ui,b"b","⠋ Codex: fixing reports","Deploy");
    let (_app,next_shell,mut next)=window(root);
    // Restored tabs also animate from zero opacity on their first frame.
    let select_restored = |ui: &mut VisualTestContext| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(220));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.update(|w, cx| w.click(tab.clone(), cx));
    };
    select_restored(&mut next);
    let reopened = next.read(|cx| {
        let s = next_shell.read(cx);
        assert_eq!(s.active_tab_id, tab_id);
        let sid = s.workspace_controller.focused_session_id(&tab_id, cx).unwrap();
        s.workspace_controller.sessions.get_session(&sid).unwrap()
    });
    assert_eq!(next.update(|_,cx|reopened.read(cx).display_title(cx).to_owned()),"Deploy");
    let restored=activate(&mut next,&next_shell,"vault-host-card-title-source");
    assert_eq!(next.update(|_,cx|Mode::current(cx).id()),"off");
    assert_eq!(next.update(|_,cx|restored.read(cx).display_title(cx).to_owned()),"My shell");
    ui.update(|_,cx|super::bind_global_keybindings(cx));
    click(&mut ui,"terminal-file-drop-target");
    ui.simulate_keystrokes(if cfg!(target_os="macos"){"cmd-d"}else{"ctrl-shift-d"});
    wait(&mut ui,"second pane created from the application shortcut",|u|u.update(|_,cx|{
        shell.read(cx).workspace_controller.get_workspace(&tab_id).unwrap().read(cx).panes.len()==2
    }));
    rename(&mut ui);
    ui.simulate_input("Release workspace");
    ui.simulate_keystrokes("enter");
    wait(&mut ui,"workspace title saved",|u|u.update(|_,cx|{
        shell.read(cx).presented_terminal_tabs(cx).iter().any(|t|t.id==tab_id && t.title=="Release workspace")
    }));
    let (_app,again,mut final_window)=window(root);
    select_restored(&mut final_window);
    assert_eq!(final_window.read(|cx| again.read(cx).active_tab_id.clone()), tab_id);
    let reopened_workspace=final_window.update(|_,cx|{
        let s=again.read(cx);
        (s.workspace_controller.get_workspace(&tab_id).unwrap().read(cx).panes.len(),
         s.presented_terminal_tabs(cx).into_iter().find(|t|t.id==tab_id).unwrap().title)
    });
    assert_eq!(reopened_workspace,(2,"Release workspace".into()));
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated OpenSSH server"]
fn ssh_titles_follow_nested_prompts_coding_banners_and_return_to_jump_menu() {
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path();
    let mut vault=VaultRuntime::open_in_dir(root.into(),true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"jump-title","label":"Jump session","hostname":"127.0.0.1","username":"testuser","port":22222,"protocol":"ssh","authMethod":"password","password":std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap()})).unwrap()).unwrap();
    let (_app,shell,mut ui)=window(root);
    let session=activate(&mut ui,&shell,"vault-host-card-jump-title");
    let accept_once = connection_action(&mut ui, "common.continue");
    wait(&mut ui, "fingerprint available", |u| u.debug_bounds(accept_once).is_some());
    click(&mut ui, accept_once);
    wait(&mut ui,"authenticated SSH terminal",|u|u.update(|_,cx|session.read(cx).status==SessionStatus::Connected));
    let send=|u:&mut VisualTestContext, bytes:Vec<u8>|{
        u.update(|_,cx|session.update(cx,|s,cx|s.send_input(bytes::Bytes::from(bytes),cx)));
    };
    let program=r#"
import tty,os
tty.setraw(0)
os.write(1,b'\r\nREADY-JUMP')
cases={b'1':b'\r\nOpt> 7\r\n[user@target-01 ~]$ ',b'2':b'\r\nOpt> ',b'3':b'3\r\n[user@next-02 ~]$ ',b'4':b'\r\n\033[36mOpenAI Codex (v1)\033[0m\r\n\033]2;Approval waiting\a',b'5':b'\033]2;zsh\a\r\n[Host]> '}
while True:
 key=os.read(0,1)
 if not key: break
 if key in cases: os.write(1,cases[key])
"#;
    let hex=program.bytes().map(|b|format!("{b:02x}")).collect::<String>();
    send(&mut ui,format!("exec python3 -c \"exec(bytes.fromhex('{hex}'))\"\r").into_bytes());
    wait(&mut ui,"remote test program reached prompt",|u|u.update(|_,cx|session.read(cx).screen_snapshot_text(160).contains("READY-JUMP")));
    for (key,label) in [(b'1',"target-01"),(b'2',"Jump session"),(b'3',"next-02"),(b'4',"Approval waiting"),(b'5',"Jump session")]{
        send(&mut ui,vec![key]);
        wait(&mut ui,label,|u|u.update(|_,cx|session.read(cx).display_title(cx)==label));
        if key==b'4'{assert!(ui.debug_bounds("tab-agent-codex-Waiting").is_some());}
    }
}

#[::core::prelude::v1::test]
fn telnet_bidirectional_echo_mode_and_local_echo_over_real_tcp() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    vault
        .upsert_host(
            serde_json::from_value(serde_json::json!({
                "id": "echo-telnet",
                "label": "Echo Telnet",
                "hostname": "127.0.0.1",
                "port": port,
                "protocol": "telnet"
            }))
            .unwrap(),
        )
        .unwrap();

    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let session = activate(&mut ui, &shell, "vault-host-card-echo-telnet");

    let mut peer = None;
    wait(&mut ui, "Telnet socket connected", |ui| {
        if peer.is_none() {
            match listener.accept() {
                Ok((sock, _)) => peer = Some(sock),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => panic!("accept failed: {e}"),
            }
        }
        peer.is_some() && ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    let mut peer = peer.unwrap();
    peer.set_nonblocking(true).unwrap();
    assert!(!ui.read(|cx| session.read(cx).telnet_local_echo));

    // Peer sends WONT ECHO + DO ECHO -> client enables local echo (`11b4-080`, `04d2-071/072`).
    peer.write_all(&[255, 252, 1, 255, 253, 1]).unwrap();
    wait(&mut ui, "telnet_local_echo enables after DO ECHO", |ui| {
        ui.read(|cx| session.read(cx).telnet_local_echo)
    });

    ui.update(|w, cx| {
        w.activate_window();
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap().read(cx);
        let focus = ws.panes[&session.read(cx).session_id].read(cx).focus_handle.clone();
        w.focus(&focus, cx);
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("a b backspace c enter");

    // TCP peer never echoes back, yet terminal screen receives local echo `"ac"`.
    let mut wire = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut buf = [0u8; 128];
        match peer.read(&mut buf) {
            Ok(n) if n > 0 => wire.extend_from_slice(&buf[..n]),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("read error: {e}"),
        }
        if wire.windows(b"ab\x7fc\r\n".len()).any(|w| w == b"ab\x7fc\r\n") {
            break;
        }
        assert!(Instant::now() < deadline, "peer never received typed Telnet bytes: {wire:?}");
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    wait(&mut ui, "local echo renders edited line without peer echo", |ui| {
        ui.read(|cx| session.read(cx).screen_snapshot_text(80).contains("ac"))
    });

    // Peer sends WILL ECHO -> client sends WONT ECHO and disables local echo.
    wire.clear();
    peer.write_all(&[255, 251, 1]).unwrap();
    wait(&mut ui, "telnet_local_echo disables after WILL ECHO", |ui| {
        !ui.read(|cx| session.read(cx).telnet_local_echo)
    });
    loop {
        let mut buf = [0u8; 64];
        match peer.read(&mut buf) {
            Ok(n) if n > 0 => wire.extend_from_slice(&buf[..n]),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("read error: {e}"),
        }
        if wire.windows(3).any(|w| w == [255, 252, 1]) {
            break;
        }
        assert!(Instant::now() < deadline, "missing IAC WONT ECHO wire reply: {wire:?}");
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }

    wire.clear();
    ui.simulate_keystrokes("x y enter");
    loop {
        let mut buf = [0u8; 64];
        match peer.read(&mut buf) {
            Ok(n) if n > 0 => wire.extend_from_slice(&buf[..n]),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("read error: {e}"),
        }
        if wire.windows(b"xy\r\n".len()).any(|w| w == b"xy\r\n") {
            break;
        }
        assert!(Instant::now() < deadline, "missing remote-echoed wire input: {wire:?}");
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.run_until_parked();
    assert!(!ui.read(|cx| session.read(cx).screen_snapshot_text(80).contains("xy")));
    peer.write_all(b"xy\r\n").unwrap();
    wait(&mut ui, "remote echo renders exactly once", |ui| {
        ui.read(|cx| {
            let text = session.read(cx).screen_snapshot_text(80);
            text.matches("xy").count() == 1
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_distro_banner_and_failure_fallback_preserve_saved_distro() {
    use parking_lot::Mutex;
    use russh::server::{self, ChannelOpenHandle};
    use russh::{Channel, ChannelId, Pty};
    use std::borrow::Cow;
    use std::sync::Arc;

    struct DistroTestServer {
        execs: Arc<Mutex<Vec<String>>>,
        stdout: &'static [u8],
        exit_code: u32,
    }

    impl server::Handler for DistroTestServer {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            _user: &str,
            _password: &str,
        ) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<server::Msg>,
            reply: ChannelOpenHandle,
            _: &mut server::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn pty_request(
            &mut self,
            id: ChannelId,
            _: &str,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
            _: &[(Pty, u32)],
            s: &mut server::Session,
        ) -> Result<(), Self::Error> {
            s.channel_success(id)
        }

        async fn shell_request(
            &mut self,
            id: ChannelId,
            s: &mut server::Session,
        ) -> Result<(), Self::Error> {
            s.channel_success(id)
        }

        async fn env_request(
            &mut self,
            id: ChannelId,
            _: &str,
            _: &str,
            s: &mut server::Session,
        ) -> Result<(), Self::Error> {
            s.channel_success(id)
        }

        async fn exec_request(
            &mut self,
            id: ChannelId,
            data: &[u8],
            s: &mut server::Session,
        ) -> Result<(), Self::Error> {
            self.execs.lock().push(String::from_utf8_lossy(data).into_owned());
            s.channel_success(id)?;
            if !self.stdout.is_empty() {
                s.data(id, bytes::Bytes::copy_from_slice(self.stdout))?;
            }
            s.exit_status_request(id, self.exit_code)?;
            s.eof(id)?;
            s.close(id)
        }
    }

    let cases = [
        (
            "ssh-ubuntu",
            Some("ubuntu"),
            "SSH-2.0-OpenSSH_9.9",
            b"% Invalid input\n".as_slice(),
            1u32,
            "ubuntu",
            true,
        ),
        (
            "ssh-cisco",
            None,
            "SSH-2.0-Cisco-1.25",
            b"".as_slice(),
            0u32,
            "cisco",
            false,
        ),
        (
            "ssh-win",
            None,
            "SSH-2.0-OpenSSH_for_Windows_9.5",
            b"".as_slice(),
            0u32,
            "windows",
            false,
        ),
    ];

    for (host_id, saved_distro, banner, stdout, exit_code, expected_distro, expect_exec) in cases {
        let root = tempfile::tempdir().unwrap();
        let execs = Arc::new(Mutex::new(Vec::<String>::new()));
        let rt_tmp = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = rt_tmp
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(rt_tmp);

        let host = netcatty_domain::models::Host {
            id: host_id.into(),
            label: host_id.into(),
            hostname: "127.0.0.1".into(),
            port: Some(port),
            username: "testuser".into(),
            distro: saved_distro.map(str::to_owned),
            auth_method: Some(netcatty_domain::models::HostAuthMethod::Password),
            ..Default::default()
        };
        VaultRuntime::open_in_dir(root.path().to_owned(), true)
            .unwrap()
            .upsert_host(host.clone())
            .unwrap();

        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .save_host_form_with_password(host, Some("pw".into()))
                    .unwrap();
            });
        });
        let rt = ui.read(TokioRuntime::handle);
        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed(banner));
        srv_cfg.auth_rejection_time = Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        srv_cfg.keys.push(
            russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[17u8; 32]).into(),
        );
        let srv_cfg = Arc::new(srv_cfg);
        let execs_srv = Arc::clone(&execs);
        let server_task = rt.spawn(async move {
            let std_listener = listener.into_std().unwrap();
            std_listener.set_nonblocking(true).unwrap();
            let listener = tokio::net::TcpListener::from_std(std_listener).unwrap();
            while let Ok((stream, _)) = listener.accept().await {
                let cfg = Arc::clone(&srv_cfg);
                let execs_conn = Arc::clone(&execs_srv);
                tokio::spawn(async move {
                    let _ = server::run_stream(
                        cfg,
                        stream,
                        DistroTestServer {
                            execs: execs_conn,
                            stdout,
                            exit_code,
                        },
                    )
                    .await;
                });
            }
        });

        let selector: &'static str = Box::leak(format!("vault-host-card-{host_id}").into_boxed_str());
        let session = activate(&mut ui, &shell, selector);
        let accept_once = connection_action(&mut ui, "common.continue");
        wait(&mut ui, "host key verification prompt", |u| {
            u.debug_bounds(accept_once).is_some()
        });
        click(&mut ui, accept_once);
        wait(&mut ui, "SSH session connected", |u| {
            u.read(|cx| session.read(cx).status == SessionStatus::Connected)
        });
        if expect_exec {
            wait(&mut ui, "POSIX distro probe executed", |_| !execs.lock().is_empty());
            ui.run_until_parked();
        } else {
            wait(&mut ui, "banner distro synced to vault", |u| {
                u.read(|cx| {
                    session.read(cx).distro.as_deref() == Some(expected_distro)
                        && shell
                            .read(cx)
                            .vault_runtime
                            .as_ref()
                            .unwrap()
                            .find_domain_host(host_id)
                            .and_then(|h| h.distro.as_deref())
                            == Some(expected_distro)
                })
            });
            assert!(execs.lock().is_empty());
        }
        ui.read(|cx| {
            assert_eq!(session.read(cx).distro.as_deref(), Some(expected_distro));
            let stored = shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host(host_id)
                .unwrap();
            assert_eq!(stored.distro.as_deref(), Some(expected_distro));
        });
        if expected_distro == "cisco" {
            wait(&mut ui, "first connected router tip", |ui| {
                ui.debug_bounds("network-tip-enable").is_some()
            });
            assert!(ui.debug_bounds("terminal-info-Activity").is_none());
            click(&mut ui, "network-tip-enable");
            wait(&mut ui, "router override saved", |ui| {
                ui.debug_bounds("network-device-tip").is_none()
                    && ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap()
                        .find_domain_host(host_id).unwrap().device_type.as_deref() == Some("network"))
            });
            let disk = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
            assert_eq!(disk.find_domain_host(host_id).unwrap().device_type.as_deref(), Some("network"));
            assert!(execs.lock().is_empty());
        } else {
            ui.update(|w,cx|w.render_frame(cx));
            assert!(ui.debug_bounds("network-device-tip").is_none());
            assert_eq!(ui.debug_bounds("terminal-info-Activity").is_some(), expected_distro=="ubuntu");
        }
        server_task.abort();
        app.quit();
    }
}
