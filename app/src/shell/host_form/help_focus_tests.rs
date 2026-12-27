use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn shown(ui: &mut VisualTestContext, tooltip: &'static str) -> bool {
    ui.debug_bounds(tooltip).is_some()
}

fn prefer_interactive(ui: &mut VisualTestContext) -> bool {
    ui.update(|w, cx| HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).prefer_interactive_auth)
}

#[::core::prelude::v1::test]
fn new_host_tab_order_matches_electron_after_the_port() {
    check_tab_order("en", "host-setting-hint-Login method-text", "host-setting-hint-Prefer interactive auth-text");
}

#[::core::prelude::v1::test]
fn new_host_tab_order_in_simplified_chinese() {
    check_tab_order("zh-CN", "host-setting-hint-登录方式-text", "host-setting-hint-优先交互式认证-text");
}

fn check_tab_order(language: &str, login: &'static str, interactive: &'static str) {
    let profile = super::help_tests::profile_for(language);
    let (app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx));
    });
    frame(&mut ui);
    click(&mut ui, "host-port-input");
    frame(&mut ui);

    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    assert!(
        shown(&mut ui, login),
        "Tab 1 after the port focuses the Login method hint icon, whose tooltip opens"
    );

    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    assert!(
        !shown(&mut ui, login),
        "Tab 2 moves focus to the Login method select, hiding the hint tooltip"
    );

    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert!(
        shown(&mut ui, "host-aside-login-method-list-option-0"),
        "Enter on the focused Login method select opens its option list"
    );
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(
        !shown(&mut ui, "host-aside-login-method-list-option-0"),
        "Escape closes the Login method option list"
    );

    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    assert!(
        shown(&mut ui, interactive),
        "Tab 3 reaches the Prefer interactive auth hint icon"
    );

    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    assert!(
        !shown(&mut ui, interactive),
        "Tab 4 moves focus to the Prefer interactive auth switch"
    );
    let before = prefer_interactive(&mut ui);
    ui.update(|w, cx| w.press("space", cx));
    frame(&mut ui);
    let after_space = prefer_interactive(&mut ui);
    assert_ne!(
        after_space, before,
        "Space on the focused Prefer interactive auth switch toggles it, like Electron's Switch"
    );
    let _ = app;
}
