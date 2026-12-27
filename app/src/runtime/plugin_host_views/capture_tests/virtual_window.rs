//! Ordinary list and calendar, using only real mouse, scroll and keyboard events.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    point, EntityInputHandler, Focusable, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton,
    ScrollDelta, ScrollEvent,
};
use std::{cell::RefCell, rc::Rc};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let ready = |app: &mut HeadlessAppContext, text: &str| {
        settle(app, window, view, "text", text);
    };
    let absent = |app: &mut HeadlessAppContext, text: &str| {
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            assert!(
                find(&tree, tree.roots(), "text", text).is_none(),
                "offscreen {text}"
            );
        });
    };
    let wheel = |app: &mut HeadlessAppContext, y: f32, dx: f32, dy: f32| {
        send(
            app,
            window,
            ScrollEvent {
                position: point(px(50.), px(y)),
                delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                ..Default::default()
            },
        );
    };
    let key = |app: &mut HeadlessAppContext, name: &'static str| {
        let keystroke = Keystroke::parse(name).unwrap();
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
    };

    ready(app, "Book 0");
    ready(app, "R0 C0");
    absent(app, "Book 99999");
    absent(app, "R199 C999");
    wheel(app, 90., 0., -2400.);
    ready(app, "Book 100");
    absent(app, "Book 0");
    press(app, window, MouseButton::Left, 50., 36.);
    ready(app, "Selected book 101");
    key(app, "end");
    ready(app, "Book 99999");
    absent(app, "Book 100");
    snapshot(app, "list-end");
    wheel(app, 90., 0., 240.);
    ready(app, "Book 99980");
    absent(app, "Book 99999");
    wheel(app, 330., -1920., 0.);
    ready(app, "R0 C20");
    wheel(app, 330., 0., -720.);
    ready(app, "R30 C20");
    absent(app, "R0 C0");
    press(app, window, MouseButton::Left, 150., 300.);
    ready(app, "Selected R32 C21");
    press(app, window, MouseButton::Right, 150., 300.);
    ready(app, "Menu R32 C21");
    snapshot(app, "calendar-scroll");
    key(app, "end");
    ready(app, "R199 C999");
    absent(app, "R30 C20");
    press(app, window, MouseButton::Left, 548., 468.);
    ready(app, "Selected R199 C999");
    snapshot(app, "calendar-end");

    // The catalogue uses the same general-purpose windows with sticky labels.
    ready(app, "Atlas 0");
    absent(app, "Atlas 99");
    press(app, window, MouseButton::Left, 225., 555.);
    ready(app, "↑");
    ready(app, "Sort Title asc");
    let earlier = app.update(|cx| Arc::downgrade(&semantic_state(view, cx).unwrap()));
    // Use the same 500ms double-click guard as the Electron widget.
    std::thread::sleep(Duration::from_millis(510));
    key(app, "tab");
    key(app, "space");
    ready(app, "Sort Loaned asc");
    assert!(
        earlier.upgrade().is_none(),
        "old sorted grid still retained"
    );
    std::thread::sleep(Duration::from_millis(510));
    key(app, "enter");
    ready(app, "Sort Loaned desc");
    snapshot(app, "catalogue-key-sort");
    // At 370px the keyboard has scrolled Loaned into x=255..355.
    // A second translation on just the clipped heading would put
    // Note here while the body still showed the Loaned column.
    std::thread::sleep(Duration::from_millis(510));
    press(app, window, MouseButton::Left, 300., 555.);
    ready(app, "Sort Loaned asc");
    std::thread::sleep(Duration::from_millis(510));
    key(app, "shift-tab");
    key(app, "enter");
    ready(app, "Sort Title asc");
    press(app, window, MouseButton::Left, 225., 588.);
    ready(app, "Picked Atlas 0");
    let inputs = Rc::new(RefCell::new(Vec::new()));
    let observe = app.update(|cx| {
        let inputs = inputs.clone();
        cx.observe_new::<InputState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
    });
    key(app, "enter");
    settle(app, window, view, "value", "Atlas 0");
    app.update_window(window, |_, w, cx| {
        let input = inputs
            .borrow()
            .iter()
            .find_map(|e| e.upgrade())
            .expect("editor");
        assert!(input.read(cx).focus_handle(cx).is_focused(w));
        input.update(cx, |s, cx| {
            let len = s.value().encode_utf16().count();
            s.replace_text_in_range(Some(0..len), "Revised", w, cx);
        });
    })
    .unwrap();
    settle(app, window, view, "value", "Revised");
    snapshot(app, "catalogue-edit");
    key(app, "enter");
    ready(app, "Revised");
    key(app, "cmd-c");
    ready(app, "Copied Revised");
    key(app, "enter");
    settle(app, window, view, "value", "Revised");
    key(app, "tab");
    settle(app, window, view, "value", "true");
    key(app, "shift-tab");
    settle(app, window, view, "value", "Revised");
    key(app, "escape");
    ready(app, "Revised");
    drop(observe);
    assert!(
        inputs.borrow().iter().all(|e| e.upgrade().is_none()),
        "stale editor"
    );
    press(app, window, MouseButton::Right, 225., 588.);
    ready(app, "Context 0 Title");
    let scroll = |app: &mut HeadlessAppContext, dx: f32, dy: f32| {
        send(
            app,
            window,
            ScrollEvent {
                position: point(px(200.), px(620.)),
                delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                ..Default::default()
            },
        );
    };
    scroll(app, -258., 0.);
    ready(app, "Edition 0");
    scroll(app, 0., -900.);
    ready(app, "Edition 30");
    absent(app, "Revised");
    press(app, window, MouseButton::Left, 475., 588.);
    ready(app, "Picked Edition 30");
    snapshot(app, "catalogue-scroll");
    scroll(app, 0., -3600.);
    ready(app, "Edition 99");
    // The last row ends immediately above the horizontal track. Target
    // the center of its checkbox, which is smaller than the row itself.
    let last_row_y = 540. + 200. - 15. - 30. / 2.;
    press(app, window, MouseButton::Left, 475., last_row_y);
    ready(app, "Picked Edition 99");
    key(app, "up");
    key(app, "enter");
    settle(app, window, view, "value", "Edition 98");
    key(app, "escape");
    ready(app, "Edition 98");
    press(app, window, MouseButton::Left, 15., last_row_y);
    let check_last_row = |app: &mut HeadlessAppContext, checked: bool| {
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let id = find(&tree, tree.roots(), "tooltip", "Select row 100").unwrap();
            let node = tree.node(&id).unwrap();
            assert_eq!(node.kind, "Checkbox");
            assert_eq!(node.props["checked"], checked);
        });
    };
    ready(app, "Selected rows 99");
    check_last_row(app, true);
    snapshot(app, "catalogue-end");
    let space = Keystroke::parse("space").unwrap();
    for is_held in [false, true, true] {
        send(
            app,
            window,
            KeyDownEvent {
                keystroke: space.clone(),
                is_held,
                prefer_character_input: false,
            },
        );
        ready(app, "Selected rows 99");
        check_last_row(app, true);
    }
    send(app, window, KeyUpEvent { keystroke: space });
    ready(app, "Selected rows none");
    check_last_row(app, false);
    press(app, window, MouseButton::Left, 475., last_row_y);
    ready(app, "Picked Edition 99");
    key(app, "cmd-c");
    ready(app, "Copied Edition 99");

    // Walk the header backwards into the overscan column. Bringing it
    // into view must not return the table to its first row.
    press(app, window, MouseButton::Left, 415., 555.);
    ready(app, "Sort Edition asc");
    let sorted = Instant::now();
    for _ in 0..4 {
        key(app, "shift-tab");
        ready(app, "Edition 99");
    }
    std::thread::sleep(Duration::from_millis(510).saturating_sub(sorted.elapsed()));
    key(app, "enter");
    ready(app, "Sort Ref asc");
    ready(app, "Atlas 99");
    snapshot(app, "catalogue-reveal");

    // Drag Title's right edge into Loaned. A click in the newly gained
    // area now belongs to Title, but the drag itself must not sort.
    use gpui_kit::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    let start = point(px(350.), px(555.));
    let end = point(px(420.), px(555.));
    let button = MouseButton::Left;
    send(
        app,
        window,
        MouseMoveEvent {
            position: start,
            ..Default::default()
        },
    );
    send(
        app,
        window,
        MouseDownEvent {
            position: start,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    app.update_window(window, |_, w, _| assert!(w.captured_hitbox().is_some()))
        .unwrap();
    send(
        app,
        window,
        MouseMoveEvent {
            position: end,
            pressed_button: Some(button),
            ..Default::default()
        },
    );
    send(
        app,
        window,
        MouseUpEvent {
            position: end,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    app.update_window(window, |_, w, _| assert!(w.captured_hitbox().is_none()))
        .unwrap();
    ready(app, "Sort Ref asc");
    snapshot(app, "catalogue-resize");
    std::thread::sleep(Duration::from_millis(510));
    press(app, window, button, 385., 555.);
    ready(app, "Sort Title asc");
}
