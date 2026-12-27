//! Exercise the same two overlapping layers as db/layer-reference.mjs.
//! Only the plain Save action may be used, in this window's temporary profile.
use super::context_menu::{press, send};
use super::*;
use gpui_kit::{point, test::TestQueryExt, MouseButton, Role, ScrollDelta, ScrollEvent};

const MESSAGE: &str = "Saved connection: Neo4j Local";

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (new, graph, parse, close, save, palette, search) = if locale == "en" {
        (
            "New",
            "Graph & AI",
            "Parse",
            "Close",
            "Save",
            "Command Palette (Cmd/Ctrl+K)",
            "Search connections, tables, tabs, or actions...",
        )
    } else {
        (
            "新建",
            "图数据库与向量",
            "解析",
            "关闭",
            "保存",
            "命令面板 (Cmd/Ctrl+K)",
            "搜索连接、数据表、标签页或操作...",
        )
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let activate = |app: &mut HeadlessAppContext, label: &str| {
        let id = settle(app, window, view, "title", label);
        app.update(|cx| {
            send_semantic(
                view,
                &mount(view, cx),
                json!({"type":"click","nodeId":id}),
                cx,
            )
        })
        .unwrap();
    };
    let bounds = |app: &mut HeadlessAppContext, label: &str| {
        app.update_window(window, |_, w, _| w.find_by_label(label).bounds())
            .unwrap()
    };
    let draft = |app: &mut HeadlessAppContext| {
        for label in [new, graph, "Neo4j"] {
            activate(app, label);
        }
        settle_together(app, window, view, "title", save, &[("title", parse)]);
    };
    draft(app);
    let initial = bounds(app, parse);
    let wheel = |app: &mut HeadlessAppContext, dy: f32| {
        send(
            app,
            window,
            ScrollEvent {
                position: initial.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            },
        );
        settle(app, window, view, "title", parse);
        bounds(app, parse)
    };
    assert!(wheel(app, -60.).top() < initial.top() - px(20.));
    assert_eq!(wheel(app, 100.), initial);
    let under = bounds(app, close).center();
    snapshot(app, "form");
    // The isolated viewport has no application focus owner. Track the
    // actual search input, independent of the keyboard shortcut tested by
    // source_focus::palette in the full window.
    let fields = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observer = app.update(|cx| {
        let fields = fields.clone();
        cx.observe_new::<gpui_kit::component::input::InputState>(move |_, _, cx| {
            fields.borrow_mut().push(cx.weak_entity())
        })
    });
    activate(app, palette);
    settle(app, window, view, "placeholder", search);
    drop(observer);
    let field = app.update(|cx| {
        fields
            .borrow()
            .iter()
            .filter_map(|f| f.upgrade())
            .find(|f| f.read(cx).presentation().placeholder().as_ref() == search)
            .unwrap()
            .downgrade()
    });
    assert_eq!(wheel(app, -60.), initial, "wheel reached covered form");
    snapshot(app, "covered");
    press(
        app,
        window,
        MouseButton::Left,
        under.x.into(),
        under.y.into(),
    );
    settle(app, window, view, "title", parse);
    assert!(field.upgrade().is_none(), "search input not released");
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        assert!(find(&tree, tree.roots(), "placeholder", search).is_none());
    });
    assert_eq!(bounds(app, parse), initial);
    eprintln!("layers: palette intercepted scroll and click");
    activate(app, save);
    settle(app, window, view, "text", MESSAGE);
    draft(app);
    let button = bounds(app, save);
    let notice = app
        .update_window(window, |_, w, _| {
            w.find_all_by_role(Role::Status)
                .iter()
                .find(|s| s.label().is_some_and(|l| l.contains(MESSAGE)))
                .expect("notice vanished")
                .bounds()
        })
        .unwrap();
    let pos = button.intersect(&notice).center();
    assert!(
        button.contains(&pos) && notice.contains(&pos),
        "missing overlap {button:?} {notice:?}"
    );
    snapshot(app, "notice");
    press(app, window, MouseButton::Left, pos.x.into(), pos.y.into());
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        app.run_until_parked();
        let saved = app
            .update_window(window, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
                let tree = semantic_state(view, cx).unwrap();
                find(&tree, tree.roots(), "title", save).is_none()
                    && w.find_all_by_role(Role::Status)
                        .iter()
                        .any(|s| s.label().is_some_and(|l| l.matches(MESSAGE).count() == 2))
            })
            .unwrap();
        if saved {
            break;
        }
        assert!(Instant::now() < end, "second save missing at {pos:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!("layers: saved twice through overlapping notice {pos:?}");
}
