use super::ui_test_support::{click, wait};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn settings_topic_filter_stays_visible_and_search_switches_pages() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(980.), px(590.)));
    super::ui_test_support::scroll_click(&mut ui, "settings-tab-terminal");
    click(&mut ui, "settings-topics-input");
    wait(&mut ui, "input group", |ui| {
        ui.debug_bounds("term-kitty-protocol").is_some() && ui.debug_bounds("term-scrollback").is_none()
    });
    let fixed = ui.debug_bounds("settings-topics-input").unwrap();
    click(&mut ui, "settings-search-open");
    ui.simulate_input("scrollback buffer");
    wait(&mut ui, "scrollback hit", |ui| ui.debug_bounds("settings-search-hit-terminal-scrollback-rows").is_some());
    click(&mut ui, "settings-search-hit-terminal-scrollback-rows");
    wait(&mut ui, "scrollback in performance", |ui| {
        ui.debug_bounds("terminal-scrollback-rows").is_some_and(|row| {
            ui.debug_bounds("settings-scroll-pane").unwrap().contains(&row.center())
        }) && ui.debug_bounds("term-kitty-protocol").is_none()
    });
    assert_eq!(ui.debug_bounds("settings-topics-input"), Some(fixed));
    super::ui_test_support::scroll_click(&mut ui, "settings-tab-system");
    click(&mut ui, "settings-topics-security");
    wait(&mut ui, "security group", |ui| {
        ui.debug_bounds("sys-network-proxy").is_some() && ui.debug_bounds("sys-temp-change").is_none()
    });
    super::ui_test_support::scroll_click(&mut ui, "settings-tab-terminal");
    wait(&mut ui, "retained filter", |ui| ui.debug_bounds("term-kitty-protocol").is_none());
    click(&mut ui, "settings-topics-all");
    wait(&mut ui, "continuous browsing", |ui| {
        ui.debug_bounds("term-kitty-protocol").is_some() && ui.debug_bounds("term-scrollback").is_some()
    });
}

#[::core::prelude::v1::test]
fn appearance_sftp_and_shortcuts_topics_filter_and_accept_search_navigation() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(820.), px(590.)));

    for (tab, topic, shown, other, query, hit, anchor) in [
        ("settings-tab-appearance", "settings-topics-interface", "appearance-language",
            "appearance-theme-mode-seg-dark", "dark", "settings-search-hit-appearance-theme", "appearance-theme"),
        ("settings-tab-file-associations", "settings-topics-browsing", "sftp-view-mode",
            "sftp-download-content", "download folder", "settings-search-hit-sftp-default-download-directory", "sftp-default-download-directory"),
        ("settings-tab-shortcuts", "settings-topics-terminal-bindings", "shortcut-pill-copy",
            "shortcuts-scheme", "keymap", "settings-search-hit-shortcuts-scheme", "shortcuts-scheme"),
    ] {
        super::ui_test_support::scroll_click(&mut ui, tab);
        click(&mut ui, topic);
        wait(&mut ui, topic, |ui| {
            ui.debug_bounds(shown).is_some() && ui.debug_bounds(other).is_none()
        });
        if topic == "settings-topics-interface" {
            assert!(ui.debug_bounds("appearance-chrome-sizing-toggle").is_some());
        }
        click(&mut ui, "settings-search-open");
        ui.simulate_input(query);
        wait(&mut ui, hit, |ui| ui.debug_bounds(hit).is_some());
        click(&mut ui, hit);
        wait(&mut ui, anchor, |ui| {
            ui.debug_bounds(anchor).is_some_and(|row| {
                ui.debug_bounds("settings-scroll-pane").unwrap().contains(&row.center())
            }) && ui.debug_bounds(shown).is_none()
        });
        if topic == "settings-topics-interface" {
            assert!(ui.debug_bounds("appearance-chrome-sizing-toggle").is_none());
        }
        click(&mut ui, "settings-topics-all");
        wait(&mut ui, tab, |ui| {
            ui.debug_bounds(shown).is_some() && ui.debug_bounds(other).is_some()
        });
    }

    click(&mut ui, "settings-topics-general");
    click(&mut ui, "settings-search-open");
    ui.simulate_input("bindings");
    let custom = "settings-search-hit-shortcuts-section-custom";
    wait(&mut ui, custom, |ui| ui.debug_bounds(custom).is_some());
    click(&mut ui, custom);
    wait(&mut ui, "all customizable binding categories", |ui| {
        ui.debug_bounds("shortcut-pill-copy").is_some()
            && ui.debug_bounds("shortcut-pill-sftp-copy").is_some()
    });
}

