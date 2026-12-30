//! Drive the original connection form via native key events. Do not save or connect.
use super::super::context_menu::{press, send};
use super::*;
use gpui_kit::{
    component::input::InputState, Focusable, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton,
};
use std::{cell::RefCell, rc::Rc};

const SWATCHES: [&str; 6] = ["none", "blue", "emerald", "amber", "rose", "purple"];

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    english: bool,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (category, close, launch) = if english {
        ("Graph & AI", "Close", "New Connection")
    } else {
        ("图数据库与向量", "关闭", "新建连接")
    };
    let click = |app: &mut HeadlessAppContext, title: &str| {
        let id = settle(app, window, view, "title", title);
        app.update(|cx| {
            send_semantic(
                view,
                &mount(view, cx),
                json!({"type":"click","nodeId":id}),
                cx,
            )
        })
        .expect("navigate");
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    click(app, category);
    settle(app, window, view, "title", "Neo4j");
    let inputs = Rc::new(RefCell::new(Vec::new()));
    let watch = app.update(|cx| {
        let inputs = inputs.clone();
        cx.observe_new::<InputState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
    });
    click(app, "Neo4j");
    settle(app, window, view, "value", "Neo4j Local");
    drop(watch);
    let mut field = |name: bool| {
        app.update(|cx| {
            let fields = inputs.borrow();
            let input = fields
                .iter()
                .filter_map(|i| i.upgrade())
                .find(|i| {
                    let s = i.read(cx);
                    if name {
                        s.value().as_ref() == "Neo4j Local"
                    } else {
                        s.presentation().placeholder().as_ref() == "Production / Local"
                    }
                })
                .unwrap();
            let s = input.read(cx);
            (
                s.input_bounds().center(),
                Focusable::focus_handle(s, cx).downgrade(),
            )
        })
    };
    let (at, name) = field(true);
    let (_, group) = field(false);
    let focus = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, cx| {
            w.focused(cx).expect("form focus").downgrade()
        })
        .unwrap()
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
        if name != "escape" {
            settle(app, window, view, "value", "Neo4j Local");
        }
    };
    let check = |app: &mut HeadlessAppContext, expected: &str, read_only: bool| {
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            for color in SWATCHES {
                let id = find(&tree, tree.roots(), "title", color).expect("swatch button");
                let pressed = &tree.node(&id).unwrap().props["layout"]["ariaPressed"];
                assert_eq!(
                    pressed.as_bool(),
                    Some(color == expected),
                    "expected {expected}, checking {color}"
                );
            }
            let mut nodes = tree.roots().to_vec();
            let mut boxes = Vec::new();
            while let Some(id) = nodes.pop() {
                let n = tree.node(&id).unwrap();
                if n.kind == "Checkbox" {
                    boxes.push(n.props["checked"].as_bool().unwrap());
                }
                nodes.extend(n.children.iter().rev().cloned());
            }
            assert_eq!(boxes, [read_only, false]);
        });
        eprintln!("swatch {expected} read-only={read_only}");
    };
    press(app, window, MouseButton::Left, at.x.into(), at.y.into());
    assert_eq!(focus(app), name);
    key(app, "tab");
    assert_eq!(focus(app), group);
    let mut order = Vec::new();
    check(app, "none", false);
    for color in SWATCHES {
        key(app, "tab");
        let here = focus(app);
        assert!(!order.contains(&here));
        key(app, "space");
        assert_eq!(focus(app), here);
        check(app, color, false);
        order.push(here);
    }
    key(app, "tab");
    key(app, "space");
    check(app, "purple", true);
    key(app, "space");
    check(app, "purple", false);
    for (color, here) in SWATCHES.into_iter().zip(&order).rev() {
        key(app, "shift-tab");
        assert_eq!(&focus(app), here);
        key(app, "enter");
        check(app, color, false);
    }
    key(app, "shift-tab");
    assert_eq!(focus(app), group);
    key(app, "shift-tab");
    assert_eq!(focus(app), name);
    for target in [&group, &order[0], &order[1]] {
        key(app, "tab");
        assert_eq!(&focus(app), target);
    }
    snapshot(app, "before-escape");
    key(app, "escape");
    let end = Instant::now() + Duration::from_secs(4);
    loop {
        settle(app, window, view, "title", launch);
        if order
            .iter()
            .chain([&group, &name])
            .all(|f| f.upgrade().is_none())
            && inputs.borrow().iter().all(|i| i.upgrade().is_none())
        {
            break;
        }
        assert!(Instant::now() < end, "retained swatch or field");
    }
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        assert!(find(&tree, tree.roots(), "title", close).is_none());
        assert!(find(&tree, tree.roots(), "value", "Neo4j Local").is_none());
    });
    snapshot(app, "after-escape");
    eprintln!("released swatches and form inputs");
}
