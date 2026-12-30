//! Right-click the original offline sample through actual platform events.
//! Never select a menu command: the test only opens and dismisses the menu.
use super::*;
use gpui_kit::{
    point, InputEvent, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent,
};

pub(super) fn send(app: &mut HeadlessAppContext, window: AnyWindowHandle, e: impl InputEvent) {
    app.update_window(window, |_, w, cx| {
        w.dispatch_event(e.to_platform_input(), cx)
    })
    .unwrap();
    app.run_until_parked();
}

pub(super) fn press(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    button: MouseButton,
    x: f32,
    y: f32,
) {
    let position = point(px(x), px(y));
    send(
        app,
        window,
        MouseMoveEvent {
            position,
            ..Default::default()
        },
    );
    send(
        app,
        window,
        MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    send(
        app,
        window,
        MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let label = if locale == "en" {
        "Open Data"
    } else {
        "查看数据"
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    app.run_until_parked();
    for (open, closed) in [("customers", "outside"), ("reopened", "escape")] {
        press(app, window, MouseButton::Right, 125., 243.);
        settle(app, window, view, "title", label);
        let previous = app.update(|cx| Arc::downgrade(&semantic_state(view, cx).unwrap()));
        snapshot(app, open);
        if closed == "outside" {
            press(app, window, MouseButton::Left, 40., 490.);
        } else {
            let keystroke = Keystroke::parse("escape").unwrap();
            send(
                app,
                window,
                KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                },
            );
            send(app, window, KeyUpEvent { keystroke });
        }
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            settle(app, window, view, "text", "customers");
            if previous.upgrade().is_none()
                && app.update(|cx| {
                    let tree = semantic_state(view, cx).unwrap();
                    find(&tree, tree.roots(), "title", label).is_none()
                })
            {
                break;
            }
            assert!(Instant::now() < end, "menu still retained after {closed}");
        }
        snapshot(app, closed);
    }
}