#[::core::prelude::v1::test]
fn settings_system_and_terminal_wheel_scroll_then_relocate_saved_controls() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| w.render_frame(cx));
    let read = || {
        let runtime = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        [runtime.session_log_preferences().enabled, runtime.settings().terminal_settings.kitty_keyboard_protocol_enabled]
    };
    let live = |cx: &App| {
        let v = view.read(cx);
        [v.settings_runtime.as_ref().unwrap().session_log_preferences().enabled, v.state.terminal_kitty]
    };
    let mut expected = read();
    for (index, tab, control, query, hit, row) in [
        (0, "settings-tab-system", "session-log-enable-control", "Enable auto-save",
            "settings-search-hit-system-session-logs-enable", "system-session-logs-enable"),
        (1, "settings-tab-terminal", "term-kitty-protocol", "Kitty",
            "settings-search-hit-terminal-kitty-protocol", "terminal-kitty-protocol"),
    ] {
        wait(&mut ui, tab, |ui| {
            let nav = ui.debug_bounds("settings-nav-viewport").unwrap();
            let target = ui.debug_bounds(tab).unwrap().center();
            if nav.contains(&target) {
                return true;
            }
            ui.simulate_event(ScrollEvent {
                position: nav.center(),
                delta: ScrollDelta::Pixels(point(px(0.), nav.center().y - target.y)),
                ..Default::default()
            });
            false
        });
        click(&mut ui, tab);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let pane = ui.debug_bounds("settings-scroll-pane").unwrap();
        let before = ui.debug_bounds(control).unwrap().center().y;
        assert!(before > pane.bottom(), "{control} must begin offscreen: {before:?}, {pane:?}");
        // The first visible frame may still move as the terminal settings rewrap.
        wait(&mut ui, control, |ui| {
            let delta = pane.center().y - ui.debug_bounds(control).unwrap().center().y;
            if delta.abs() < px(2.) {
                return true;
            }
            ui.simulate_event(ScrollEvent {
                position: point(pane.left() + px(8.), pane.center().y),
                delta: ScrollDelta::Pixels(point(px(0.), delta.clamp(px(-650.), px(650.)))),
                ..Default::default()
            });
            false
        });
        let bounds = ui.debug_bounds(control).unwrap();
        ui.simulate_event(MouseMoveEvent { position: bounds.center(), ..Default::default() });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let target = ui.debug_bounds(control).unwrap();
        eprintln!("{control}: pane={pane:?}, bounds={target:?}, click={:?}, before live={:?} disk={:?} expected={expected:?}",
            target.center(), ui.read(live), read());
        assert!(target.top() >= pane.top() && target.bottom() <= pane.bottom());
        assert!(target.left() >= pane.left() && target.right() <= pane.right());
        assert_eq!(ui.read(live), expected);
        assert_eq!(read(), expected);
        click(&mut ui, control);
        expected[index] = !expected[index];
        ui.run_until_parked();
        let observed = ui.read(live);
        eprintln!("{control}: hit={}, after live={observed:?} disk={:?} expected={expected:?}",
            observed[index] == expected[index], read());
        assert_eq!(observed, expected, "{control}: click did not update the settings view");
        wait(&mut ui, control, |_| read() == expected);
        let after = ui.debug_bounds(control).unwrap().center().y;
        assert!((pane.top()..pane.bottom()).contains(&after));
        ui.simulate_event(gpui_kit::ScrollEvent {
            position: point(pane.left() + px(8.), pane.center().y),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), before - after)),
            ..Default::default()
        });
        wait(&mut ui, tab, |ui| ui.debug_bounds(control).unwrap().center().y > pane.bottom());
        click(&mut ui, "settings-search-open");
        ui.simulate_input(query);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, hit);
        wait(&mut ui, row, |ui| {
            ui.debug_bounds(row).is_some_and(|b| (b.top() - pane.top() - px(24.)).abs() < px(2.))
        });
        let inset = ui.debug_bounds(row).unwrap().top() - pane.top();
        eprintln!("{control}: wheel {before:?} -> {after:?}, search inset {inset:?}, saved {expected:?}");
        assert_eq!(read(), expected);
    }
}

