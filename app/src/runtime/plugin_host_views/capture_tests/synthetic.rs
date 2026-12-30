//! Open the stock six-node example from the welcome screen.
use super::*;
use gpui_kit::{test::TestQueryExt, Role};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    let (launch, label) = if locale == "en" {
        ("Open Synthetic Graph", "Synthetic Fixture")
    } else {
        ("打开示例图谱（模拟）", "模拟数据")
    };
    let card = settle(app, window, view, "title", launch);
    app.update(|cx| {
        send_semantic(
            view,
            &mount(view, cx),
            json!({"type":"click","nodeId":card}),
            cx,
        )
    })
    .unwrap();
    settle(app, window, view, "text", label);
    use context_menu::send;
    use gpui_kit::{
        point, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent,
    };
    let positions = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, _| {
            let nodes = w.find_all_by_role(Role::Button);
            let mut centers = std::collections::BTreeMap::new();
            for n in nodes {
                if let Some((name, _)) = n.label().and_then(|l| l.split_once(" (:")) {
                    centers.insert(name.to_string(), n.bounds().center());
                }
            }
            assert_eq!(centers.len(), 6);
            centers
        })
        .unwrap()
    };
    let zoom = |app: &mut HeadlessAppContext| {
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let mut ids = tree.roots().to_vec();
            while let Some(id) = ids.pop() {
                let node = tree.node(&id).unwrap();
                if let Some(n) = node
                    .text
                    .strip_suffix('%')
                    .and_then(|s| s.parse::<f32>().ok())
                {
                    return n;
                }
                ids.extend_from_slice(&node.children);
            }
            panic!("missing zoom");
        })
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    app.run_until_parked();
    let before = positions(app);
    let start = before["Alice Chen"];
    let initial = zoom(app);
    eprintln!("initial {initial}% {before:?}");
    // The original V1 remote document starts with the authored viewport.
    assert_eq!(initial, 100.);
    snapshot(app, "fixture");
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
    // Keep the V1 drag displacement in graph coordinates at the current zoom.
    let position = |x, y| start + point(px(x * initial / 100.), px(y * initial / 100.));
    send(
        app,
        window,
        MouseMoveEvent {
            position: position(120., 70.),
            pressed_button: Some(button),
            ..Default::default()
        },
    );
    let pump = |app: &mut HeadlessAppContext| {
        app.run_until_parked();
        app.update_window(window, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(15));
    };
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        pump(app);
        if positions(app)["Alice Chen"].x > start.x + px(0.9 * initial) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "drag failed {:?}",
            positions(app)
        );
    }
    send(
        app,
        window,
        MouseUpEvent {
            position: position(150., 95.),
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    assert!(app
        .update_window(window, |_, w, _| w.captured_hitbox().is_none())
        .unwrap());
    let mut last = positions(app);
    let mut quiet = 0;
    let deadline = Instant::now() + Duration::from_secs(12);
    while quiet < 10 {
        pump(app);
        let next = positions(app);
        if next == last {
            quiet += 1;
        } else {
            quiet = 0;
        }
        last = next;
        assert!(Instant::now() < deadline, "graph did not settle");
    }
    eprintln!("after drag {last:?}");
    assert_ne!(last["Bob Patel"], before["Bob Patel"]);
    assert!(last["Alice Chen"].x > start.x + px(initial * 0.3));
    send(
        app,
        window,
        ScrollEvent {
            position: start,
            delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
            ..Default::default()
        },
    );
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        pump(app);
        if zoom(app) > initial {
            break;
        }
        assert!(Instant::now() < deadline, "no zoom");
    }
    settle(app, window, view, "text", label);
    eprintln!("wheel {initial}% -> {}%", zoom(app));
    assert_eq!(zoom(app), 121.);
    snapshot(app, "synthetic");

    // In the narrow viewport the other end of an edge is out of view.
    // Pan from a clear part of the stage, then open that node using its
    // actual rendered coordinates. A ref alone cannot prove it is clickable.
    let stage = app
        .update_window(window, |_, w, _| {
            let stage = w.find_by_label(if locale == "en" {
                "Graph result canvas"
            } else {
                "图查询结果画布"
            });
            stage.bounds()
        })
        .unwrap();
    let zoomed = positions(app);
    let target = zoomed["Bob Patel"];
    let delta = stage.center() - target;
    let origin = point(stage.right() - px(40.), stage.center().y);
    eprintln!("pan stage={stage:?}, origin={origin:?}, target={target:?}, delta={delta:?}");
    send(
        app,
        window,
        MouseMoveEvent {
            position: origin,
            ..Default::default()
        },
    );
    send(
        app,
        window,
        MouseDownEvent {
            position: origin,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    send(
        app,
        window,
        MouseMoveEvent {
            position: origin + delta,
            pressed_button: Some(button),
            ..Default::default()
        },
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        pump(app);
        let at = positions(app)["Bob Patel"];
        if (at.x - stage.center().x).abs() < px(3.) && (at.y - stage.center().y).abs() < px(3.) {
            break;
        }
        assert!(Instant::now() < deadline, "pan failed: {at:?}");
    }
    send(
        app,
        window,
        MouseUpEvent {
            position: origin + delta,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    settle(app, window, view, "text", label);
    assert!(app
        .update_window(window, |_, w, _| w.captured_hitbox().is_none())
        .unwrap());
    let panned = positions(app);
    for (name, initial) in zoomed {
        let offset = panned[&name] - initial - delta;
        assert!(
            offset.x.abs() < px(3.) && offset.y.abs() < px(3.),
            "pan displaced {name}"
        );
    }
    snapshot(app, "panned");
    let bob = panned["Bob Patel"];
    assert!(stage.contains(&bob));
    context_menu::press(app, window, button, bob.x.into(), bob.y.into());
    let record = "{\n  \"name\": \"Bob Patel\",\n  \"role\": \"Staff Engineer\",\n  \"team\": \"Platform\"\n}";
    settle(app, window, view, "text", record);
    snapshot(app, "inspector");
    let close = app
        .update_window(window, |_, w, _| {
            w.find_by_label(if locale == "en" { "Close" } else { "关闭" })
                .bounds()
                .center()
        })
        .unwrap();
    context_menu::press(app, window, button, close.x.into(), close.y.into());
    wait_for_absence(app, window, view, record);
    eprintln!("pan: all 6 nodes, selected Bob Patel, verified properties and closed inspector");
}

fn wait_for_absence(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    record: &str,
) {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        app.run_until_parked();
        app.update_window(window, |_, w, cx| w.render_frame(cx))
            .unwrap();
        if app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            find(&tree, tree.roots(), "text", record).is_none()
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "inspector still open");
        std::thread::sleep(Duration::from_millis(15));
    }
}
