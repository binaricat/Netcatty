//! Pointer hits on the original new/return glyphs. No network or persistence.
mod designer;
use super::context_menu::{press, send};
use super::*;
use gpui_kit::{
    point, test::TestQueryExt, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseMoveEvent,
};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (new, back, graph, picker) = if locale == "en" {
        ("New", "Back", "Graph & AI", "Select Database Engine")
    } else {
        ("新建", "返回", "图数据库与向量", "选择数据库引擎")
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let hover = |app: &mut HeadlessAppContext, label: &str, glyph_dx: f32, stage: &str| {
        settle(app, window, view, "title", label);
        let pos = app
            .update_window(window, |_, w, _| {
                let r = w.find_by_label(label).bounds();
                let pos = point(r.center().x + px(glyph_dx), r.center().y);
                let entry = json!({"stage":stage,"x":f32::from(pos.x),"y":f32::from(pos.y),
                "left":f32::from(r.left()),"top":f32::from(r.top()),
                "width":f32::from(r.size.width),"height":f32::from(r.size.height)});
                eprintln!("icon-hit {entry}");
                pos
            })
            .unwrap();
        send(
            app,
            window,
            MouseMoveEvent {
                position: pos,
                ..Default::default()
            },
        );
        settle(app, window, view, "title", label);
        snapshot(app, stage);
        pos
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
        .expect("fixture navigation");
    };
    if std::env::var("NETCATTY_DB_DANGER_ICON").as_deref() == Ok("1") {
        return danger(app, window, view, locale, click, snapshot);
    }
    let new_pos = hover(app, new, -15., "primary-hover");
    press(
        app,
        window,
        MouseButton::Left,
        new_pos.x.into(),
        new_pos.y.into(),
    );
    settle(app, window, view, "text", picker);
    click(app, graph);
    click(app, "Neo4j");
    settle(app, window, view, "value", "7687");
    snapshot(app, "back");
    let back_pos = hover(app, back, 0., "back-hover");
    press(
        app,
        window,
        MouseButton::Left,
        back_pos.x.into(),
        back_pos.y.into(),
    );
    settle(app, window, view, "text", picker);
    eprintln!("icon activated by pointer: new, back");

    use gpui_kit::component::input::InputState;
    use std::{cell::RefCell, rc::Rc};
    let fields = Rc::new(RefCell::new(Vec::new()));
    let observer = app.update(|cx| {
        let fields = fields.clone();
        cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
    });
    click(app, "Neo4j");
    settle(app, window, view, "value", "Neo4j Local");
    drop(observer);
    let at = app.update(|cx| {
        let field = fields
            .borrow()
            .iter()
            .filter_map(|f| f.upgrade())
            .find(|f| f.read(cx).value().as_ref() == "Neo4j Local")
            .expect("name input");
        field.read(cx).input_bounds().center()
    });
    press(app, window, MouseButton::Left, at.x.into(), at.y.into());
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
    // Back, Close, Edit, URI, Parse, Name. Images cannot add a focus stop.
    for _ in 0..5 {
        key(app, "shift-tab");
        settle(app, window, view, "value", "Neo4j Local");
    }
    snapshot(app, "back-focus");
    key(app, "enter");
    settle(app, window, view, "text", picker);
    assert!(
        fields.borrow().iter().all(|f| f.upgrade().is_none()),
        "retained form fields"
    );
    eprintln!("icon activated by keyboard: back and form fields released");
}

