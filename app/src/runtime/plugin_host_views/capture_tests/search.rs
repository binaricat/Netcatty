//! Observe real key events and InputState commits on the four original V1
//! search pages. Observe the whole native key sequence, even when the
//! source subscribes only to input changes and workbench shortcuts.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::{
    component::input::{InputEvent, InputState},
    EntityInputHandler, Focusable, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, WeakEntity,
    WeakFocusHandle,
};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Recorder {
    fields: Vec<WeakEntity<InputState>>,
    tested: Vec<(WeakEntity<InputState>, WeakFocusHandle)>,
    events: Vec<Value>,
    results: Vec<Value>,
}
impl Global for Recorder {}

pub(super) fn install(cx: &mut App) {
    cx.set_global(Recorder::default());
    cx.observe_new::<InputState>(|_, _, cx| {
        let input = cx.weak_entity();
        cx.global_mut::<Recorder>().fields.push(input);
    })
    .detach();
    // Escape is intercepted before ordinary element listeners. Observe it
    // before attaching the renderer, without consuming it or changing focus.
    cx.intercept_keystrokes(|event, w, cx| key(&event.keystroke, "keydown", w, cx))
        .detach();
}

pub(super) fn key(k: &Keystroke, event: &str, w: &mut Window, cx: &mut App) {
    if k.key != "escape" {
        return;
    }
    let input = cx
        .global::<Recorder>()
        .tested
        .last()
        .unwrap()
        .0
        .upgrade()
        .unwrap();
    assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
    let value = input.read(cx).value().to_string();
    cx.global_mut::<Recorder>()
        .events
        .push(json!({"type":event,"value":value,"key":"Escape"}));
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    stage: &str,
    reopen: impl Fn(&mut HeadlessAppContext),
) {
    let (name, en, zh) = match stage {
        "home" => (
            "01-welcome",
            "Search hosts, tags, groups, notes...",
            "搜索主机名、标签、分组、备注...",
        ),
        "processes" => (
            "09-processes",
            "Filter by PID, user, or command...",
            "按 PID、用户或命令行筛选...",
        ),
        "services" => (
            "10-services",
            "Filter services or containers...",
            "筛选服务或容器...",
        ),
        "network" => (
            "11-network",
            "Filter by port, address, or process...",
            "按端口、地址或进程名筛选...",
        ),
        _ => return,
    };
    let placeholder = if locale == "en" { en } else { zh };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let detail = stage != "home";
    let mut record = json!({"name":name, "language":locale,"theme":std::env::var("NETCATTY_BASELINE_THEME").unwrap(),"steps":{}});
    // Escape closes a live V1 detail page. Re-open it to exercise Escape
    // with an empty search field. Home keeps the same input for both keys.
    for empty in [false, true] {
        if empty && !detail {
            break;
        }

        let id = settle(app, window, view, "placeholder", placeholder);
        let (input, center) = app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let node = tree.node(&id).unwrap();
            assert_eq!(node.props["type"], "search");
            assert_eq!(node.props["value"], "");
            let input = cx
                .global::<Recorder>()
                .fields
                .iter()
                .filter_map(|s| s.upgrade())
                .find(|s| {
                    s.read(cx)
                        .presentation()
                        .placeholder()
                        .starts_with(placeholder)
                })
                .expect("rendered search field");
            let focus = Focusable::focus_handle(input.read(cx), cx).downgrade();
            let center = input.read(cx).input_bounds().center();
            cx.global_mut::<Recorder>()
                .tested
                .push((input.downgrade(), focus));
            (input, center)
        });
        press(
            app,
            window,
            MouseButton::Left,
            center.x.into(),
            center.y.into(),
        );
        let _changes = app.update(|cx| {
            cx.subscribe(&input, |entity, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = entity.read(cx).value().to_string();
                    cx.global_mut::<Recorder>()
                        .events
                        .push(json!({"type":"input","value":value}));
                }
            })
        });
        let type_text = |app: &mut HeadlessAppContext, text: &str| {
            app.update_window(window, |_, w, cx| {
                assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
                input.update(cx, |s, cx| s.replace_text_in_range(None, text, w, cx));
            })
            .unwrap();
        };
        let escape = |app: &mut HeadlessAppContext| {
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
        };
        let inspect = |app: &mut HeadlessAppContext, value: &str, exit: bool, types: &[&str]| {
            let event_state = app
                .update_window(window, |_, w, cx| {
                    let focused = Focusable::focus_handle(input.read(cx), cx).is_focused(w);
                    assert_eq!(input.read(cx).value().as_ref(), value);
                    let events = std::mem::take(&mut cx.global_mut::<Recorder>().events);
                    assert_eq!(
                        events
                            .iter()
                            .map(|e| e["type"].as_str().unwrap())
                            .collect::<Vec<_>>(),
                        types,
                        "{stage} {events:?}"
                    );
                    json!({"focused":focused,"value":value,"events":events})
                })
                .unwrap();
            let target = if exit {
                if locale == "en" {
                    "Search hosts, tags, groups, notes..."
                } else {
                    "搜索主机名、标签、分组、备注..."
                }
            } else {
                placeholder
            };
            settle(
                app,
                window,
                view,
                "title",
                if locale == "en" {
                    "New Panel"
                } else {
                    "新建面板"
                },
            );
            app.update_window(window, |_, w, cx| {
                let tree = semantic_state(view, cx).unwrap();
                let next = find(&tree, tree.roots(), "placeholder", target)
                    .unwrap_or_else(|| panic!("{stage}: expected {target} after {types:?}"));
                let transition = if exit {
                    assert!(tree.node(&id).is_none(), "detail still mounted");
                    assert!(
                        !Focusable::focus_handle(input.read(cx), cx).is_focused(w),
                        "removed search still focused"
                    );
                    // Label the shortcut by its trigger. The native outcome is
                    // checked after the full keystroke, not between key events.
                    json!({"exit":"keydown","destination":target})
                } else {
                    assert_eq!(next, id);
                    assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
                    assert_eq!(tree.node(&id).unwrap().props["value"], value);
                    json!({"value":value})
                };
                (event_state, transition)
            })
            .unwrap()
        };
        let mut read =
            |app: &mut HeadlessAppContext, key: &str, value: &str, exit: bool, types: &[&str]| {
                let (event, transition) = inspect(app, value, exit, types);
                record[key] = event;
                record["steps"][key] = transition;
            };
        if !empty {
            type_text(app, "草稿");
            read(app, "draft", "草稿", false, &["input"]);
            let rect = app.update(|cx| input.read(cx).input_bounds());
            press(
                app,
                window,
                MouseButton::Left,
                (rect.right() + px(15.)).into(),
                rect.center().y.into(),
            );
            read(app, "clicked", "", false, &["input"]);
            type_text(app, "test中文");
            read(app, "typed", "test中文", false, &["input"]);
            escape(app);
            read(app, "cleared", "", detail, &["keydown", "input", "keyup"]);
        }
        if empty || !detail {
            escape(app);
            read(app, "empty", "", detail, &["keydown", "keyup"]);
        }
        if detail {
            drop(_changes);
            drop(input);
            reopen(app);
        }
    }
    app.update(|cx| cx.global_mut::<Recorder>().results.push(record));
    eprintln!("replayed {name} search");
}

pub(super) fn finish(app: &mut HeadlessAppContext, output: PathBuf) {
    app.run_until_parked();
    app.update(|cx| {
        let r = cx.global::<Recorder>();
        assert_eq!(r.results.len(), 4);
        assert_eq!(r.tested.len(), 7);
        assert!(
            r.tested
                .iter()
                .all(|(field, focus)| field.upgrade().is_none() && focus.upgrade().is_none()),
            "retained search or focus"
        );
        std::fs::write(output, serde_json::to_vec_pretty(&r.results).unwrap()).unwrap();
    });
    eprintln!("released seven search inputs and focus handles");
}