#[::core::prelude::v1::test]
fn system_preferences_do_not_fake_os_launch_or_keychain_availability() {
    use super::ui_test_support::{offline_window, scroll_click};
    let root = tempfile::tempdir().unwrap();
    let mut rt = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    rt.update_settings(|s| {
        s.extras.insert(
            "systemPrefs".into(),
            serde_json::json!({"autoLaunchEnabled":true}),
        );
        s.extras.insert(
            "networkProxy".into(),
            serde_json::json!({"mode":"custom","url":"http://127.0.0.1:1"}),
        );
    })
    .unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    assert_eq!(
        netcatty_transport::http_proxy::global_http_proxy().url,
        "http://127.0.0.1:1"
    );
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-system");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(!view.read_with(&ui, |view, _| view.state.auto_launch_supported));
    click(&mut ui, "sys-auto-launch");
    assert!(view.read_with(&ui, |view, _| view.state.auto_launch_enabled));
    for (option, mode) in [
        ("sys-network-proxy-popover-option-1", "direct"),
        ("sys-network-proxy-popover-option-0", "system"),
    ] {
        scroll_click(&mut ui, "sys-network-proxy");
        click(&mut ui, option);
        let rt = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        assert_eq!(rt.settings().extras["networkProxy"]["mode"], mode);
        assert_eq!(
            rt.settings().extras["systemPrefs"]["autoLaunchEnabled"],
            true
        );
    }
    scroll_click(&mut ui, "sys-credentials-refresh");
    wait(
        &mut ui,
        "in-memory credential protection stays unknown",
        |ui| {
            ui.debug_bounds("settings.system.credentials.unknown")
                .is_some()
        },
    );
}

#[::core::prelude::v1::test]
fn settings_search_dismisses_only_on_outside_mouse_down() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| w.render_frame(cx));

    for button in [MouseButton::Right, MouseButton::Middle, MouseButton::Left] {
        ui.simulate_keystrokes("ctrl-f");
        wait(&mut ui, "cleared search", |ui| {
            ui.debug_bounds("settings-search-hit-application-check-updates").is_some()
        });
        ui.simulate_input("zzzz-no-settings-match");
        wait(&mut ui, "empty result", |ui| ui.debug_bounds("settings-search-empty").is_some());
        for id in ["settings-search-close", "settings-search-empty"] {
            let inside = ui.debug_bounds(id).unwrap().center();
            ui.simulate_mouse_down(inside, MouseButton::Right, Default::default());
            ui.simulate_mouse_up(inside, MouseButton::Right, Default::default());
            assert!(ui.read(|cx| view.read(cx).search_expanded));
        }
        let outside = ui.debug_bounds("settings-scroll-pane").unwrap().center();
        ui.simulate_mouse_down(outside, button, Default::default());
        assert!(!ui.read(|cx| view.read(cx).search_expanded));
        ui.simulate_mouse_up(outside, button, Default::default());
    }
}

