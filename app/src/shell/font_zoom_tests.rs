use super::terminal_emulation_tests::{activate, wait};
use super::ui_test_support::{click, scroll_click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_terminal::TerminalSessionEntity;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

struct Peer {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Peer {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = std::thread::spawn(move || {
            let output = (0..100)
                .map(|n| format!("REMOTE-ZOOM-{n}\r\n"))
                .collect::<String>();
            let mut clients = Vec::new();
            while !done.load(Ordering::Acquire) {
                if let Ok((mut connection, _)) = listener.accept() {
                    connection.set_nonblocking(false).unwrap();
                    if connection.write_all(output.as_bytes()).is_ok() {
                        clients.push(connection);
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(8));
                }
            }
        });
        Self {
            port,
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}
fn zoom_size(ui: &mut VisualTestContext, session: &Entity<TerminalSessionEntity>) -> f32 {
    ui.update(|_, cx| session.read(cx).resolved_config(cx).font_size)
}
fn size_is(ui: &mut VisualTestContext, session: &Entity<TerminalSessionEntity>, expected: f32) {
    wait(
        ui,
        &format!("displayed terminal reaches {expected}pt"),
        |ui| zoom_size(ui, session) == expected,
    );
}
fn grid(ui: &mut VisualTestContext, session: &Entity<TerminalSessionEntity>) -> Point<Pixels> {
    let id = ui.update(|_, cx| session.read(cx).session_id.clone());
    ui.debug_bounds(Box::leak(format!("terminal-grid-{id}").into_boxed_str()))
        .unwrap()
        .center()
}
fn wheel(
    ui: &mut VisualTestContext,
    session: &Entity<TerminalSessionEntity>,
    dy: f32,
    modifiers: Modifiers,
) {
    let pos = grid(ui, session);
    ui.simulate_event(ScrollEvent {
        position: pos,
        delta: ScrollDelta::Lines(point(0., dy)),
        modifiers,
        ..Default::default()
    });
    ui.run_until_parked();
}
fn key(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    session: &Entity<TerminalSessionEntity>,
    key: &str,
    modifiers: Modifiers,
) {
    ui.update(|w, cx| {
        w.activate_window();
        let s = shell.read(cx);
        let ws = s
            .workspace_controller
            .get_workspace(&s.active_tab_id)
            .unwrap()
            .read(cx);
        let focus = ws.panes[&session.read(cx).session_id]
            .read(cx)
            .focus_handle
            .clone();
        w.focus(&focus, cx);
        w.render_frame(cx);
    });
    let keystroke = Keystroke {
        modifiers,
        key: key.to_owned(),
        key_char: None,
    };
    ui.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.simulate_event(KeyUpEvent { keystroke });
    ui.run_until_parked();
}
fn focused(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
) -> Entity<TerminalSessionEntity> {
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let id = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        s.workspace_controller.sessions.get_session(&id).unwrap()
    })
}
#[::core::prelude::v1::test]
fn physical_font_zoom_targets_global_hosts_temporary_connections_and_split_panes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let server = Peer::start();
    let mut settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
    settings
        .update_settings(|s| {
            s.terminal_font_size = 18.;
            s.extras.insert("hotkeyScheme".into(), "pc".into());
            s.custom_key_bindings.insert(
                "increase-terminal-font-size".into(),
                serde_json::from_value(serde_json::json!({"extra":[{"pc":"Ctrl + Shift + I"}]}))
                    .unwrap(),
            );
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"zoom-local","label":"Zoom local","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-c","printf 'LOCAL-ZOOM'; exec /bin/cat"],"localStartDir":root})).unwrap()).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"zoom-remote","label":"Zoom remote","protocol":"telnet","hostname":"127.0.0.1","port":server.port,"telnetPort":server.port,"fontSize":31,"fontSizeOverride":true})).unwrap()).unwrap();
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let mac = Modifiers {
        platform: true,
        ..Default::default()
    };
    let saved_host = || {
        VaultRuntime::open_in_dir(root.into(), true)
            .unwrap()
            .find_domain_host("zoom-remote")
            .unwrap()
            .clone()
    };
    let saved_global = || {
        SettingsRuntime::open_in_dir(root.into())
            .unwrap()
            .settings()
            .terminal_font_size
    };
    let (app, shell, mut ui) = window(root);
    let local = activate(&mut ui, &shell, "vault-host-card-zoom-local");
    wait(&mut ui, "local program prints", |u| {
        u.update(|_, cx| {
            local
                .read(cx)
                .screen_snapshot_text(300)
                .contains("LOCAL-ZOOM")
        })
    });
    size_is(&mut ui, &local, 18.);
    let columns = ui.update(|_, cx| local.read(cx).engine.dimensions().0);
    wheel(&mut ui, &local, 8., ctrl);
    size_is(&mut ui, &local, 19.);
    wait(&mut ui, "changing fonts refits the running PTY", |u| {
        u.update(|_, cx| local.read(cx).engine.dimensions().0 < columns)
    });
    assert_eq!(saved_global(), 19.);
    key(
        &mut ui,
        &shell,
        &local,
        "i",
        Modifiers {
            shift: true,
            ..ctrl
        },
    );
    size_is(&mut ui, &local, 20.);
    key(&mut ui, &shell, &local, "-", ctrl);
    size_is(&mut ui, &local, 19.);
    key(&mut ui, &shell, &local, "0", ctrl);
    size_is(&mut ui, &local, 14.);
    for _ in 0..6 {
        key(&mut ui, &shell, &local, "-", ctrl);
    }
    size_is(&mut ui, &local, 10.);
    key(&mut ui, &shell, &local, "0", ctrl);
    size_is(&mut ui, &local, 14.);
    assert_eq!(saved_global(), 14.);

    let remote = activate(&mut ui, &shell, "vault-host-card-zoom-remote");
    wait(&mut ui, "remote Telnet program produces real rows", |u| {
        u.update(|_, cx| {
            remote
                .read(cx)
                .screen_snapshot_text(200)
                .contains("REMOTE-ZOOM-99")
        })
    });
    size_is(&mut ui, &remote, 31.);
    wheel(&mut ui, &remote, 2., mac);
    assert_eq!(zoom_size(&mut ui, &remote), 31.);
    wheel(&mut ui, &remote, 40., ctrl);
    size_is(&mut ui, &remote, 32.);
    key(&mut ui, &shell, &remote, "=", ctrl);
    assert_eq!(zoom_size(&mut ui, &remote), 32.);
    key(&mut ui, &shell, &remote, "-", ctrl);
    size_is(&mut ui, &remote, 31.);
    assert_eq!(saved_host().font_size, Some(31.));
    assert_eq!(saved_global(), 14.);
    let handle = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut options = VisualTestContext::from_window(handle, &app);
    options.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut options, "settings-tab-shortcuts");
    scroll_click(&mut options, "shortcuts-disable-zoom");
    wheel(&mut ui, &remote, 6., ctrl);
    key(&mut ui, &shell, &remote, "0", ctrl);
    assert_eq!(zoom_size(&mut ui, &remote), 31.);
    assert!(
        SettingsRuntime::open_in_dir(root.into())
            .unwrap()
            .settings()
            .disable_terminal_font_zoom
    );
    scroll_click(&mut options, "shortcuts-disable-zoom");
    scroll_click(&mut options, "shortcuts-scheme");
    click(&mut options, "shortcuts-scheme-popover-option-1");
    key(&mut ui, &shell, &remote, "0", mac);
    size_is(&mut ui, &remote, 14.);
    wheel(&mut ui, &remote, 5., mac);
    size_is(&mut ui, &remote, 15.);
    assert_eq!(saved_host().font_size, Some(15.));

    scroll_click(&mut options, "shortcuts-scheme");
    click(&mut options, "shortcuts-scheme-popover-option-0");
    key(&mut ui, &shell, &remote, "0", mac);
    assert_eq!(zoom_size(&mut ui, &remote), 15.);
    let native = if cfg!(target_os = "macos") { mac } else { ctrl };
    wheel(&mut ui, &remote, 1., native);
    size_is(&mut ui, &remote, 16.);
    wheel(&mut ui, &remote, -1., native);
    size_is(&mut ui, &remote, 15.);
    scroll_click(&mut options, "shortcuts-scheme");
    click(&mut options, "shortcuts-scheme-popover-option-1");

    let second = super::ui_test_support::split_right(&mut ui, &shell, &remote);
    assert_ne!(second.entity_id(), remote.entity_id());
    let wsid = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    let second_id = ui.update(|_, cx| second.read(cx).session_id.clone());
    wait(&mut ui, "second split starts its own remote session", |u| {
        u.update(|_, cx| {
            second
                .read(cx)
                .screen_snapshot_text(200)
                .contains("REMOTE-ZOOM-99")
        })
    });
    size_is(&mut ui, &second, 15.);
    wheel(&mut ui, &second, -1., mac);
    size_is(&mut ui, &second, 14.);
    assert_eq!(zoom_size(&mut ui, &remote), 15.);
    wheel(&mut ui, &remote, 1., mac);
    size_is(&mut ui, &remote, 16.);
    assert_eq!(zoom_size(&mut ui, &second), 14.);
    wheel(&mut ui, &remote, -1., mac);
    size_is(&mut ui, &remote, 15.);
    assert_eq!(saved_host().font_size, Some(15.));

    // A workspace keeps its identity when the other pane closes. Both
    // gestures and the theme panel still target the surviving session.
    ui.update(|_, cx| {
        let first = remote.read(cx).session_id.clone();
        shell.update(cx, |s, cx| s.close_terminal_pane(&wsid, &first, cx));
    });
    wheel(&mut ui, &second, -1., mac);
    assert_eq!(saved_host().font_size, Some(15.));
    size_is(&mut ui, &second, 13.);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeResetFontSize, cx);
            assert_eq!(second.read(cx).session_font_size, None);
            assert!(!s.side_panel_state.theme_font.font_size_overridden);
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeFontSizeDelta(-1.), cx);
            assert!(s.side_panel_state.theme_font.font_size_overridden);
        });
    });
    size_is(&mut ui, &second, 14.);
    assert_eq!(saved_host().font_size, Some(15.));

    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.quick_connect.protocol = crate::model::HostProtocol::Telnet;
            s.quick_connect.port = server.port;
            s.launch_quick_target(
                "127.0.0.1".into(),
                "zoom".into(),
                String::new(),
                String::new(),
                false,
                cx,
            )
            .unwrap();
        });
    });
    let quick = focused(&mut ui, &shell);
    wait(&mut ui, "temporary Telnet connection receives data", |u| {
        u.update(|_, cx| {
            quick
                .read(cx)
                .screen_snapshot_text(200)
                .contains("REMOTE-ZOOM-99")
        })
    });
    wheel(&mut ui, &quick, 3., mac);
    size_is(&mut ui, &quick, 15.);
    assert_eq!(saved_global(), 14.);
    assert_eq!(
        VaultRuntime::open_in_dir(root.into(), true)
            .unwrap()
            .payload()
            .hosts
            .len(),
        2
    );
    assert_eq!(
        ui.update(|_, cx| quick.read(cx).session_font_size),
        Some(15.)
    );
    let (_again, shell, mut ui) = window(root);
    ui.update(|w, cx| w.render_frame(cx));
    click(
        &mut ui,
        Box::leak(format!("workspace-tab-{wsid}").into_boxed_str()),
    );
    let restored = ui.update(|_, cx| {
        shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session(&second_id)
            .unwrap()
    });
    size_is(&mut ui, &restored, 14.);
    assert_eq!(
        ui.update(|_, cx| restored.read(cx).session_font_size),
        Some(14.)
    );
    assert_eq!(saved_host().font_size, Some(15.));
    assert_eq!(saved_global(), 14.);
}
