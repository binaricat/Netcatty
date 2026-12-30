//! Use only deliberately fake, equal-length mask probes and reserved hosts.
//! Never invoke save, test, or connect, nor log a field value.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::component::input::InputState;
use gpui_kit::{point, EntityInputHandler, Focusable, MouseButton, ScrollDelta, ScrollEvent};
use std::{cell::RefCell, rc::Rc};

const BAD: &str = "neo4j://db.invalid:nope";
const ERROR: &str = "Invalid connection URI format";
const URL: &str = "neo4j://qa%20user:%57%57%57%57%57%57@db.invalid:8765/audit%20db?sslmode=require";
const URI_HINT: &str = "postgres://user:pass@127.0.0.1:5432/mydb";
const WIDE: &str = "WWWWWW";
const NARROW: &str = "iiiiii";

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    width: u32,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (new, graph, back, close, parse) = if locale == "zh-CN" {
        ("新建连接", "图数据库与向量", "返回", "关闭", "解析")
    } else {
        ("New Connection", "Graph & AI", "Back", "Close", "Parse")
    };
    let click = |app: &mut HeadlessAppContext, title: &str| {
        let id = settle(app, window, view, "title", title);
        app.update(|cx| {
            let generation = mount(view, cx);
            send_semantic(view, &generation, json!({"type":"click","nodeId":id}), cx)
        })
        .expect("URI action");
    };
    let absent = |app: &mut HeadlessAppContext, key: &str, value: &str| {
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            assert!(
                find(&tree, tree.roots(), key, value).is_none(),
                "unexpected stale draft state"
            );
        })
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    for index in 0..3 {
        if index != 1 {
            click(app, graph);
        }
        settle(app, window, view, "title", "Neo4j");
        let inputs = Rc::new(RefCell::new(Vec::new()));
        let observe = app.update(|cx| {
            let inputs = inputs.clone();
            cx.observe_new::<InputState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
        });
        click(app, "Neo4j");
        settle(app, window, view, "value", "7687");
        drop(observe);
        let control = |app: &mut HeadlessAppContext, masked: bool| {
            app.update(|cx| {
                let candidates: Vec<_> = inputs
                    .borrow()
                    .iter()
                    .filter_map(|e| e.upgrade())
                    .filter(|e| {
                        let field = e.read(cx);
                        if masked {
                            field.context_menu_capabilities().is_masked()
                        } else {
                            field.presentation().placeholder().as_ref() == URI_HINT
                        }
                    })
                    .collect();
                assert_eq!(candidates.len(), 1, "expected one matching native field");
                candidates.into_iter().next().unwrap()
            })
        };
        let replace = |app: &mut HeadlessAppContext, masked: bool, value: &str| {
            let input = control(app, masked);
            let center = app.update(|cx| input.read(cx).input_bounds().center());
            press(
                app,
                window,
                MouseButton::Left,
                center.x.into(),
                center.y.into(),
            );
            app.update_window(window, |_, w, cx| {
                assert!(input.read(cx).focus_handle(cx).is_focused(w));
                input.update(cx, |s, cx| {
                    let len = s.value().encode_utf16().count();
                    s.replace_text_in_range(Some(0..len), value, w, cx);
                });
                w.blur(cx);
            })
            .unwrap();
            settle(app, window, view, "value", value);
            assert!(app.update(|cx| input.read(cx).value().as_ref() == value));
        };
        let check = |app: &mut HeadlessAppContext, masked: bool, expected: &str| {
            let input = control(app, masked);
            app.update(|cx| {
                let field = input.read(cx);
                assert_eq!(field.context_menu_capabilities().is_masked(), masked);
                assert!(field.value().as_ref() == expected, "unexpected field value");
            });
        };
        if index == 0 {
            replace(app, false, BAD);
            click(app, parse);
            settle(app, window, view, "text", ERROR);
            settle(app, window, view, "value", "7687");
            check(app, true, "");
            snapshot(app, "uri-invalid");
            replace(app, false, URL);
            click(app, parse);
            for value in ["db.invalid", "8765", "qa user", "audit db", "require"] {
                settle(app, window, view, "value", value);
            }
            absent(app, "text", ERROR);
            check(app, true, WIDE);
            // Original V1 retains the raw URI in an ordinary text field.
            // Clear it explicitly before taking any successful screenshot.
            check(app, false, URL);
            replace(app, false, "");
            absent(app, "value", URL);
            snapshot(app, "uri-parsed");
        }
        send(
            app,
            window,
            ScrollEvent {
                position: point(px(width as f32 - 180.), px(390.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-1200.))),
                ..Default::default()
            },
        );
        settle(
            app,
            window,
            view,
            "value",
            if index == 0 { "8765" } else { "7687" },
        );
        check(app, false, "");
        if index == 0 {
            check(app, true, WIDE);
            snapshot(app, "uri-wide");
            replace(app, true, NARROW);
            check(app, true, NARROW);
            snapshot(app, "uri-narrow");
            click(app, back);
            settle(app, window, view, "title", "Neo4j");
        } else {
            check(app, true, if index == 1 { NARROW } else { "" });
            snapshot(
                app,
                if index == 1 {
                    "uri-reselected"
                } else {
                    "uri-reopened"
                },
            );
            click(app, close);
            settle(app, window, view, "title", new);
            for v in [WIDE, NARROW, URL, "db.invalid", "8765"] {
                absent(app, "value", v);
            }
            if index == 1 {
                click(app, new);
                settle(app, window, view, "title", graph);
            }
        }
        app.run_until_parked();
        assert!(
            inputs.borrow().iter().all(|e| e.upgrade().is_none()),
            "native input survived form exit"
        );
    }
}
