//! Exercise fast keyboard activation before a plugin worker can replace the page.
use super::super::context_menu::{press, send};
use super::*;
use gpui_kit::{test::TestQueryExt, InputEvent, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    zh: bool,
    key: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    assert!(matches!(key, "enter" | "space"));
    let title = if zh { "大屏矩阵" } else { "Wallboard" };
    let p = app
        .update_window(window, |_, w, _| {
            w.activate_window();
            w.find_by_label(title).bounds().center()
        })
        .unwrap();
    press(app, window, MouseButton::Left, p.x.into(), p.y.into());
    settle(app, window, view, "text", "api-east");
    let focus = |app: &mut HeadlessAppContext| {
        app.update_window(window, |_, w, cx| w.focused(cx).unwrap().downgrade())
            .unwrap()
    };
    let mut prev = focus(app);
    for i in 1..=12 {
        let keystroke = Keystroke::parse("tab").unwrap();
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
        let next = focus(app);
        assert_ne!(prev, next, "Tab step {i}");
        prev = next;
    }
    snapshot(app, "wall-focus");
    // The fixture subscribes only to keydown and click on each tile.
    // Compare outgoing actions in the same dispatch cycle, with no wait
    // between the two keys that could let the worker replace its tree.
    app.update(|cx| {
        fn check(tree: &SemanticView, ids: &[Arc<str>]) -> usize {
            ids.iter()
                .map(|id| {
                    let n = tree.node(id).unwrap();
                    let tile = n.props["layout"]["role"] == "button" && n.kind != "Button";
                    if tile {
                        assert!(n.events.iter().any(|e| e == "keydown"));
                        assert!(n.events.iter().any(|e| e == "click"));
                        assert!(!n.events.iter().any(|e| e == "keyup"));
                    }
                    usize::from(tile) + check(tree, &n.children)
                })
                .sum()
        }
        let tree = semantic_state(view, cx).unwrap();
        assert_eq!(check(&tree, tree.roots()), 3);
    });
    let count = app
        .update_window(window, |_, w, cx| {
            let seq = |cx: &App| cx.global::<HostViewRegistry>().views[view].next_event_id;
            let keystroke =
                Keystroke::parse(if key == "space" { "space" } else { "enter" }).unwrap();
            let start = seq(cx);
            w.dispatch_event(
                KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
            let middle = seq(cx);
            w.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
            (middle - start, seq(cx) - middle)
        })
        .unwrap();
    eprintln!("wallboard {key} events {count:?}");
    settle_together(
        app,
        window,
        view,
        "title",
        if zh { "定制组件" } else { "Widgets" },
        &[("text", "api-east")],
    );
    snapshot(app, "wall-opened");
    assert_eq!(
        count,
        (1, 0),
        "a custom keydown handler must not get another click on keyup"
    );
    assert!(prev.upgrade().is_none(), "removed tile retained focus");
}
