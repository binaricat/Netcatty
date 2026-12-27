use super::*;
use crate::shell::ui_test_support::{scroll_click, window};
use gpui_kit::test::TestWindowExt;

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}
fn edit(ui: &mut VisualTestContext, id: &'static str, text: &str) {
    scroll_click(ui, id);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    if text.is_empty() {
        ui.simulate_keystrokes("backspace");
    } else {
        ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" });
    }
    frame(ui);
}

#[::core::prelude::v1::test]
fn host_jump_order_and_timeouts_survive_switching_and_reopening() {
    use crate::shell::ui_test_support::{click, offline_window};
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, _| {
        let vault = s.vault_runtime.as_mut().unwrap();
        for id in ["target", "east", "west"] {
            vault.upsert_host(Host {
                id: id.into(),
                label: id.into(),
                hostname: format!("{id}.invalid"),
                ..Default::default()
            }).unwrap();
        }
        s.refresh_named_rows();
    }));
    let open = |ui: &mut VisualTestContext, id: &str| {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.open_edit_host_aside(id, w, cx)));
        frame(ui);
    };
    open(&mut ui, "target");
    edit(&mut ui, KEY_HOST_CONNECT_TIMEOUT, "37");
    edit(&mut ui, KEY_HOST_AUTH_TIMEOUT, "153");
    scroll_click(&mut ui, "host-aside-open-jump-hosts");
    assert!(ui.debug_bounds("jump-quick-target").is_none());
    click(&mut ui, "jump-quick-east");
    assert!(ui.debug_bounds("jump-quick-east").is_none());
    click(&mut ui, "jump-quick-west");
    click(&mut ui, "jump-up-1");
    for expected in [vec!["west", "east"], vec!["east"]] {
        click(&mut ui, "host-details-sub-panel-back");
        click(&mut ui, "host-aside-save-check");
        ui.update(|_, cx| shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let saved = vault.find_domain_host("target").unwrap();
            assert_eq!(saved.host_chain.as_ref().unwrap().host_ids, expected);
            assert_eq!(saved.ssh_tcp_connect_timeout_seconds, Some(37));
            assert_eq!(saved.ssh_auth_ready_timeout_seconds, Some(153));
            s.vault_runtime = Some(vault);
            s.refresh_named_rows();
        }));
        open(&mut ui, "west");
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            assert!(HostAsideInteractiveState::snapshot(owner, cx).jump_hops.is_empty());
            assert_eq!(UiInputRegistry::value(owner, KEY_HOST_CONNECT_TIMEOUT, cx), "20");
        });
        open(&mut ui, "target");
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            assert_eq!(HostAsideInteractiveState::snapshot(owner, cx).jump_hops, expected);
            assert_eq!(UiInputRegistry::value(owner, KEY_HOST_CONNECT_TIMEOUT, cx), "37");
            assert_eq!(UiInputRegistry::value(owner, KEY_HOST_AUTH_TIMEOUT, cx), "153");
        });
        scroll_click(&mut ui, "host-aside-open-jump-hosts");
        assert!(ui.debug_bounds("jump-quick-east").is_none());
        assert_eq!(ui.debug_bounds("jump-quick-west").is_some(), expected.len() == 1);
        if expected.len() == 2 {
            click(&mut ui, "jump-del-0");
        }
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn settings_and_host_keepalive_reach_the_next_ssh_connection() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut main) = window(profile.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, _| w.activate_window());
    frame(&mut ui);
    scroll_click(&mut ui, "settings-tab-terminal");
    let saved = || {
        let r = SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
        let t = &r.settings().terminal_settings;
        (t.keepalive_interval, t.keepalive_count_max)
    };
    assert_eq!(saved(), (30, 10));
    edit(&mut ui, "terminal-keepalive-interval-input", "3600");
    edit(&mut ui, "terminal-keepalive-count-max-input", "100");
    assert_eq!(saved(), (3600, 100));
    edit(&mut ui, "terminal-keepalive-interval-input", "3601");
    edit(&mut ui, "terminal-keepalive-count-max-input", "101");
    assert_eq!(saved(), (3600, 100));
    edit(&mut ui, "terminal-keepalive-count-max-input", "");
    edit(&mut ui, "terminal-keepalive-interval-input", "");
    assert_eq!(saved(), (0, 1));
    edit(&mut ui, "terminal-keepalive-count-max-input", "12");
    edit(&mut ui, "terminal-keepalive-interval-input", "743");
    ui.simulate_keystrokes("up down");
    frame(&mut ui);
    assert_eq!(saved(), (743, 12));

    let id = "keepalive-target";
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            w.activate_window();
            s.sync_settings_from_disk(cx);
            let h = Host {
                id: id.into(),
                label: "Target".into(),
                hostname: "localhost".into(),
                ..Default::default()
            };
            s.vault_runtime.as_mut().unwrap().upsert_host(h).unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside(id, w, cx);
        })
    });
    let launch = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let s = shell.read(cx);
            let entry = s.find_host_with_group(id).unwrap().0;
            let Some(TerminalLaunchSpec::Ssh(config)) = s.terminal_launch_for_host("", entry, None)
            else {
                panic!("missing SSH launch")
            };
            (
                config.keepalive_interval_secs,
                config.keepalive_count_max,
                config.connect_timeout_secs,
                config.auth_timeout_secs,
            )
        })
    };
    let reopen = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.save_host_form(cx).unwrap();
                s.vault_runtime = Some(s.vault_runtime.as_ref().unwrap().reopen().unwrap());
                s.refresh_named_rows();
                s.open_edit_host_aside(id, w, cx);
            })
        });
        frame(ui);
    };
    frame(&mut main);
    assert!(main.debug_bounds(KEY_HOST_KEEPALIVE_SEC).is_none());
    assert_eq!(launch(&mut main), (743, 12, 20, 120));
    scroll_click(&mut main, "host-keepalive-override");
    frame(&mut main);
    assert!(main.debug_bounds("host-keepalive-disabled").is_some());
    reopen(&mut main);
    assert_eq!(launch(&mut main), (0, 3, 20, 120));
    edit(&mut main, KEY_HOST_KEEPALIVE_SEC, "123");
    edit(&mut main, KEY_HOST_KEEPALIVE_COUNT, "9");
    main.simulate_keystrokes("up");
    frame(&mut main);
    assert_eq!(
        main.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_KEEPALIVE_COUNT, cx)),
        "10"
    );
    main.simulate_keystrokes("down");
    edit(&mut main, KEY_HOST_KEEPALIVE_COUNT, "0");
    edit(&mut main, KEY_HOST_KEEPALIVE_SEC, "");
    edit(&mut main, KEY_HOST_CONNECT_TIMEOUT, "78");
    edit(&mut main, KEY_HOST_AUTH_TIMEOUT, "256");
    edit(&mut main, KEY_HOST_AUTH_TIMEOUT, "3601");
    assert!(main.debug_bounds("host-keepalive-disabled").is_none());
    reopen(&mut main);
    assert_eq!(launch(&mut main), (123, 9, 78, 256));
    scroll_click(&mut main, "host-keepalive-override");
    reopen(&mut main);
    assert!(main.debug_bounds(KEY_HOST_KEEPALIVE_COUNT).is_none());
    assert_eq!(launch(&mut main), (743, 12, 78, 256));
    scroll_click(&mut main, "host-keepalive-override");
    reopen(&mut main);
    assert_eq!(launch(&mut main), (123, 9, 78, 256));
    app.quit();
}