#[::core::prelude::v1::test]
fn settings_search_command_navigation_conditional_targets() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| w.render_frame(cx));
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("zh-CN"));
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("cmd-f");
    wait(&mut ui, "empty results", |ui| ui.debug_bounds("settings-search-hit-application-check-updates").is_some());
    ui.simulate_keystrokes("up");
    assert_eq!(ui.read(|cx| view.read(cx).search_active_index), 11);
    ui.simulate_keystrokes("down");
    assert_eq!(ui.read(|cx| view.read(cx).search_active_index), 0);
    ui.simulate_keystrokes("escape");
    assert!(!ui.read(|cx| view.read(cx).search_expanded));
    ui.simulate_keystrokes("cmd-f");
    wait(&mut ui, "close control", |ui| ui.debug_bounds("settings-search-close").is_some());
    ui.simulate_keystrokes("tab tab shift-tab space");
    ui.update(|w, cx| {
        assert!(!view.read(cx).search_expanded);
        assert!(view.read(cx).search_opener.is_focused(w));
    });
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "search reopened", |ui| ui.debug_bounds("settings-search-results").is_some());
    ui.simulate_keystrokes("down");
    ui.simulate_input("代理");
    wait(&mut ui, "new query", |ui| ui.debug_bounds("settings-search-hit-system-network-proxy-url").is_some());
    assert_eq!(ui.read(|cx| view.read(cx).search_active_index), 0);
    ui.simulate_keystrokes("tab tab enter");
    assert!(!ui.read(|cx| view.read(cx).search_expanded));
    for (query, hit, target) in [
        ("explorer context menu", "settings-search-hit-system-explorer-context-menu", "system-explorer-context-menu"),
        ("yingyongsuo", "settings-search-hit-system-app-lock-timeout", "system-app-lock"),
        ("代理", "settings-search-hit-system-network-proxy-url", "system-network-proxy-mode"),
        ("崩溃日志", "settings-search-hit-system-crash-logs", "system-crash-logs"),
        ("代理", "settings-search-hit-system-network-proxy-url", "system-network-proxy-url"),
    ] {
        if target == "system-network-proxy-url" {
            ui.update(|_, cx| view.update(cx, |v, _| v.state.network_proxy_mode = "Custom proxy"));
        }
        ui.simulate_keystrokes("ctrl-f");
        ui.simulate_input(query);
        wait(&mut ui, query, |ui| ui.debug_bounds(hit).is_some());
        ui.simulate_keystrokes("enter");
        wait(&mut ui, target, |ui| {
            ui.debug_bounds(target).zip(ui.debug_bounds("settings-scroll-pane"))
                .is_some_and(|(row, pane)| row.top() >= pane.top() && row.top() < pane.bottom())
        });
        ui.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.highlighted_anchor_id, Some(target));
            assert!(!v.search_expanded && !v.state.app_lock_enabled);
        });
    }
    use crate::ui_bridge::UiInputRegistry;
    let url = "settings.system.proxy.url";
    ui.update(|w, cx| UiInputRegistry::set_value(url, "http://discard.invalid", w, cx));
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert!(ui.debug_bounds("sys-proxy-save").is_none());
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|w, cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), url, cx), "");
        UiInputRegistry::set_value(url, "http://user:fixture@proxy.invalid:8080", w, cx);
        UiInputRegistry::set_value("settings.system.proxy.bypass", " localhost,example.invalid ", w, cx);
    });
    click(&mut ui, "sys-proxy-save");
    let persisted = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let proxy = &persisted.settings().extras["networkProxy"];
    assert_eq!(proxy["url"], "http://proxy.invalid:8080");
    assert_eq!(proxy["bypass"], "localhost,example.invalid");
}

#[path = "settings_system_anchor_tests.rs"]
mod settings_system_anchor_tests;

#[::core::prelude::v1::test]
fn settings_sftp_bridge_rule_roundtrip_in_temp_home() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| w.render_frame(cx));
    use super::ui_test_support::scroll_click;
    let config = root.path().join(".ssh/config");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let original = "Host devbox\n    HostName dev.invalid\n\nHost *\n    User fallback\n";
    std::fs::write(&config, original).unwrap();
    ui.update(|_, cx| view.update(cx, |v, _| {
        assert_eq!(v.vault_runtime.as_ref().unwrap().root_dir(), root.path());
        v.state.sftp_external_editor.connection_mode = "bridge";
    }));
    ui.simulate_keystrokes("cmd-f");
    ui.simulate_input("OpenSSH *.netcatty");
    wait(&mut ui, "bridge search", |ui| ui.debug_bounds("settings-search-hit-external-editor-ssh-bridge").is_some());
    click(&mut ui, "settings-search-hit-external-editor-ssh-bridge");
    wait(&mut ui, "bridge rule visible", |ui| ui.debug_bounds("sftp-bridge-install")
        .zip(ui.debug_bounds("settings-scroll-pane")).is_some_and(|(button, pane)| pane.contains(&button.center())));
    assert_eq!(std::fs::read_to_string(&config).unwrap(), original);
    scroll_click(&mut ui, "sftp-bridge-install");
    wait(&mut ui, "installed", |ui| ui.debug_bounds("sftp-bridge-remove").is_some());
    let installed = std::fs::read_to_string(&config).unwrap();
    assert!(installed.find("Host *.netcatty").unwrap() < installed.find("Host *\n").unwrap());
    scroll_click(&mut ui, "sftp-bridge-remove");
    wait(&mut ui, "removed", |ui| ui.debug_bounds("sftp-bridge-remove").is_none());
    assert_eq!(std::fs::read_to_string(config).unwrap().trim(), original.trim());
}