// Use only the bundled in-memory sample under the disposable viewport host.
// A different computed marker per read prevents accidentally accepting an
// old result grid or a copy of the query text.
fn danger(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    click: impl Fn(&mut HeadlessAppContext, &str),
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (launch, ready, warning, cancel, confirm) = if locale == "en" {
        (
            "Launch Sample SQLite",
            "Ready",
            "Destructive SQL Warning",
            "Cancel",
            "Execute Anyway",
        )
    } else {
        (
            "启动示例 SQLite",
            "就绪",
            "高危 SQL 执行警告",
            "取消",
            "确认执行",
        )
    };
    click(app, launch);
    settle_together(
        app,
        window,
        view,
        "text",
        ready,
        &[
            ("text", "customers"),
            ("text", "orders"),
            ("text", "products"),
        ],
    );
    let editor = app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        let mut ids = tree.roots().to_vec();
        while let Some(id) = ids.pop() {
            let node = tree.node(&id).unwrap();
            if node.kind == "Textarea"
                && node.props["value"]
                    .as_str()
                    .is_some_and(|v| v.trim() == "-- Connected to Sample SQLite (SQLite 3.49.1)")
            {
                return id.to_string();
            }
            ids.extend_from_slice(&node.children);
        }
        panic!("expected an untouched sample SQLite editor");
    });
    let query = |app: &mut HeadlessAppContext, sql: &str| {
        app.update(|cx| {
            send_semantic(
                view,
                &mount(view, cx),
                json!({"type":"input","nodeId":editor,"value":sql}),
                cx,
            )
        })
        .expect("type sample query");
        settle(app, window, view, "value", sql);
        click(app, "Cmd/Ctrl + Enter");
    };
    if std::env::var("NETCATTY_DB_DESIGNER").as_deref() == Ok("1") {
        return designer::replay(app, window, view, locale, query, snapshot);
    }
    let check = |app: &mut HeadlessAppContext, label: &str, count: u8| {
        let sql = format!("SELECT '{label}:' || COUNT(*) AS probe FROM sqlite_master WHERE type='table' AND name='netcatty_icons_probe'");
        query(app, &sql);
        let marker = format!("{label}:{count}");
        settle(app, window, view, "text", &marker);
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            assert!(find(&tree, tree.roots(), "text", warning).is_none());
        });
        snapshot(app, label);
        eprintln!("icon sample result {marker}");
    };
    query(app, "CREATE TABLE netcatty_icons_probe (id INTEGER)");
    settle(app, window, view, "title", "Cmd/Ctrl + Enter");
    check(app, "created", 1);
    // On a fast host the four-second, click-through connection notice can
    // still hide the footer. Wait for the real notice to go away.
    let toast = if locale == "en" {
        "Connected: Sample SQLite"
    } else {
        "已连接: Sample SQLite"
    };
    let end = Instant::now() + Duration::from_secs(6);
    while app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        find(&tree, tree.roots(), "textPrefix", toast).is_some()
    }) {
        assert!(Instant::now() < end, "connection notice did not expire");
        settle(app, window, view, "text", "created:1");
    }
    if std::env::var("NETCATTY_DB_TABLE_ACTIONS").as_deref() == Ok("1") {
        return table_actions(app, window, view, locale, query, &click, snapshot);
    }
    for apply in [false, true] {
        query(app, "DROP TABLE netcatty_icons_probe");
        settle(app, window, view, "text", warning);
        let label = if apply { confirm } else { cancel };
        let pos = app
            .update_window(window, |_, w, _| {
                let r = w.find_by_label(label).bounds();
                if apply {
                    // Original button has 12px inline padding and a 16px image.
                    point(r.left() + px(20.), r.center().y)
                } else {
                    r.center()
                }
            })
            .unwrap();
        if apply {
            snapshot(app, "danger");
            eprintln!("danger hit {} {}", f32::from(pos.x), f32::from(pos.y));
            send(
                app,
                window,
                MouseMoveEvent {
                    position: pos,
                    ..Default::default()
                },
            );
            settle(app, window, view, "text", warning);
            snapshot(app, "danger-hover");
        }
        press(app, window, MouseButton::Left, pos.x.into(), pos.y.into());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            settle(
                app,
                window,
                view,
                "value",
                "DROP TABLE netcatty_icons_probe",
            );
            if app.update(|cx| {
                let tree = semantic_state(view, cx).unwrap();
                find(&tree, tree.roots(), "text", warning).is_none()
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "drawer still open after {label}");
        }
        if apply {
            check(app, "confirmed", 0);
        } else {
            check(app, "cancelled", 1);
        }
    }
}

