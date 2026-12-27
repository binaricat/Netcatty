//! A is selected and paints over B. Test their shared centre, the rounded
//! corner revealing B, and a drag that starts over both after zoom.
use super::*;
use gpui_kit::{MouseDownEvent, MouseUpEvent, ScrollDelta, ScrollEvent};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
    mut trace: String,
) {
    let check = |app: &mut HeadlessAppContext, trace: &str| {
        settle(app, window, view, "text", "104%");
        let actual = app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let id = find(&tree, tree.roots(), "textPrefix", "sA eA").expect("action trace");
            tree.node(&id).unwrap().text.to_string()
        });
        assert_eq!(actual, trace);
    };
    let captured = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, _| w.captured_hitbox().is_some())
            .unwrap()
    };
    send(
        app,
        window,
        ScrollEvent {
            position: point(px(320.), px(184.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(1.2_f32.ln() / 0.0016))),
            ..Default::default()
        },
    );
    settle(app, window, view, "text", "104%");
    snapshot(app, "stack-zoom");
    for (x, y, expected) in [
        (426., 215., " sA"),
        (438., 225., " sB"),
        (426., 215., " sB"),
    ] {
        press(app, window, MouseButton::Left, x, y);
        trace.push_str(expected);
        eprintln!("graph overlap ({x},{y}) expect{expected}");
        check(app, &trace);
        assert!(!captured(app));
        if x == 438. {
            let keystroke = Keystroke::parse("shift-enter").unwrap();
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
            trace.push_str(" eB");
            check(app, &trace);
        }
    }
    snapshot(app, "stack-select");
    send(
        app,
        window,
        MouseDownEvent {
            position: point(px(426.), px(215.)),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        },
    );
    assert!(captured(app));
    let position = point(px(526.), px(135.));
    send(
        app,
        window,
        MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        },
    );
    settle(app, window, view, "text", &trace);
    let (x, y) = blur::disc(app, window, 529, 140, 20).expect("zoomed B dragged away from A");
    assert!((x - 529.).hypot(y - 140.) < 3., "dragged centre ({x},{y})");
    snapshot(app, "stack-drag");
    send(
        app,
        window,
        MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        },
    );
    assert!(!captured(app));
    check(app, &trace);
    let (x, y) = blur::disc(app, window, 529, 140, 54).expect("B remains visible");
    press(app, window, MouseButton::Left, x, y);
    trace.push_str(" sB");
    check(app, &trace);
    assert!(!captured(app));
    snapshot(app, "stack-release");
    eprintln!("graph overlap {trace}, capture released");
}