#[::core::prelude::v1::test]
#[ignore = "walks every settings search result in a temporary profile"]
fn settings_search_walk_all_targets() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| w.render_frame(cx));
    use crate::chrome::settings::{search_catalog::SETTINGS_SEARCH_CATALOG, SettingsPlatform};
    let mut misses = Vec::new();
    let mut count = 0;
    for entry in SETTINGS_SEARCH_CATALOG {
        if !entry.is_available_on(SettingsPlatform::current()) { continue; }
        let target = ui.update(|w, cx| view.update(cx, |v, cx| {
            v.capture_mcp_dialog("", w, cx);
            v.capture_search_target(entry.id, w, cx);
            v.highlighted_anchor_id.unwrap()
        }));
        count += 1;
        let mut visible = false;
        for _ in 0..6 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds(target).zip(ui.debug_bounds("settings-scroll-pane"))
                .is_some_and(|(bounds, pane)| bounds.top() >= pane.top() - px(1.) && bounds.top() < pane.bottom()) {
                visible = true;
                break;
            }
        }
        if !visible {
            misses.push((entry.id, target, ui.debug_bounds(target).map(|b| b.top())));
        }
    }
    eprintln!("Settings targets checked: {count}, misses: {misses:?}");
    assert!(misses.is_empty());
}

#[::core::prelude::v1::test]
fn settings_editor_approval_remove_and_path_input() {
    let root = tempfile::tempdir().unwrap();
    let open = || crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    open().trust_osc7337_host("host:example").unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| w.render_frame(cx));
    use super::ui_test_support::scroll_click;
    ui.update(|w, cx| view.update(cx, |v, cx| {
        v.capture_search_target("external-editor-default", w, cx);
    }));
    wait(&mut ui, "trusted host row", |ui| ui.debug_bounds("sftp-trust-remove-0").is_some());
    let path = "settings.sftp.external_editor.bin";
    scroll_click(&mut ui, "sftp-editor-edit");
    ui.update(|w,cx| UiInputRegistry::focus(path,w,cx));
    ui.simulate_input("/tmp/testing-editor");
    scroll_click(&mut ui, "sftp-editor-save");
    ui.run_until_parked();
    let saved = open().settings().extras["externalEditor"].clone();
    assert_eq!(saved["editors"]["zed"]["executablePath"], "/tmp/testing-editor");
    assert_eq!(saved["trustedHosts"]["host:example"], "allow");
    open().trust_osc7337_host("host:second").unwrap();
    scroll_click(&mut ui, "sftp-trust-remove-0");
    wait(&mut ui, "removed host", |ui| ui.debug_bounds("sftp-trust-remove-0").is_none());
    assert_eq!(open().settings().extras["externalEditor"]["trustedHosts"], serde_json::json!({"host:second":"allow"}));
}

