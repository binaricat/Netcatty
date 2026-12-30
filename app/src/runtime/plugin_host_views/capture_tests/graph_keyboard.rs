//! Exercise the V1 canvas through the native keyboard and pointer handlers.
//! Keep the action log in the fixture, outside the unchanged graph component.
mod blur;
mod overlap;
use super::context_menu::{press, send};
use super::*;
use gpui_kit::{point, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseMoveEvent};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    send(
        app,
        window,
        MouseMoveEvent {
            position: point(px(4.), px(140.)),
            ..Default::default()
        },
    );
    if std::env::var("NETCATTY_GRAPH_BLUR").as_deref() == Ok("1") {
        blur::replay(app, window, view, snapshot);
        return;
    }
    let mut trace = String::from("sA");
    let mut step = |app: &mut HeadlessAppContext, name: &'static str, action: &str, stage: &str| {
        if name == "overlap" {
            // A (earlier sibling) and B now share this point. Selection must
            // move A above B for both painting and pointer hit testing.
            press(app, window, MouseButton::Left, 409., 211.);
        } else {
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
        }
        if !action.is_empty() {
            trace.push(' ');
            trace.push_str(action);
        }
        eprintln!("graph {name}: expect {trace}");
        settle(app, window, view, "text", &trace);
        if !stage.is_empty() {
            snapshot(app, stage);
        }
    };
    step(app, "shift-enter", "eA", "");
    step(app, "right", "sA", "step");
    step(app, "shift-right", "sA", "stride");
    step(app, "shift-right", "sA", "");
    step(app, "shift-down", "sA", "");
    step(app, "shift-down", "sA", "overlap");
    step(app, "overlap", "sA", "");
    if std::env::var("NETCATTY_GRAPH_OVERLAP").as_deref() == Ok("1") {
        overlap::replay(app, window, view, snapshot, trace);
        return;
    }
    // A's higher paint order must not reorder A -> B -> C in tab traversal.
    step(app, "tab", "", "");
    step(app, "shift-enter", "eB", "");
    step(app, "down", "sB", "next");
    step(app, "shift-tab", "", "");
    step(app, "shift-enter", "eA", "");
    step(app, "left", "sA", "");
    step(app, "up", "sA", "back");
    pan_and_expand(app, window, view, snapshot, trace);
}

// Release at a different coordinate from the last move. The graph already
// has a fractional zoom and a selected node. Pan must not move just the
// selected node, multiply by the zoom, or activate the background.
fn pan_and_expand(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
    mut trace: String,
) {
    use gpui_kit::{MouseDownEvent, MouseUpEvent};
    let move_to = |app: &mut HeadlessAppContext, x: f32, y: f32, drag| {
        send(
            app,
            window,
            MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button: if drag { Some(MouseButton::Left) } else { None },
                ..Default::default()
            },
        );
    };
    let down = |app: &mut HeadlessAppContext, x: f32, y: f32, click_count| {
        move_to(app, x, y, false);
        send(
            app,
            window,
            MouseDownEvent {
                position: point(px(x), px(y)),
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            },
        );
    };
    let up = |app: &mut HeadlessAppContext, x: f32, y: f32, click_count| {
        send(
            app,
            window,
            MouseUpEvent {
                position: point(px(x), px(y)),
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            },
        );
        assert!(app
            .update_window(window, |_, w, _| w.captured_hitbox().is_none())
            .unwrap());
    };
    down(app, 230., 120., 1);
    assert!(app
        .update_window(window, |_, w, _| w.captured_hitbox().is_some())
        .unwrap());
    move_to(app, 260., 150., true);
    up(app, 285., 148., 1);
    move_to(app, 4., 140., false);
    settle(app, window, view, "text", &trace);
    snapshot(app, "pan");

    // C was at (229,265). Verify both the new hit region and the order
    // of selection and expansion from the original callbacks.
    for count in [1, 2] {
        down(app, 284., 293., count);
        up(app, 284., 293., count);
        trace.push_str(if count == 1 { " sC" } else { " sC eC" });
        settle(app, window, view, "text", "LINK");
        let actual = app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let id = find(&tree, tree.roots(), "textPrefix", "sA eA").expect("action trace");
            tree.node(&id).unwrap().text.to_string()
        });
        assert_eq!(actual, trace, "expanded C after pan: press {count}");
    }
    move_to(app, 4., 140., false);
    settle(app, window, view, "text", &trace);
    snapshot(app, "expand");

    // Simulate cancellation through GPUI's native Escape path (the browser
    // reference uses touchCancel), then deliver a late mouseup. This must not
    // deselect C or leak the previous press into the next gesture.
    let captured = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, _| w.captured_hitbox().is_some())
            .unwrap()
    };
    down(app, 330., 140., 1);
    assert!(captured(app));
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
    assert!(!captured(app));
    up(app, 330., 140., 1);
    settle(app, window, view, "text", &trace);

    // A transient middle-button release is not the end of a left-button pan.
    down(app, 330., 140., 1);
    move_to(app, 315., 154., true);
    let position = point(px(315.), px(154.));
    send(
        app,
        window,
        MouseDownEvent {
            button: MouseButton::Middle,
            position,
            click_count: 1,
            ..Default::default()
        },
    );
    send(
        app,
        window,
        MouseUpEvent {
            button: MouseButton::Middle,
            position,
            click_count: 1,
            ..Default::default()
        },
    );
    assert!(captured(app), "middle release interrupted left drag");
    move_to(app, 294., 156., true);
    up(app, 294., 156., 1);
    move_to(app, 4., 140., false);
    settle(app, window, view, "text", &trace);
    snapshot(app, "resume");
}
