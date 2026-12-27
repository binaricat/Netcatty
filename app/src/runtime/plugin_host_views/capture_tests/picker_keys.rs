//! Traverse all 76 engines without opening a connection or moving the mouse
//! after focusing search. The last and first pages disable the active button.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::{component::input::InputState, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton};
use std::{cell::RefCell, rc::Rc};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    trigger: &str,
    locale: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let fields = Rc::new(RefCell::new(Vec::new()));
    let observer = app.update(|cx| {
        let fields = fields.clone();
        cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
    });
    app.update(|cx| {
        send_semantic(
            view,
            &mount(view, cx),
            json!({"type":"click","nodeId":trigger}),
            cx,
        )
    })
    .unwrap();
    settle(app, window, view, "text", "1 / 4");
    drop(observer);
    let pos = app.update(|cx| {
        let mut fields = fields
            .borrow()
            .iter()
            .filter_map(|f| f.upgrade())
            .collect::<Vec<_>>();
        assert_eq!(fields.len(), 1);
        fields.pop().unwrap().read(cx).input_bounds().center()
    });
    press(app, window, MouseButton::Left, pos.x.into(), pos.y.into());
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
        app.update_window(window, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        })
        .unwrap();
    };
    let (prev, next) = if locale == "en" {
        ("Previous", "Next")
    } else {
        ("上一页", "下一步")
    };
    let check = |app: &mut HeadlessAppContext, page: usize| {
        settle(app, window, view, "text", &format!("{page} / 4"));
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            for (label, disabled) in [(prev, page == 1), (next, page == 4)] {
                let id = find(&tree, tree.roots(), "title", label).unwrap();
                let button = tree.node(&id).unwrap();
                assert_eq!(button.props["disabled"] == true, disabled, "{label}");
            }
        });
        eprintln!("pager reached {page}");
    };
    check(app, 1);
    // Ten categories and twenty-four tiles, then Next. Previous is disabled.
    for _ in 0..35 {
        key(app, "tab");
    }
    settle(app, window, view, "text", "1 / 4");
    snapshot(app, "next");
    for page in 2..=4 {
        key(app, "enter");
        check(app, page);
    }
    key(app, "shift-tab");
    settle(app, window, view, "text", "4 / 4");
    snapshot(app, "prev");
    for page in (1..=3).rev() {
        key(app, "enter");
        check(app, page);
    }
    key(app, "tab");
    key(app, "enter");
    check(app, 2);
    key(app, "escape");
    settle(
        app,
        window,
        view,
        "title",
        if locale == "en" {
            "New Connection"
        } else {
            "新建连接"
        },
    );
    assert!(fields.borrow().iter().all(|f| f.upgrade().is_none()));
    eprintln!("pager released input");
}
