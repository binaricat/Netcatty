//! Exercise the original forms in the isolated Metal viewport. The candidate
//! anchor is the rectangle returned to the platform, not a system IME popup.
//! No calls to save, connect, or access the clipboard.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    point, EntityInputHandler, Focusable, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton,
    ScrollDelta, ScrollEvent,
};
use std::{cell::RefCell, rc::Rc};

fn key(app: &mut HeadlessAppContext, window: AnyWindowHandle, name: &'static str) {
    send(
        app,
        window,
        KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap(),
            is_held: false,
            prefer_character_input: false,
        },
    );
    send(
        app,
        window,
        KeyUpEvent {
            keystroke: Keystroke::parse(name).unwrap(),
        },
    );
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    plugin: &str,
    locale: &str,
    launch: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let database = plugin == "database";
    let zh = locale == "zh-CN";
    let (graph, cancel, close) = if zh {
        ("图数据库与向量", "取消", "关闭")
    } else {
        ("Graph & AI", "Cancel", "Close")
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
        .expect("form navigation");
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    app.run_until_parked();
    if database {
        click(app, launch);
        click(app, graph);
        settle(app, window, view, "title", "Neo4j");
    }
    let inputs = Rc::new(RefCell::new(Vec::new()));
    let watched = app.update(|cx| {
        let inputs = inputs.clone();
        cx.observe_new::<InputState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
    });
    click(app, if database { "Neo4j" } else { launch });
    let dismiss = if database { close } else { cancel };
    let initial = if database { "Neo4j Local" } else { "" };
    settle(app, window, view, "title", dismiss);
    if database {
        settle(app, window, view, "value", initial);
    }
    drop(watched);
    let (input, center, focus) = app.update(|cx| {
        let input = inputs
            .borrow()
            .iter()
            .filter_map(|i| i.upgrade())
            .find(|i| i.read(cx).value().as_ref() == initial)
            .expect("name field");
        let state = input.read(cx);
        let center = state.input_bounds().center();
        let focus = Focusable::focus_handle(state, cx).downgrade();
        (input, center, focus)
    });
    press(
        app,
        window,
        MouseButton::Left,
        center.x.into(),
        center.y.into(),
    );

    // Include a supplementary character so byte or scalar indexing fails.
    let seed = "🌱";
    app.update_window(window, |_, w, cx| {
        assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
        input.update(cx, |s, cx| {
            s.replace_text_in_range(Some(0..initial.len()), seed, w, cx)
        });
    })
    .unwrap();
    let id = settle(app, window, view, "value", seed);
    let compose = |app: &mut HeadlessAppContext, text: &str| {
        app.update_window(window, |_, w, cx| {
            assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
            input.update(cx, |s, cx| {
                let end = text.encode_utf16().count();
                s.replace_and_mark_text_in_range(None, text, Some(end..end), w, cx);
            });
        })
        .unwrap();
    };
    let inspect = |app: &mut HeadlessAppContext, committed: &str, marked: &str, stage: &str| {
        settle(app, window, view, "title", dismiss);
        let position = app
            .update_window(window, |_, w, cx| {
                let tree = semantic_state(view, cx).unwrap();
                assert_eq!(
                    tree.node(&id).unwrap().props["value"],
                    committed,
                    "{stage}: leaked preedit"
                );
                assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
                input.update(cx, |s, cx| {
                    assert_eq!(
                        s.value().as_ref(),
                        format!("{committed}{marked}"),
                        "{stage}"
                    );
                    let start = committed.encode_utf16().count();
                    let end = start + marked.encode_utf16().count();
                    assert_eq!(
                        s.marked_text_range(w, cx),
                        (!marked.is_empty()).then_some(start..end)
                    );
                    assert_eq!(s.selected_text_range(false, w, cx).unwrap().range, end..end);
                    let field = s.input_bounds();
                    let bounds = s.text_bounds().expect("painted text");
                    let anchor = s
                        .bounds_for_range(end..end, bounds, w, cx)
                        .expect("IME anchor");
                    let caret = s
                        .prepaint_caret_geometry()
                        .expect("painted cursor")
                        .cursor_bounds();
                    eprintln!("{stage}: field={field:?} anchor={anchor:?} caret={caret:?}");
                    assert!(
                        field.contains(&anchor.center()),
                        "{stage}: anchor outside field"
                    );
                    assert!(
                        (anchor.left() - caret.left()).abs() <= px(1.),
                        "{stage}: cursor x"
                    );
                    assert!(
                        (anchor.center().y - caret.center().y).abs() <= px(1.),
                        "{stage}: cursor y"
                    );
                    (field.top(), anchor.top())
                })
            })
            .unwrap();
        snapshot(app, &format!("ime-{stage}"));
        position
    };

    compose(app, "zhong");
    let before = inspect(app, seed, "zhong", "preedit");
    if database {
        send(
            app,
            window,
            ScrollEvent {
                position: center,
                delta: ScrollDelta::Pixels(point(px(0.), px(-64.))),
                ..Default::default()
            },
        );
        let after = inspect(app, seed, "zhong", "scroll");
        assert!(before.0 - after.0 > px(10.), "form did not scroll");
        assert!(((before.0 - after.0) - (before.1 - after.1)).abs() <= px(0.5));
    }
    key(app, window, "escape");
    inspect(app, seed, "zhong", "escape");
    compose(app, "");
    inspect(app, seed, "", "cancelled");
    compose(app, "zhong");
    inspect(app, seed, "zhong", "before-enter");
    key(app, window, "enter");
    inspect(app, seed, "zhong", "enter");
    compose(app, "中文");
    inspect(app, seed, "中文", "candidate");
    let commits = Rc::new(RefCell::new(Vec::new()));
    let changes = app.update(|cx| {
        let commits = commits.clone();
        cx.subscribe(&input, move |entity, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                commits
                    .borrow_mut()
                    .push(entity.read(cx).value().to_string());
            }
        })
    });
    let late_unmark = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, cx| {
            input.update(cx, |s, cx| s.unmark_text(w, cx));
        })
        .unwrap();
        settle(app, window, view, "title", dismiss);
    };
    app.update_window(window, |_, w, cx| {
        input.update(cx, |s, cx| {
            if database {
                s.unmark_text(w, cx);
            } else {
                s.replace_text_in_range(None, "中文", w, cx);
            }
        });
    })
    .unwrap();
    let confirmed = "🌱中文";
    settle(app, window, view, "value", confirmed);
    late_unmark(app);
    inspect(app, confirmed, "", "confirmed");
    assert_eq!(
        commits.borrow().as_slice(),
        [confirmed],
        "duplicate commit after system confirmation"
    );

    // Electron Input.imeSetComposition followed by a click in the next field
    // produced compositionend, change, blur and retained the last composition.
    // There may be no separate platform commit callback on GPUI.
    compose(app, "lin");
    inspect(app, confirmed, "lin", "before-blur");
    let at = app.update(|cx| {
        if database {
            inputs
                .borrow()
                .iter()
                .filter_map(|i| i.upgrade())
                .find(|i| i.read(cx).presentation().placeholder().as_ref() == "Production / Local")
                .unwrap()
                .read(cx)
                .input_bounds()
                .center()
        } else {
            point(center.x, px(418.))
        }
    });
    press(app, window, MouseButton::Left, at.x.into(), at.y.into());
    settle(app, window, view, "title", dismiss);
    let clean = app
        .update_window(window, |_, w, cx| {
            let state = input.read(cx);
            assert!(
                !Focusable::focus_handle(state, cx).is_focused(w),
                "click did not move focus"
            );
            let tree = semantic_state(view, cx).unwrap();
            let committed = &tree.node(&id).unwrap().props["value"];
            eprintln!(
                "blur: native={:?} plugin={committed:?} composing={}",
                state.value(),
                state.is_composing()
            );
            !state.is_composing()
                && committed == "🌱中文lin"
                && state.value().as_ref() == "🌱中文lin"
        })
        .unwrap();
    snapshot(app, "ime-blur");
    assert!(clean, "preedit retained or inconsistent on blur");
    let next = app
        .update_window(window, |_, w, cx| w.focused(cx).unwrap().downgrade())
        .unwrap();
    late_unmark(app);
    app.update_window(window, |_, w, cx| {
        assert_eq!(
            w.focused(cx).unwrap().downgrade(),
            next,
            "late unmark stole focus"
        );
        assert_eq!(input.read(cx).value().as_ref(), "🌱中文lin");
        assert_eq!(
            semantic_state(view, cx).unwrap().node(&id).unwrap().props["value"],
            "🌱中文lin"
        );
    })
    .unwrap();
    assert_eq!(
        commits.borrow().as_slice(),
        [confirmed, "🌱中文lin"],
        "duplicate commit after blur"
    );
    eprintln!("commits including late unmarks: {:?}", commits.borrow());
    drop(changes);
    drop(input);
    click(app, dismiss);
    settle(app, window, view, "title", launch);
    let end = Instant::now() + Duration::from_secs(4);
    while focus.upgrade().is_some() || inputs.borrow().iter().any(|e| e.upgrade().is_some()) {
        assert!(Instant::now() < end, "draft name or focus still retained");
        settle(app, window, view, "title", launch);
    }
    eprintln!(
        "released {} form inputs and name focus",
        inputs.borrow().len()
    );
}
