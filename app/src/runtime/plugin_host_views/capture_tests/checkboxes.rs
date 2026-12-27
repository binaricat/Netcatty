//! Original English and Chinese fixtures. Hit actual checkboxes and their labels
//! at positions from the Electron baseline. No synthetic change events.
use super::*;
use gpui_kit::{point, MouseButton, MouseMoveEvent, WeakFocusHandle};

#[::core::prelude::v1::test]
#[ignore = "requires Database and offline Monitor Fleet fixtures, one package per run"]
fn original_checkbox_flow() {
    capture_scenario(false, true);
}

fn states(tree: &SemanticView, ids: &[Arc<str>], result: &mut Vec<bool>) {
    for id in ids {
        let n = tree.node(id).unwrap();
        if n.kind == "Checkbox" {
            result.push(n.props["checked"].as_bool().expect("controlled checkbox"));
        }
        states(tree, &n.children, result);
    }
}

pub(super) fn expect(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    ready: &str,
    expected: &[bool],
) {
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        settle(app, window, view, "title", ready);
        let actual = app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let mut result = vec![];
            states(&tree, tree.roots(), &mut result);
            result
        });
        if actual == expected {
            eprintln!("{ready}: {actual:?}");
            return;
        }
        assert!(
            Instant::now() < until,
            "{ready}: expected {expected:?}, got {actual:?}"
        );
    }
}

pub(super) fn activate(app: &mut HeadlessAppContext, window: AnyWindowHandle) {
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    app.run_until_parked();
}

pub(super) fn click(app: &mut HeadlessAppContext, window: AnyWindowHandle, x: f32, y: f32) {
    context_menu::press(app, window, MouseButton::Left, x, y);
    context_menu::send(
        app,
        window,
        MouseMoveEvent {
            position: point(px(450.), px(350.)),
            ..Default::default()
        },
    );
}

// The first box received a real click. Move off it and back with native
// Tab traversal, then confirm Space toggles on release, never on repeat.
fn keyboard(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    ready: &str,
    expected: &[bool],
) {
    use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};
    let focus = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, cx| w.focused(cx).map(|f| f.downgrade()))
            .unwrap()
            .expect("checkbox or next control must retain keyboard focus")
    };
    let key = |app: &mut HeadlessAppContext, name: &'static str, held: Option<bool>| {
        let keystroke = Keystroke::parse(name).unwrap();
        if let Some(is_held) = held {
            context_menu::send(
                app,
                window,
                KeyDownEvent {
                    keystroke,
                    is_held,
                    prefer_character_input: false,
                },
            );
        } else {
            context_menu::send(app, window, KeyUpEvent { keystroke });
        }
    };
    let first = focus(app);
    for name in ["tab", "shift-tab"] {
        key(app, name, Some(false));
        key(app, name, None);
        expect(app, window, view, ready, expected);
        assert_eq!(focus(app) == first, name == "shift-tab", "{name} traversal");
    }
    let mut current = expected.to_vec();
    for _ in 0..2 {
        for held in [false, true] {
            key(app, "space", Some(held));
            expect(app, window, view, ready, &current);
        }
        key(app, "space", None);
        current[0] = !current[0];
        expect(app, window, view, ready, &current);
    }
}

pub(super) fn released(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    previous: &WeakFocusHandle,
) {
    for _ in 0..3 {
        app.run_until_parked();
        app.update_window(window, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
            assert!(w.captured_hitbox().is_none());
        })
        .unwrap();
    }
    assert!(
        previous.upgrade().is_none(),
        "closed checkbox retained focus handle"
    );
    eprintln!("closed checkbox focus and pointer released");
}

pub(super) fn database(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    width: u32,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    activate(app, window);
    let (launch, picker, group, ready) = if locale == "en" {
        (
            "New Connection",
            "Select Database Engine",
            "Graph & AI",
            "Test Connection",
        )
    } else {
        ("新建连接", "选择数据库引擎", "图数据库与向量", "测试连接")
    };
    let button = |app: &mut HeadlessAppContext, name: &str| {
        let id = settle(app, window, view, "title", name);
        app.update(|cx| {
            send_semantic(
                view,
                &mount(view, cx),
                json!({"type":"click","nodeId":id}),
                cx,
            )
        })
        .expect("form navigation");
    };
    for opened in ["unchecked", "discarded"] {
        if opened == "discarded" {
            button(app, launch);
            settle(app, window, view, "text", picker);
        }
        button(app, group);
        button(app, "Neo4j");
        settle(app, window, view, "value", "7687");
        expect(app, window, view, ready, &[false, false]);
        snapshot(app, opened);
        let mut prior = None;
        if opened == "unchecked" {
            let center = width as f32 - 344.;
            for (x, checked, stage) in [
                (center, true, "checked"),
                (center + 64., false, "label-off"),
                (center + 64., true, "label-on"),
            ] {
                click(app, window, x, 433.);
                expect(app, window, view, ready, &[checked, false]);
                snapshot(app, stage);
                if stage == "checked" {
                    keyboard(app, window, view, ready, &[true, false]);
                    snapshot(app, "keyboard");
                }
                let focus = app
                    .update_window(window, |_, w, cx| w.focused(cx).map(|f| f.downgrade()))
                    .unwrap()
                    .expect("label click must leave the checkbox focused");
                if let Some(first) = prior.replace(focus.clone()) {
                    assert_eq!(focus, first, "label click moved checkbox focus");
                }
            }
        }
        // Close without accepting or connecting. A fresh draft starts unchecked.
        click(app, window, width as f32 - 30., 72.);
        expect(app, window, view, launch, &[]);
        if let Some(focus) = prior {
            released(app, window, &focus);
        }
    }
    snapshot(app, "closed");
}

pub(super) fn monitor(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    width: u32,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    activate(app, window);
    let ready = if locale == "en" {
        "Widgets"
    } else {
        "定制组件"
    };
    // The native replay uses the same physical targets as the original
    // Electron frames. A narrow toolbar wraps its actions below the host.
    let (x, y, trigger) = match (width, locale) {
        (1100, "en") => (731.5, 61.5, (744., 25.)),
        (1100, "zh-CN") => (742.5, 61.5, (757., 25.)),
        (760, "en") => (332.5, 102.5, (344., 66.)),
        (760, "zh-CN") => (332.5, 102.5, (346.5, 66.)),
        _ => unreachable!(),
    };
    let mut previous = None;
    let all = [true; 7];
    let mut hidden = all;
    hidden[0] = false;
    for (point, expected, stage) in [
        (None, &all[..], "checked"),
        (Some((x, y)), &hidden[..], "unchecked"),
        (Some((450., 350.)), &[][..], "closed"),
        (Some(trigger), &hidden[..], "reopened"),
        (Some((x + 40., y)), &all[..], "label-on"),
    ] {
        if let Some((x, y)) = point {
            click(app, window, x, y);
        }
        expect(app, window, view, ready, expected);
        snapshot(app, stage);
        if stage == "unchecked" {
            keyboard(app, window, view, ready, expected);
            previous = app
                .update_window(window, |_, w, cx| w.focused(cx).map(|f| f.downgrade()))
                .unwrap();
            snapshot(app, "keyboard");
        } else if stage == "closed" {
            released(
                app,
                window,
                &previous.take().expect("first checkbox had focus"),
            );
        }
    }
    // Leave the restored menu open for the original Fleet close and remaining checks.
}
