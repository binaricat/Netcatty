//! Recover a pinned AI chart in a new process with no model or old plugin
//! worker. Only the previous process's disposable installation is shared.
use super::*;
use gpui_kit::{test::TestQueryExt, MouseButton};
use std::path::Path;

pub(super) fn seed(root: &Path, package: &Path) -> PathBuf {
    let case = if std::env::var("NETCATTY_BI_SEED_MODEL").as_deref() == Ok("qwen") {
        "local_qwen_with_sample_database"
    } else {
        "sqlite_bi_in_a_gpui_window"
    };
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--nocapture",
            "--exact",
            &format!("chrome::plugins::assistant::tests::{case}"),
        ])
        .env("NETCATTY_DATABASE_NCPKG", package)
        .env("NETCATTY_TEST_BI_SAVE_PARENT", root)
        .output()
        .unwrap();
    let trace = String::from_utf8_lossy(&result.stderr);
    eprintln!("{trace}");
    assert!(
        result.status.success()
            && trace.contains("Shared Catty BI verified and released")
            && String::from_utf8_lossy(&result.stdout).contains("test result: ok. 1 passed;")
    );
    let mut items = std::fs::read_dir(root).unwrap();
    let profile = items.next().unwrap().unwrap().path();
    assert!(items.next().is_none());
    profile.join("plugins")
}

fn read_cards(path: &Path) -> serde_json::Value {
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let connections: serde_json::Value =
        serde_json::from_str(data["netcatty.database.connections.v1"].as_str().unwrap()).unwrap();
    assert_eq!(connections.as_array().unwrap().len(), 1);
    let conn = &connections[0];
    assert_eq!(conn["sqliteMode"], "demo");
    let id = conn["id"].as_str().unwrap();
    let key = format!("netcatty.database.bi.dashboards.v1.{id}");
    let mut record: serde_json::Value =
        serde_json::from_str(data[&key].as_str().expect("dashboard for saved connection")).unwrap();
    assert_eq!(record["connectionId"], id);
    record["cards"].take()
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    storage: &Path,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    let cards = read_cards(storage);
    assert_eq!(cards.as_array().unwrap().len(), 1);
    let title = cards[0]["title"].as_str().unwrap();
    assert!(!title.trim().is_empty());
    assert!(cards[0].get("result").is_none());
    let (launch, tools, menu, unpin, remove, empty) = if locale == "en" {
        (
            "Launch Sample SQLite",
            "Tools",
            "BI Dashboard",
            "Unpin from Dashboard",
            "Remove",
            "Pin any chart from Catty Agent Chat",
        )
    } else {
        (
            "启动示例 SQLite",
            "工具",
            "BI 看板",
            "从看板取消固定",
            "移除",
            "从 Catty Agent 对话或 SQL 查询结果",
        )
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    let press = |app: &mut HeadlessAppContext, label: &str| {
        let pos = app
            .update_window(window, |_, w, _| {
                let buttons = w.elements();
                buttons
                    .iter()
                    .find(|b| {
                        b.label().is_some_and(|text| {
                            text == label || (label == launch && text.starts_with(label))
                        })
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "missing {label}: {:?}",
                            buttons.iter().filter_map(|b| b.label()).collect::<Vec<_>>()
                        )
                    })
                    .bounds()
                    .center()
            })
            .unwrap();
        eprintln!("click {label} at {pos:?}");
        context_menu::press(app, window, MouseButton::Left, pos.x.into(), pos.y.into());
    };
    settle_together(
        app,
        window,
        view,
        "title",
        launch,
        &[("text", "Sample SQLite")],
    );
    press(app, launch);
    settle_together(
        app,
        window,
        view,
        "title",
        "Cmd/Ctrl + Enter",
        &[("text", "customers"), ("text", "orders")],
    );
    snapshot(app, "connected");
    // Between the AI request and the first dashboard open, change only
    // this process's in-memory demo. A cached chart still reports 2, not 4.
    let editor = app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        let mut ids = tree.roots().to_vec();
        while let Some(id) = ids.pop() {
            let node = tree.node(&id).unwrap();
            if node.kind == "Textarea"
                && node.props["readOnly"] != true
                && node.props["disabled"] != true
                && node.events.iter().any(|e| e == "change")
            {
                return id;
            }
            ids.extend_from_slice(&node.children);
        }
        panic!("no demo SQL editor");
    });
    let insert = "INSERT INTO customers(name,email,tier) VALUES ('One','one@example.invalid','enterprise'), ('Two','two@example.invalid','enterprise')";
    let event = |app: &mut HeadlessAppContext, body| {
        app.update(|cx| send_semantic(view, &mount(view, cx), body, cx))
            .unwrap()
    };
    event(
        app,
        json!({"type":"input","nodeId":editor.as_ref(),"value":insert}),
    );
    settle(app, window, view, "value", insert);
    let run = settle(app, window, view, "title", "Cmd/Ctrl + Enter");
    event(app, json!({"type":"click","nodeId":run}));
    settle(app, window, view, "textPrefix", "INSERT · 2 rows affected");
    snapshot(app, "changed");
    eprintln!("two new demo customers inserted before opening dashboard");
    press(app, tools);
    settle(app, window, view, "text", menu);
    snapshot(app, "tools");
    press(app, menu);
    settle_together(
        app,
        window,
        view,
        "tooltip",
        unpin,
        &[("text", title), ("text", "enterprise"), ("text", "pro")],
    );
    snapshot(app, "restored");
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        let mut ids = tree.roots().to_vec();
        let mut cells = vec![];
        let mut painted = 0;
        while let Some(id) = ids.pop() {
            let node = tree.node(&id).unwrap();
            if !node.text.is_empty() {
                cells.push(node.text.as_str());
            }
            if let Some(commands) = node.props["layout"]["drawing"].as_array() {
                painted += commands
                    .iter()
                    .filter(|c| c["kind"] == "fill" || c["kind"] == "dots")
                    .count();
            }
            ids.extend(node.children.iter().rev().cloned());
        }
        assert!(painted > 0, "no chart");
        for row in [["enterprise", "4"], ["pro", "1"]] {
            assert!(
                cells.windows(2).any(|r| r == row),
                "missing {row:?} in {cells:?}"
            );
        }
        eprintln!("restored {title:?} with enterprise 4, pro 1 and {painted} chart primitives");
    });
    let saved = read_cards(storage);
    assert_eq!(saved.as_array().unwrap().len(), 1);
    for key in ["id", "title", "sql"] {
        assert_eq!(saved[0][key], cards[0][key]);
    }
    assert!(saved[0].get("result").is_none());
    cross_filter(app, window, view, unpin, snapshot);
    press(app, remove);
    settle(app, window, view, "textPrefix", empty);
    snapshot(app, "unpinned");
    let deadline = Instant::now() + Duration::from_secs(5);
    while read_cards(storage) != json!([]) {
        assert!(Instant::now() < deadline, "card still pinned");
        app.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!("verified unpin in isolated storage");
}

