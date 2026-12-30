use super::*;
use crate::shell::ui_test_support::window;
use gpui_kit::test::TestWindowExt;

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn escape_keeps_the_new_host_aside_open_like_electron() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx));
    });
    frame(&mut ui);
    assert!(ui.debug_bounds("host-aside-login-method").is_some());
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(
        ui.debug_bounds("host-aside-login-method").is_some(),
        "Electron's AsidePanel only closes from its X button; Escape leaves New Host open"
    );
    let _ = app;
}