// Keep the existing guard above: this is called only from a fresh in-memory
// sample after successfully creating the disposable probe table.
fn table_actions(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    query: impl Fn(&mut HeadlessAppContext, &str),
    click: impl Fn(&mut HeadlessAppContext, &str),
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (toggle, begin, rollback, commit, truncate, drop_label, close) = if locale == "en" {
        (
            "Toggle Auto / Manual Transaction Mode",
            "Begin",
            "Rollback",
            "Commit",
            "Truncate Table",
            "Drop Object",
            "Close",
        )
    } else {
        (
            "切换自动 / 手动事务模式",
            "开启事务",
            "回滚",
            "提交",
            "清空表数据",
            "删除对象",
            "关闭",
        )
    };
    let table = "netcatty_icons_probe";
    let hit =
        |app: &mut HeadlessAppContext, label: &str, button: MouseButton, glyph: Option<&str>| {
            let pos = app
                .update_window(window, |_, w, cx| {
                    // The table button's accessible name includes a changing
                    // row estimate. Match its stable V1 title via the node ID.
                    let tree = semantic_state(view, cx).unwrap();
                    let native_id = find(&tree, tree.roots(), "title", label).map(|id| {
                        gpui_kit::ElementId::Name(
                            format!("plugin:{view}:{:p}:{id}", mount(view, cx).as_ptr()).into(),
                        )
                    });
                    let r = w
                        .elements()
                        .into_iter()
                        .filter(|e| {
                            e.label() == Some(label)
                                || native_id
                                    .as_ref()
                                    .is_some_and(|id| e.path().last() == Some(id))
                        })
                        .map(|e| e.bounds())
                        .max_by_key(|r| f32::from(r.bottom()) as i32)
                        .unwrap_or_else(|| panic!("missing button {label}"));
                    if glyph.is_some() {
                        point(r.left() + px(20.), r.center().y)
                    } else {
                        r.center()
                    }
                })
                .unwrap();
            if let Some(name) = glyph {
                send(
                    app,
                    window,
                    MouseMoveEvent {
                        position: pos,
                        ..Default::default()
                    },
                );
                settle(app, window, view, "title", label);
                eprintln!(
                    "preview hit {name} {} {}",
                    f32::from(pos.x),
                    f32::from(pos.y)
                );
                snapshot(app, name);
            }
            press(app, window, button, pos.x.into(), pos.y.into());
        };
    let count = |app: &mut HeadlessAppContext, label: &str, n: u8| {
        let from = if label.starts_with("exists") {
            "sqlite_master WHERE name='netcatty_icons_probe' AND type='table'"
        } else {
            table
        };
        query(
            app,
            &format!("SELECT '{label}:' || COUNT(*) AS probe FROM {from}"),
        );
        let marker = format!("{label}:{n}");
        settle(app, window, view, "text", &marker);
        eprintln!("preview read {marker}");
    };
    click(app, toggle);
    for (action, target, result, n) in [
        (rollback, "rollback", "rolledback", 0),
        (commit, "commit", "committed", 2),
    ] {
        settle(app, window, view, "title", begin);
        hit(app, begin, MouseButton::Left, None);
        settle(app, window, view, "title", action);
        query(app, "INSERT INTO netcatty_icons_probe VALUES (1), (2)");
        settle(app, window, view, "title", action);
        count(app, target, 2);
        hit(app, action, MouseButton::Left, None);
        settle(app, window, view, "title", begin);
        count(app, result, n);
    }
    click(app, toggle);
    for (label, preview, heading, cancelled, confirmed, left) in [
        (
            truncate,
            "truncate-confirm",
            "Truncate netcatty_icons_probe",
            "kept",
            "emptied",
            2,
        ),
        (
            drop_label,
            "drop-confirm",
            "Drop table netcatty_icons_probe",
            "existsKept",
            "existsDropped",
            1,
        ),
    ] {
        for apply in [false, true] {
            settle(app, window, view, "title", table);
            hit(app, table, MouseButton::Right, None);
            settle(app, window, view, "title", label);
            hit(app, label, MouseButton::Left, None);
            settle(app, window, view, "text", heading);
            let old = app.update(|cx| Arc::downgrade(&semantic_state(view, cx).unwrap()));
            hit(
                app,
                if apply { label } else { close },
                MouseButton::Left,
                apply.then_some(preview),
            );
            let end = Instant::now() + Duration::from_secs(6);
            loop {
                settle(app, window, view, "title", "Cmd/Ctrl + Enter");
                if old.upgrade().is_none()
                    && app.update(|cx| {
                        let tree = semantic_state(view, cx).unwrap();
                        find(&tree, tree.roots(), "text", heading).is_none()
                    })
                {
                    break;
                }
                assert!(
                    Instant::now() < end,
                    "preview remained mounted {heading} apply={apply}"
                );
            }
            if apply {
                count(app, confirmed, 0)
            } else {
                count(app, cancelled, left)
            }
        }
    }
    snapshot(app, "preview-return");
}
