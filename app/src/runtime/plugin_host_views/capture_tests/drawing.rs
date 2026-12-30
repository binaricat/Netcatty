//! Exercise a measured surface with native input, no synthetic plugin events.
use super::context_menu::send;
use super::*;
use gpui_kit::{point, MouseMoveEvent, ScrollDelta, ScrollEvent};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    width: u32,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let wait = |app: &mut HeadlessAppContext, label: &str| {
        settle(app, window, view, "textPrefix", label);
    };
    wait(app, "Ready 1x");
    snapshot(app, "home");
    let center = point(px(width as f32 / 2.), px(106.));
    let outside = point(center.x, px(360.));
    let move_to = |app: &mut HeadlessAppContext, position| {
        send(
            app,
            window,
            MouseMoveEvent {
                position,
                ..Default::default()
            },
        );
    };
    let wheel = |app: &mut HeadlessAppContext, dy| {
        send(
            app,
            window,
            ScrollEvent {
                position: center,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            },
        );
    };
    move_to(app, center);
    wait(app, "Hover 1x");
    snapshot(app, "hover");
    move_to(app, outside);
    wait(app, "Ready 1x");
    move_to(app, center);
    wait(app, "Hover 1x");
    wheel(app, 48.);
    wait(app, "Ready 2x");
    snapshot(app, "zoom");
    wheel(app, -48.);
    wait(app, "Ready 1x");
    snapshot(app, "reset");
}
