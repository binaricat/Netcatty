use super::*;
use crate::shell::ui_test_support::{scroll_click, window};
use gpui_kit::test::TestWindowExt;
use std::time::Duration;

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

macro_rules! hint {
    ($label:literal) => {
        (concat!("host-setting-hint-", $label), concat!("host-setting-hint-", $label, "-text"))
    };
}

#[::core::prelude::v1::test]
fn host_form_help_opens_on_hover_or_keyboard_focus_and_dismisses_independently() {
    check_help("en", hint!("Login method"), hint!("Prefer interactive auth"), hint!("Notes"));
}

#[::core::prelude::v1::test]
fn host_form_help_in_simplified_chinese() {
    check_help("zh-CN", hint!("登录方式"), hint!("优先交互式认证"), hint!("备注"));
}

#[::core::prelude::v1::test]
fn long_tooltips_wrap_without_stretching_short_labels() {
    use gpui_kit::base::ElementExt as _;
    use netcatty_ui::{controls::nc_tooltip_builder, tokens::UiTokens};
    let profile = profile_for("en");
    let (app, _shell, mut ui) = crate::shell::ui_test_support::offline_window(profile.path());
    for (width, scale) in [(944., 1.), (320., 1.5), (800., 2.)] {
        ui.simulate_resize(size(px(width), px(800.)));
        ui.simulate_scale_factor_change(scale);
        frame(&mut ui);
        for kit in [false, true] {
            let mut measure = |text: String| {
                let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
                let result = bounds.clone();
                ui.draw(Point::default(), AvailableSpace::min_size(), |w, cx| {
                    let view = if kit {
                        netcatty_ui::controls::text_tooltip(text).build(w, cx)
                    } else {
                        nc_tooltip_builder(text, UiTokens::light_snow())(w, cx)
                    };
                    div().on_prepaint(move |b, _, _| result.set(b)).child(view)
                });
                bounds.get().size
            };
            let short = measure("Save".into());
            let long = measure("LongHost".repeat(25) + "END");
            assert!(short.width < px(120.) && short.height > px(0.));
            assert!(long.width <= px(width) && long.height > short.height, "{kit} {width}: {long:?}");
        }
    }
    app.quit();
}

pub(super) fn profile_for(language: &str) -> tempfile::TempDir {
    let profile = tempfile::tempdir().unwrap();
    crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(profile.path().into())
        .unwrap()
        .update_settings(|s| s.ui_language = language.into())
        .unwrap();
    profile
}

#[::core::prelude::v1::test]
fn host_form_chinese_rows_keep_controls_at_fixed_width() {
    let profile = profile_for("zh-CN");
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(profile.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx)));
    // Keep vertical scrolling out of this horizontal layout check.
    let mut wide = None;
    let mut inset = None;
    for (viewport, panel) in [(1500., 720.), (1000., 420.), (820., 321.), (820., 320.), (800., 320.)] {
        ui.simulate_resize(size(px(viewport), px(5000.)));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.host_editor_width = panel;
            cx.notify();
        }));
        frame(&mut ui);
        let mut bounds = |id| ui.debug_bounds(id).expect(id);
        let bar = bounds("host-aside-protocol-bar");
        let padding = px(panel) - bar.size.width;
        assert_eq!(*inset.get_or_insert(padding), padding, "{viewport}/{panel}");
        assert!(bar.right() <= px(viewport));
        let mut end = bar.left();
        for id in ["host-aside-protocol-bar-ssh", "host-aside-protocol-bar-rdp",
            "host-aside-protocol-bar-vnc", "host-aside-protocol-bar-telnet"] {
            let tab = bounds(id);
            assert_eq!(tab.center().y, bar.center().y);
            assert_eq!(tab.left() - end, px(4.));
            assert!((tab.size.width - (bar.size.width - px(20.)) / 4.).abs() <= px(1.));
            end = tab.right();
        }
        assert_eq!(bar.right() - end, px(4.));
        for (icon, field) in [("host-group-icon", "host-aside-group-trigger"), ("host-tags-icon", "host-aside-tags-combo")] {
            let field = bounds(field);
            assert_eq!(field.left() - bounds(icon).right(), px(8.));
            assert_eq!(field.right(), bar.right());
            assert_eq!(field.size.height, px(40.));
        }
        macro_rules! row {
            ($name:literal, $id:literal, $width:literal) => {{
                let label = bounds(concat!("host-setting-label-", $name));
                let hint = bounds(concat!("host-setting-hint-", $name));
                let control = bounds($id);
                assert!(label.left() >= bar.left() && label.size.width > px(0.), "{} {panel}: {label:?}", $name);
                assert_eq!(label.size.height, px(20.));
                assert!(label.right() + px(8.) <= hint.left());
                assert!(hint.right() + px(12.) <= control.left());
                assert_eq!(control.size.width, px($width));
                assert!(control.right() <= bar.right());
                assert!((label.center().y - control.center().y).abs() <= px(1.));
                label.size.width
            }};
        }
        let widths = [
            row!("登录方式", "host-aside-login-method", 128.),
            row!("优先交互式认证", "host-aside-prefer-interactive", 44.),
            row!("为此主机单独配置", "host-keepalive-override", 44.),
            row!("TCP 连接超时（秒）", "host-aside.connect_timeout", 80.),
            row!("认证超时（秒）", "host-aside.auth_timeout", 80.),
        ];
        assert_eq!(*wide.get_or_insert(widths), widths, "{viewport}/{panel}");
    }
    app.quit();
}

