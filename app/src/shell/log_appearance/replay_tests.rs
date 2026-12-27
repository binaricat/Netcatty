use super::super::ui_test_support::{click, offline_window};
use super::*;
use crate::runtime::terminal_runtime::ConnectionLogRecord;
use gpui_kit::test::TestWindowExt;

fn fixture() -> tempfile::TempDir {
    fixture_with_alpha("alpha transcript")
}

fn fixture_with_alpha(alpha: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    for (i, id) in ["alpha", "beta", "live"].into_iter().enumerate() {
        let mut row = serde_json::json!({
            "id":id, "hostId":"host", "hostLabel":id, "hostname":"offline.invalid",
            "username":"u", "protocol":"ssh", "startTime":1740000000000_i64 + i as i64,
            "localUsername":"local", "localHostname":"workstation", "saved":true
        });
        if id != "live" {
            row["terminalData"] = if id == "alpha" { alpha.into() } else { format!("{id} transcript").into() };
            row["endTime"] = 1740000000200_i64.into();
        }
        vault
            .record_connection_log(serde_json::from_value(row).unwrap())
            .unwrap();
    }
    dir
}

fn open_gallery(shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx);
        });
        w.render_frame(cx);
    });
}

#[::core::prelude::v1::test]
fn log_replay_reuses_tabs_closes_in_opening_order_and_preserves_deleted_snapshot() {
    let dir = fixture();
    let (_app, shell, mut ui) = offline_window(dir.path());
    open_gallery(&shell, &mut ui);
    let check = |ui: &mut VisualTestContext, active: &str, ids: &[&str]| {
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.active_tab_id, active);
            assert_eq!(s.log_replays.ids(), ids);
            assert_eq!(
                s.tabs.iter().filter(|t| t.kind == WorkTabKind::Log).count(),
                ids.len()
            );
        });
    };
    click(&mut ui, "log-row-alpha");
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-row-beta");
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-row-live");
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-row-alpha");
    check(&mut ui, "log-alpha", &["log-alpha", "log-beta", "log-live"]);
    click(&mut ui, "work-tab-close-log-beta");
    check(&mut ui, "log-alpha", &["log-alpha", "log-live"]);
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-del-alpha");
    check(&mut ui, VAULT_TAB_ID, &["log-alpha", "log-live"]);
    assert!(ui.debug_bounds("log-row-alpha").is_none());
    click(&mut ui, "work-tab-log-alpha");
    assert!(ui.debug_bounds("log-export").is_some());
    ui.read(|cx| {
        let replay = shell.read(cx).log_replays.get("log-alpha").unwrap();
        assert_eq!(&*replay.logs[0].transcript, "alpha transcript");
    });
    click(&mut ui, "log-close");
    check(&mut ui, "log-live", &["log-live"]);
    click(&mut ui, "work-tab-close-log-live");
    check(&mut ui, VAULT_TAB_ID, &[]);
    assert!(ui.debug_bounds("log-row-alpha").is_none());
    let reopened = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    assert!(!reopened.history_rows().iter().any(|l| l.id == "alpha"));
}

#[::core::prelude::v1::test]
fn log_replay_updates_on_completion_then_falls_back_to_opening_snapshot_after_delete() {
    let dir = fixture();
    let (_app, shell, mut ui) = offline_window(dir.path());
    open_gallery(&shell, &mut ui);
    click(&mut ui, "log-row-live");
    assert!(ui.debug_bounds("log-export").is_none());
    let finish = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let record = ConnectionLogRecord {
                    id: "live".into(),
                    session_id: "synthetic".into(),
                    label: "live".into(),
                    hostname: "offline.invalid".into(),
                    username: "u".into(),
                    protocol: Default::default(),
                    started_at_ms: 1740000000002,
                    ended_at_ms: Some(1740000020000),
                    exit_code: Some(0),
                    transcript: "completed transcript".into(),
                };
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .record_terminal_attempt(record, None)
                    .unwrap();
                s.refresh_connection_history();
                cx.notify();
            });
            w.render_frame(cx);
        });
    };
    finish(&mut ui);
    assert!(ui.debug_bounds("log-export").is_some());
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-row-live");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.log_replays.ids(), ["log-live"]);
        let row = &s.log_replays.get("log-live").unwrap().logs[0];
        assert_eq!(row.end_time, Some(1740000020000));
        assert_eq!(&*row.transcript, "completed transcript");
    });
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-del-live");
    finish(&mut ui);
    assert!(ui.debug_bounds("log-row-live").is_none());
    click(&mut ui, "work-tab-log-live");
    assert!(ui.debug_bounds("log-view-header").is_some());
    assert!(ui.debug_bounds("log-export").is_none());
    click(&mut ui, "log-close");
    assert!(ui.debug_bounds("log-row-live").is_none());
}

