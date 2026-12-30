//! Exercise unsaved V1 form input. No test/save/connect action is dispatched.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::component::input::InputState;
use gpui_kit::{point, EntityInputHandler, Focusable, MouseButton, ScrollDelta, ScrollEvent};
use std::{cell::RefCell, rc::Rc};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    width: u32,
    evidence: PathBuf,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (new, graph, back, close) = if locale == "zh-CN" {
        ("新建连接", "图数据库与向量", "返回", "关闭")
    } else {
        ("New Connection", "Graph & AI", "Back", "Close")
    };
    let click = |app: &mut HeadlessAppContext, title: &str| {
        let id = settle(app, window, view, "title", title);
        app.update(|cx| {
            let generation = mount(view, cx);
            send_semantic(view, &generation, json!({"type":"click","nodeId":id}), cx)
        })
        .expect("send draft click");
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let mut records = Vec::new();
    for (index, stage) in ["initial", "reselected", "reopened"]
        .into_iter()
        .enumerate()
    {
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
        settle(app, window, view, "value", "Neo4j Local");
        settle(app, window, view, "value", "7687");
        drop(observe);
        let capture = |app: &mut HeadlessAppContext, stage: &str| {
            snapshot(app, &format!("draft-{stage}"));
            app.update(|cx| {
                let fields = inputs
                    .borrow()
                    .iter()
                    .filter_map(|e| e.upgrade())
                    .map(|input| {
                        let state = input.read(cx);
                        let b = state.input_bounds();
                        let hint = state.presentation().placeholder().to_string();
                        let value = state.value().to_string();
                        json!({"x": f32::from(b.origin.x), "y": f32::from(b.origin.y),
                        "width": f32::from(b.size.width), "height": f32::from(b.size.height),
                        "hint": hint, "value":value})
                    })
                    .collect::<Vec<_>>();
                assert_eq!(fields.len(), 8, "{stage}: {fields:?}");
                let group = fields
                    .iter()
                    .find(|f| f["hint"] == "Production / Local")
                    .unwrap();
                let retained = matches!(stage, "edited" | "edited-bottom" | "reselected");
                assert_eq!(group["value"], if retained { "QA / Demo" } else { "" });
                json!({"stage":stage,"fields":fields})
            })
        };
        records.push(capture(app, stage));
        if index == 0 {
            for (original, value) in [
                ("Neo4j Local", "Draft 临时"),
                ("Production / Local", "QA / Demo"),
                ("7687", "8765"),
            ] {
                let field = app.update(|cx| {
                    inputs
                        .borrow()
                        .iter()
                        .filter_map(|e| e.upgrade())
                        .find(|e| {
                            let input = e.read(cx);
                            input.value().as_ref() == original
                                || input.presentation().placeholder().as_ref() == original
                        })
                        .expect("visible draft field")
                });
                let center = app.update(|cx| field.read(cx).input_bounds().center());
                press(
                    app,
                    window,
                    MouseButton::Left,
                    center.x.into(),
                    center.y.into(),
                );
                app.update_window(window, |_, w, cx| {
                    assert!(
                        field.read(cx).focus_handle(cx).is_focused(w),
                        "missed {original} at {center:?}"
                    );
                    field.update(cx, |input, cx| {
                        let len = input.value().encode_utf16().count();
                        input.replace_text_in_range(Some(0..len), value, w, cx);
                    });
                })
                .unwrap();
                settle(app, window, view, "value", value);
                assert_eq!(app.update(|cx| field.read(cx).value().to_string()), value);
            }
            records.push(capture(app, "edited"));
            send(
                app,
                window,
                ScrollEvent {
                    position: point(px(width as f32 - 180.), px(390.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-1200.))),
                    ..Default::default()
                },
            );
            settle(app, window, view, "value", "8765");
            records.push(capture(app, "edited-bottom"));
            click(app, back);
            settle(app, window, view, "title", "Neo4j");
            snapshot(app, "draft-back");
        } else {
            click(app, close);
            settle(app, window, view, "title", new);
            if index == 1 {
                snapshot(app, "draft-closed");
                click(app, new);
                settle(app, window, view, "title", graph);
            }
        }
        app.run_until_parked();
        assert!(
            inputs.borrow().iter().all(|e| e.upgrade().is_none()),
            "retained native draft field at {stage}"
        );
    }
    std::fs::write(evidence, serde_json::to_vec_pretty(&records).unwrap()).unwrap();
}