fn check_help(
    language: &str,
    (label, popup): (&'static str, &'static str),
    (second, second_popup): (&'static str, &'static str),
    (notes_id, notes_popup): (&'static str, &'static str),
) {
    let profile = profile_for(language);
    let (app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx));
    });
    frame(&mut ui);
    assert!(ui.update(|w, _| w.is_window_active()));
    scroll_click(&mut ui, label);
    assert!(ui.debug_bounds(popup).is_none());
    let trigger = ui.debug_bounds(label).unwrap();
    assert_eq!(trigger.size, size(px(20.), px(20.)));
    ui.simulate_mouse_move(
        trigger.center() + point(px(24.), px(0.)),
        None,
        Default::default(),
    );
    ui.simulate_mouse_move(trigger.center(), None, Default::default());
    frame(&mut ui);
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(299));
    frame(&mut ui);
    assert!(ui.debug_bounds(popup).is_none());
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(1));
    frame(&mut ui);
    let tooltip = ui
        .debug_bounds(popup)
        .expect("hover opens the login-method help");
    assert!(tooltip.right() < trigger.left());
    assert!((tooltip.center().y - trigger.center().y).abs() <= px(1.));
    assert!(tooltip.size.width <= px(260.));
    ui.simulate_mouse_move(tooltip.center(), None, Default::default());
    frame(&mut ui);
    assert!(
        ui.debug_bounds(popup).is_some(),
        "the pointer can enter the tooltip to read it"
    );
    let second_bounds = ui.debug_bounds(second).unwrap();
    ui.simulate_mouse_move(second_bounds.center(), None, Default::default());
    frame(&mut ui);
    assert!(ui.debug_bounds(popup).is_none());
    let hint = ui.debug_bounds(second_popup).expect("neighbor uses the open tooltip delay");
    if language == "zh-CN" {
        assert!(hint.size.height > px(40.), "the MFA explanation needs multiple lines");
        assert!(hint.right() <= ui.debug_bounds("host-aside-login-method").unwrap().left());
    }
    ui.simulate_mouse_move(trigger.center(), None, Default::default());
    frame(&mut ui);
    assert!(ui.debug_bounds(popup).is_some());
    assert!(ui.debug_bounds(second_popup).is_none());
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds(popup).is_none());
    assert!(ui.debug_bounds("host-aside-login-method").is_some());
    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    ui.simulate_keystrokes("shift-tab");
    frame(&mut ui);
    assert!(
        ui.debug_bounds(popup).is_some(),
        "Tab navigation shows the hint immediately"
    );
    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    assert!(
        ui.debug_bounds(popup).is_none(),
        "moving focus dismisses the hint"
    );

    scroll_click(&mut ui, notes_id);
    let notes = ui.debug_bounds(notes_id).unwrap();
    ui.simulate_mouse_move(
        notes.center() + point(px(30.), px(0.)),
        None,
        Default::default(),
    );
    ui.simulate_mouse_move(notes.center(), None, Default::default());
    frame(&mut ui);
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(300));
    frame(&mut ui);
    assert!(
        ui.debug_bounds(notes_popup).is_some(),
        "section headings use the same interaction"
    );
    ui.simulate_event(ScrollEvent {
        position: notes.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
        ..Default::default()
    });
    frame(&mut ui);
    assert!(
        ui.debug_bounds(notes_popup).is_none(),
        "scrolling its section closes the help"
    );
    let (keepalive, description) = if language == "zh-CN" {
        hint!("为此主机单独配置")
    } else {
        hint!("Override global keepalive")
    };
    scroll_click(&mut ui, keepalive);
    let trigger = ui.debug_bounds(keepalive).unwrap().center();
    ui.simulate_mouse_move(trigger + point(px(30.), px(0.)), None, Default::default());
    ui.simulate_mouse_move(trigger, None, Default::default());
    frame(&mut ui);
    ui.cx.background_executor.advance_clock(Duration::from_millis(300));
    frame(&mut ui);
    let bubble = ui.debug_bounds(description).unwrap();
    assert!(bubble.size.width <= px(260.) && bubble.size.height > px(60.), "{bubble:?}");
    app.quit();
}