#[::core::prelude::v1::test]
fn log_replay_read_only_grid_copies_visible_selection_without_mutating_transcript() {
    let dir = fixture();
    let (_app, shell, mut ui) = offline_window(dir.path());
    open_gallery(&shell, &mut ui);
    click(&mut ui, "log-row-alpha");
    ui.update(|w, cx| w.render_frame(cx));
    let origin = ui.debug_bounds("log-terminal-viewport").unwrap().origin;
    let left = origin + point(px(9.), px(14.));
    let right = origin + point(px(300.), px(14.));
    let copy = |ui: &mut VisualTestContext| {
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-c" } else { "ctrl-c" });
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
    };
    ui.simulate_mouse_down(left, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(right, Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_up(right, MouseButton::Left, Default::default());
    assert_eq!(copy(&mut ui).as_deref(), Some("alpha transcript"));

    ui.simulate_keystrokes("x backspace");
    let word = left + point(px(6.), px(0.));
    ui.simulate_event(MouseDownEvent {
        position: word,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    ui.simulate_mouse_up(word, MouseButton::Left, Default::default());
    assert_eq!(copy(&mut ui).as_deref(), Some("alpha"));
    ui.read(|cx| {
        let state = shell.read(cx).log_replays.get("log-alpha").unwrap();
        assert_eq!(&*state.logs[0].transcript, "alpha transcript");
    });
}

#[::core::prelude::v1::test]
fn log_replay_titles_follow_live_locale_and_stay_out_of_session_switcher() {
    use crate::model::HostProtocol;
    let dir = fixture();
    let (_app, shell, mut ui) = offline_window(dir.path());
    open_gallery(&shell, &mut ui);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for (id, protocol, hostname) in [
                ("alpha", HostProtocol::Local, "workstation"),
                ("beta", HostProtocol::Ssh, "box.invalid"),
                ("live", HostProtocol::Plugin, "localhost"),
            ] {
                let log = s.vault_subpages.logs.logs.iter_mut().find(|log| log.id == id).unwrap();
                log.protocol = protocol;
                log.hostname = hostname.into();
                s.open_log_replay(id, w, cx);
            }
        });
        w.render_frame(cx);
    });
    for (locale, local, remote) in [
        ("zh-CN", "日志： 本地", "日志： box.invalid"),
        ("en", "Log: Local", "Log: box.invalid"),
    ] {
        ui.update(|w, cx| {
            shell.read(cx).appearance.clone().update(cx, |store, cx| store.set_ui_language(locale, cx));
            w.render_frame(cx);
            let s = shell.read(cx);
            let tabs = s.presented_terminal_tabs(cx);
            assert_eq!(
                tabs.iter().filter(|t| t.kind == WorkTabKind::Log)
                    .map(|t| t.title.as_str()).collect::<Vec<_>>(),
                [local, remote, local]
            );
            assert_eq!(s.active_tab_id, "log-live");
        });
    }
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx));
        w.render_frame(cx);
    });
    ui.simulate_input("box.invalid");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("qs-tab-log-beta").is_none());
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("work-tab-log-beta").is_some());
}

#[::core::prelude::v1::test]
fn log_replay_drag_beyond_viewport_scrolls_reverses_and_stops_on_release() {
    let data = (0..400).map(|i| format!("row-{i:03}")).collect::<Vec<_>>().join("\r\n");
    let dir = fixture_with_alpha(&data);
    let (_app, shell, mut ui) = offline_window(dir.path());
    open_gallery(&shell, &mut ui);
    click(&mut ui, "log-row-alpha");
    let frames = |ui: &mut VisualTestContext, count| {
        for _ in 0..count {
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(51));
            ui.run_until_parked();
        }
    };
    let selected = |ui: &mut VisualTestContext| {
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-c" } else { "ctrl-c" });
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default())
    };
    frames(&mut ui, 3);
    let bounds = ui.debug_bounds("log-terminal-viewport").unwrap();
    let start = bounds.origin + point(px(65.), px(78.));
    let above = point(start.x, bounds.top() - px(51.));
    let below = point(start.x, bounds.bottom() + px(51.));
    ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(above, Some(MouseButton::Left), Default::default());
    frames(&mut ui, 4);
    let up = selected(&mut ui);
    assert!(up.starts_with("row-") && up.lines().count() >= 60, "{up:?}");
    ui.simulate_mouse_move(below, Some(MouseButton::Left), Default::default());
    frames(&mut ui, 2);
    let down = selected(&mut ui);
    assert!(down.lines().count() < up.lines().count(), "{down:?}");
    ui.simulate_mouse_up(below, MouseButton::Left, Default::default());
    frames(&mut ui, 4);
    assert_eq!(selected(&mut ui), down);
    ui.read(|cx| {
        let replay = shell.read(cx).log_replays.get("log-alpha").unwrap();
        assert_eq!(&*replay.logs[0].transcript, data);
    });
}