// Locate the smaller green slice in the painted card, independent of
// chart events and SDK layout. Exclude the explorer and the result grid.
// Tiny patches such as the legend, status and text are not valid targets.
fn pro_slice(app: &mut HeadlessAppContext, window: AnyWindowHandle) -> (f32, f32) {
    let image = app.capture_screenshot(window).unwrap();
    let mut best = (0, 0, 0);
    for y in 330..1100 {
        let mut run = 0;
        for x in 590..image.width() - 40 {
            let [r, g, b, _] = image.get_pixel(x, y).0;
            if r < 60 && g > 130 && b > 80 && g > b && b < 170 {
                run += 1;
                if run > best.0 {
                    best = (run, x - run / 2, y);
                }
            } else {
                run = 0;
            }
        }
    }
    assert!(best.0 > 55, "missing pro slice: {best:?}");
    (best.1 as f32 / 2., best.2 as f32 / 2.)
}

fn cross_filter(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    unpin: &str,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    use gpui_kit::{point, ScrollDelta, ScrollEvent};
    let scroll = |app: &mut HeadlessAppContext, y: f32| {
        context_menu::send(
            app,
            window,
            ScrollEvent {
                position: point(px(464.), px(400.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(y))),
                ..Default::default()
            },
        );
        settle(app, window, view, "tooltip", unpin);
    };
    let before = pro_slice(app, window);
    scroll(app, -520.);
    snapshot(app, "scrolled");
    let after = pro_slice(app, window);
    eprintln!("pro slice {before:?} -> {after:?}");
    assert!(before.1 > after.1 + 40., "chart did not scroll");
    context_menu::press(app, window, MouseButton::Left, after.0, after.1);
    settle_together(app, window, view, "text", "1/2", &[("text", "pro")]);
    snapshot(app, "filtered");
    let (x, y) = pro_slice(app, window);
    context_menu::press(app, window, MouseButton::Left, x, y);
    settle_together(app, window, view, "text", "enterprise", &[("text", "pro")]);
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        assert!(find(&tree, tree.roots(), "text", "1/2").is_none());
    });
    scroll(app, 520.);
    eprintln!("restored chart filtered by slice and cleared");
}
