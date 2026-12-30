//! Replay the Electron grip coordinates against the real Monitor package.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point};

fn description(tree: &SemanticView, ids: &[Arc<str>]) -> Option<String> {
    ids.iter().find_map(|id| {
        let node = tree.node(id)?;
        if node.kind == "Textarea" {
            Some(id.to_string())
        } else {
            description(tree, &node.children)
        }
    })
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    width: u32,
    locale: &str,
    button: &str,
    dialog: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let x = width as f32 / 2.;
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    app.run_until_parked();
    let generation = app.update(|cx| mount(view, cx));
    let left = MouseButton::Left;
    let mut height = 58.;
    snapshot(app, "01-default");
    for (stage, dx, dy, steps) in [
        ("02-taller", 0., 80., 4),
        ("03-horizontal", 45., 0., 3),
        ("04-diagonal", -60., -36., 3),
        ("05-minimum", 0., -180., 3),
        ("06-clamped", 0., -48., 2),
        ("07-restored", 0., 40., 4),
    ] {
        if stage == "04-diagonal" {
            press(app, window, left, x, 304.);
            settle(app, window, view, "text", dialog);
        } else if stage == "05-minimum" {
            press(app, window, left, x, 414.);
            let id = app.update(|cx| {
                let tree = semantic_state(view, cx).unwrap();
                description(&tree, tree.roots()).unwrap()
            });
            app.update(|cx| {
                send_semantic(
                    view,
                    &generation,
                    json!({"type":"input","nodeId":id,"value":"Sample"}),
                    cx,
                )
            })
            .unwrap();
            settle(app, window, view, "value", "Sample");
        }
        let start = point(px(x + 208.), px(438. + (height - 58.) / 2.));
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
                button: left,
                click_count: 1,
                ..Default::default()
            },
        );
        app.update_window(window, |_, w, _| {
            assert!(w.captured_hitbox().is_some(), "{stage} @ {start:?}")
        })
        .unwrap();
        let mut position = start;
        for i in 1..=steps {
            let fraction = i as f32 / steps as f32;
            position = start + point(px(dx * fraction), px(dy * fraction));
            send(
                app,
                window,
                MouseMoveEvent {
                    position,
                    pressed_button: Some(left),
                    ..Default::default()
                },
            );
        }
        send(
            app,
            window,
            MouseUpEvent {
                position,
                button: left,
                click_count: 1,
                ..Default::default()
            },
        );
        app.update_window(window, |_, w, _| assert!(w.captured_hitbox().is_none()))
            .unwrap();
        settle(app, window, view, "text", dialog);
        height = (height + dy).max(16.);
        snapshot(app, stage);
    }
    for (target, check) in [
        (if locale == "en" { "Cancel" } else { "取消" }, button),
        (button, dialog),
    ] {
        let id = settle(app, window, view, "title", target);
        app.update(|cx| send_semantic(view, &generation, json!({"type":"click","nodeId":id}), cx))
            .unwrap();
        settle(
            app,
            window,
            view,
            if check == dialog { "text" } else { "title" },
            check,
        );
    }
    snapshot(app, "08-reopened");
}