#[::core::prelude::v1::test]
fn settings_vertical_navigation_skips_unavailable_plugins_and_scrolls_to_focus() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(310.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("settings-tab-plugins").is_none());
    let press = |ui: &mut VisualTestContext, key: &str| {
        ui.update(|w, cx| w.press(key, cx));
        for _ in 0..2 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
    };
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).focus_handle.is_focused(w), "initial focus");
    });
    press(&mut ui, "tab");
    ui.update(|w, cx| {
        assert!(view.read(cx).search_opener.is_focused(w), "search focus");
    });
    press(&mut ui, "tab");
    ui.update(|w, cx| assert!(view.read(cx).nav_focus.is_focused(w), "tab focus"));
    for (key, tab) in [
        ("pagedown", "system"), ("down", "application"), ("up", "system"),
        ("pageup", "application"), ("down", "appearance"), ("right", "appearance"),
        ("shift-down", "appearance"), ("end", "system"),
        ("down", "application"), ("up", "system"), ("home", "application"),
    ] {
        press(&mut ui, key);
        assert_eq!(ui.read(|cx| view.read(cx).active_tab.id()), tab, "{key}");
        let nav = ui.debug_bounds("settings-nav-viewport").unwrap();
        let row = ui.debug_bounds(match tab {
            "application" => "settings-tab-application",
            "appearance" => "settings-tab-appearance",
            "system" => "settings-tab-system",
            _ => unreachable!(),
        }).unwrap();
        assert!(nav.contains(&row.center()), "{tab} {nav:?} {row:?}");
    }
    press(&mut ui, "shift-tab");
    press(&mut ui, "enter");
    assert!(ui.read(|cx| view.read(cx).search_expanded));
    ui.simulate_input("plugin");
    press(&mut ui, "down");
    assert!(ui.debug_bounds("settings-search-hit-plugins-root").is_none());
    assert_eq!(ui.read(|cx| view.read(cx).active_tab.id()), "application");
    press(&mut ui, "escape");
    click(&mut ui, "settings-tab-appearance");
    press(&mut ui, "down");
    assert_eq!(ui.read(|cx| view.read(cx).active_tab.id()), "terminal");
    press(&mut ui, "tab");
    ui.update(|w, cx| {
        assert!(w.focused(cx).is_some());
        assert!(!view.read(cx).nav_focus.is_focused(w));
        assert!(!view.read(cx).search_opener.is_focused(w));
    });
}

#[::core::prelude::v1::test]
fn settings_keyword_rules_edit_validate_reset_and_persist() {
    use super::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(1120.), px(820.)));
    let read = || {
        let runtime = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        runtime.settings().terminal_settings.keyword_highlight_rules.clone()
    };
    scroll_click(&mut ui, "settings-tab-terminal");
    scroll_click(&mut ui, "term-kw-toggle-0");
    let initial = read();
    assert!(!initial[0].enabled);
    assert!(ui.debug_bounds("term-kw-rm-0").is_none());
    let fill = |ui: &mut VisualTestContext, label: &str, patterns: &str| {
        for (field, text) in [("term-kw-label", label), ("term-kw-color", "#345abc"), ("term-kw-patterns", patterns)] {
            click(ui, field);
            ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
            ui.simulate_input(text);
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        assert!(ui.debug_bounds("term-kw-preview").is_some());
        click(ui, "term-kw-save");
    };
    scroll_click(&mut ui, "term-kw-edit-0");
    fill(&mut ui, "Alert", "a\n[");
    assert!(ui.debug_bounds("term-kw-invalid").is_some());
    assert_eq!(read()[0].label, initial[0].label);
    fill(&mut ui, "  Alert ", " alpha \n\n beta");
    let edited = read();
    assert_eq!(edited[0].patterns, ["alpha", "beta"]);
    assert_eq!(edited[0].label, "Alert");
    assert_eq!(edited[0].customized, Some(true));
    assert!(!edited[0].enabled);
    scroll_click(&mut ui, "term-kw-restore-0");
    let reset = read();
    assert_eq!(reset[0].patterns, initial[0].patterns);
    assert_eq!(reset[0].color, "#345abc");
    assert!(!reset[0].enabled);
    assert_eq!(reset[0].customized, Some(false));
    scroll_click(&mut ui, "term-kw-edit-0");
    click(&mut ui, "term-kw-save");
    assert_eq!(read()[0].customized, Some(true));
    scroll_click(&mut ui, "term-kw-add-btn");
    click(&mut ui, "term-kw-save");
    assert_eq!(read().len(), initial.len());
    fill(&mut ui, "New", "up\ndown");
    let original = read().last().unwrap().id.clone();
    scroll_click(&mut ui, "term-kw-edit-7");
    fill(&mut ui, "Changed", "ok");
    scroll_click(&mut ui, "term-kw-reset");
    let saved = read();
    assert_eq!(saved[0].color, initial[0].color);
    assert_eq!(saved[7].id, original);
    assert_eq!(saved[7].label, "Changed");
    scroll_click(&mut ui, "term-kw-rm-7");
    assert_eq!(read().len(), initial.len());
}
