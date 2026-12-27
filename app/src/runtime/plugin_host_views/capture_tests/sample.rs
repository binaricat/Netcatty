//! Run the original V1 query and inspect ordinary cells and drawings.
use super::*;

fn control(tree: &SemanticView, ids: &[Arc<str>], label: &str) -> Option<String> {
    ids.iter().find_map(|id| {
        let n = tree.node(id)?;
        if n.events.iter().any(|s| s == "click")
            && (n.props["title"] == label || find(tree, &n.children, "text", label).is_some())
        {
            Some(id.to_string())
        } else {
            control(tree, &n.children, label)
        }
    })
}

pub(super) fn run(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    storage: &std::path::Path,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
    exports: Option<
        &mut tokio::sync::mpsc::Receiver<netcatty_transport::plugin_host::PluginRequest>,
    >,
) {
    let click = |app: &mut HeadlessAppContext, label: &str| {
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let id =
                control(&tree, tree.roots(), label).unwrap_or_else(|| panic!("not found: {label}"));
            send_semantic(
                view,
                &mount(view, cx),
                json!({"type":"click","nodeId":id}),
                cx,
            )
        })
        .expect("send click");
    };
    click(app, "Cmd/Ctrl + Enter");
    settle(app, window, view, "text", "enterprise");
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        let mut values = Vec::new();
        let mut ids = tree.roots().to_vec();
        while let Some(id) = ids.pop() {
            let node = tree.node(&id).unwrap();
            if !node.text.is_empty() {
                values.push(node.text.as_str());
            }
            ids.extend_from_slice(&node.children);
        }
        values.reverse();
        for header in ["tier", "cnt", "revenue"] {
            assert!(values.contains(&header), "missing {header}: {values:?}");
        }
        for row in [["pro", "1", "239.49"], ["enterprise", "2", "239.49"]] {
            assert!(
                values.windows(3).any(|cells| cells == row),
                "missing {row:?}: {values:?}"
            );
        }
    });
    snapshot(app, "result");
    if std::env::var("NETCATTY_BASELINE_RESULT_FOCUS").as_deref() == Ok("1") {
        focus_result(app, window, view, snapshot);
        return;
    }
    if std::env::var("NETCATTY_BASELINE_CHART").as_deref() != Ok("1") {
        return;
    }
    let (chart, pin) = if locale == "en" {
        ("Chart", "Pin to BI Dashboard")
    } else {
        ("图表", "固定到 BI 看板")
    };
    click(app, chart);
    settle_together(app, window, view, "text", pin, &[("text", "enterprise")]);
    snapshot(app, "chart");
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        let mut ids = tree.roots().to_vec();
        let mut painted = 0;
        while let Some(id) = ids.pop() {
            let n = tree.node(&id).unwrap();
            if let Some(commands) = n.props["layout"]["drawing"].as_array() {
                painted += commands
                    .iter()
                    .filter(|c| c["kind"] == "fill" || c["kind"] == "dots")
                    .count();
            }
            ids.extend_from_slice(&n.children);
        }
        assert!(painted > 0, "chart did not render data");
    });
    let (filter, unpin) = if locale == "en" {
        ("Filter rows: enterprise", "Unpin from Dashboard")
    } else {
        ("筛选数据行: enterprise", "从看板取消固定")
    };
    // Press inside the actual first bar, through the native hit boxes.
    let width = app
        .update_window(window, |_, w, _| {
            w.activate_window();
            w.viewport_size().width
        })
        .unwrap();
    app.run_until_parked();
    let (x, y) = if width == px(760.) {
        (422., 640.)
    } else {
        (507., 566.)
    };
    context_menu::press(app, window, gpui_kit::MouseButton::Left, x, y);
    settle(app, window, view, "text", filter);
    snapshot(app, "filter");
    // The chart click lies over a sortable column after the page switch.
    // Park the pointer off the grid to match the Electron reference.
    context_menu::send(
        app,
        window,
        gpui_kit::MouseMoveEvent {
            position: gpui_kit::point(px(2.), px(2.)),
            ..Default::default()
        },
    );
    click(app, pin);
    settle(app, window, view, "tooltip", unpin);
    // The Electron reference was captured before the connection notice
    // expired. A late capture compares a different state, even with identical UI.
    let connected = if locale == "en" {
        "Connected"
    } else {
        "已连接"
    };
    let notice = format!("{connected}: Sample SQLite (SQLite 3.49.1)");
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        assert!(
            find(&tree, tree.roots(), "text", &notice).is_some(),
            "Connection notice missing before dashboard capture"
        );
        let pinned = if locale == "en" {
            "Pinned to BI Dashboard"
        } else {
            "已固定到 BI 看板"
        };
        let expected = format!("{notice} {pinned}: Query 1");
        let mut pending = tree.roots().to_vec();
        let mut matches = 0;
        while let Some(id) = pending.pop() {
            let node = tree.node(&id).unwrap();
            let layout = &node.props["layout"];
            if layout["role"] == "status" && layout["ariaLabel"] == expected {
                matches += 1;
            }
            pending.extend_from_slice(&node.children);
        }
        assert_eq!(
            matches, 1,
            "missing or duplicate current status announcement"
        );
    });
    snapshot(app, "dashboard");
    if std::env::var("NETCATTY_BASELINE_SCROLLBARS").as_deref() == Ok("1") {
        check_dashboard_scrollbar(app, window, view, unpin, &snapshot);
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let store: serde_json::Value =
            serde_json::from_slice(&std::fs::read(storage).unwrap()).unwrap();
        if let Some((_, record)) = store
            .as_object()
            .unwrap()
            .iter()
            .find(|(k, _)| k.starts_with("netcatty.database.bi.dashboards.v1."))
        {
            let record: serde_json::Value = serde_json::from_str(record.as_str().unwrap()).unwrap();
            let cards = record["cards"].as_array().expect("BI dashboard cards");
            assert_eq!(cards.len(), 1);
            assert!(cards[0]["sql"]
                .as_str()
                .unwrap()
                .starts_with("SELECT c.tier"));
            assert!(cards[0].get("result").is_none());
            break;
        }
        assert!(Instant::now() < deadline, "missing saved BI dashboard");
        app.run_until_parked();
        std::thread::sleep(Duration::from_millis(15));
    }

    if let Some(requests) = exports {
        // Select an isolated export path and validate the same binary chunks
        // as the shell. Never open a user save panel.
        for ext in ["svg", "png"] {
            click(app, &format!("Export {}", ext.to_uppercase()));
            let deadline = Instant::now() + Duration::from_secs(10);
            let request = loop {
                app.run_until_parked();
                if let Ok(request) = requests.try_recv() {
                    break request;
                }
                assert!(Instant::now() < deadline, "missing {ext} export");
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(request.method, "ui.saveFile");
            let opts = &request.args[0];
            assert!(opts["defaultName"]
                .as_str()
                .unwrap()
                .ends_with(&format!(".{ext}")));
            let size = opts["size"].as_u64().unwrap();
            assert!(size > 0 && opts.get("data").is_none());
            let output = tempfile::tempdir().unwrap();
            let destination = output.path().join(format!("export.{ext}"));
            let files = request.files.upgrade().unwrap();
            let (_, id) = files.prepare_picker().unwrap().selected(&destination).unwrap();
            let file = files.access(&id).unwrap();
            let transfer = file.begin_write(size).unwrap();
            request.respond(Ok(Some(json!({
                "cancelled":false,"handleId":id,"transfer":transfer,"size":size,"name":format!("export.{ext}")
            }))));
            while !destination.exists() {
                app.run_until_parked();
                if let Ok(chunk) = requests.try_recv() {
                    assert_eq!(chunk.method, "ui.writeFileHandle");
                    assert_eq!(chunk.args[0]["handleId"], id);
                    assert_eq!(chunk.args[0]["transfer"], transfer);
                    let result = file.chunk(&transfer, chunk.payload_bytes.as_deref());
                    chunk.respond_bytes(result);
                }
                assert!(Instant::now() < deadline, "unfinished {ext} export");
                std::thread::sleep(Duration::from_millis(10));
            }
            let bytes = std::fs::read(&destination).unwrap();
            assert_eq!(bytes.len() as u64, size);
            if ext == "png" {
                let image =
                    ::image::load_from_memory_with_format(&bytes, ::image::ImageFormat::Png)
                        .unwrap()
                        .into_rgba8();
                assert!(image.width() >= 300 && image.height() >= 120);
                let bg = image.get_pixel(0, 0);
                assert!(image.pixels().filter(|p| *p != bg).count() > 1000);
                // The sample uses a 300px chart with a left and right title.
                // Both must survive PNG encoding, including the 1x size retry.
                let scale = image.height() / 300;
                assert!(matches!(scale, 1 | 2));
                // The first grid interval starts at x=64, before any
                // bars. Check both ink and blank pixels at either scale.
                let dashed = (0..image.height()).any(|y| {
                    let ink = |x: u32| image.get_pixel(x * scale, y) != bg;
                    (64..74).all(|x| ink(x) == ((x - 64) % 5 < 2))
                });
                assert!(dashed, "missing two-on, three-off grid in exported PNG");
                for x in [0, image.width() - 16 * scale] {
                    let ink = (105 * scale..165 * scale)
                        .filter(|&y| (x..x + 16 * scale).any(|xx| image.get_pixel(xx, y) != bg))
                        .count();
                    assert!(ink >= 10 * scale as usize, "missing vertical label at {x}");
                }
            } else {
                let svg = std::str::from_utf8(&bytes).unwrap();
                assert!(svg.contains(r#"stroke-dasharray="2 3""#));
                assert!(svg.contains("rotate(-90 14 ") && svg.contains("rotate(90 "));
                assert!(
                    svg.contains("<svg") && svg.contains("<polygon") && svg.contains("enterprise")
                );
            }
            let dir = PathBuf::from(std::env::var_os("NETCATTY_BASELINE_OUT").unwrap());
            let width = std::env::var("NETCATTY_BASELINE_WIDTH").unwrap();
            let theme = std::env::var("NETCATTY_BASELINE_THEME").unwrap();
            std::fs::write(
                dir.join(format!("export-{width}-{theme}-{locale}.{ext}")),
                bytes,
            )
            .unwrap();
            files.close(&id);
        }
    }
}

fn focus_result(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    use super::context_menu::{press, send};
    use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke, MouseButton};
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    press(app, window, MouseButton::Left, 305., 399.);
    send(
        app,
        window,
        gpui_kit::MouseMoveEvent {
            position: gpui_kit::point(px(2.), px(2.)),
            ..Default::default()
        },
    );
    settle(app, window, view, "text", "enterprise");
    for (i, name) in [
        "tab",
        "tab",
        "tab",
        "tab",
        "tab",
        "shift-tab",
        "shift-tab",
        "shift-tab",
        "shift-tab",
        "shift-tab",
    ]
    .into_iter()
    .enumerate()
    {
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
        settle(app, window, view, "text", "enterprise");
        match i {
            3 => snapshot(app, "result-field"),
            4 => snapshot(app, "result-export"),
            5 => snapshot(app, "result-back"),
            9 => snapshot(app, "result-start"),
            _ => {}
        }
    }
}

// Exercise both the originating container and its narrower thumb. A CSS
// change must not remount the native viewport or reset a drag in progress.
fn check_dashboard_scrollbar(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    unpin: &str,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    use super::context_menu::send;
    use gpui_kit::{point, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

    let width = app
        .update_window(window, |_, w, _| w.viewport_size().width)
        .unwrap();
    let scan = |app: &mut HeadlessAppContext| {
        let image = app.capture_screenshot(window).unwrap();
        // Sample the middle of the 6px gutter on the 2x surface. Its
        // neighboring 8px padding uses the same surface background.
        let x = image.width() - 6;
        (160..550)
            .filter(|y| image.get_pixel(x, y * 2) != image.get_pixel(x - 14, y * 2))
            .collect::<Vec<_>>()
    };
    assert!(scan(app).is_empty(), "thumb visible at rest");
    let start = point(width - px(3.), px(200.));
    let end = point(start.x, px(300.));
    let move_to = |app: &mut HeadlessAppContext, position, pressed_button| {
        send(
            app,
            window,
            MouseMoveEvent {
                position,
                pressed_button,
                ..Default::default()
            },
        );
        settle(app, window, view, "tooltip", unpin);
    };
    move_to(app, point(width - px(12.), start.y), None);
    snapshot(app, "scroll-enter");
    assert!(scan(app).is_empty(), "thumb visible on container hover");
    move_to(app, start, None);
    snapshot(app, "scroll-thumb");
    assert!(scan(app).contains(&200), "missing thumb on direct hover");
    let button = MouseButton::Left;
    send(
        app,
        window,
        MouseDownEvent {
            position: start,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    move_to(app, end, Some(button));
    send(
        app,
        window,
        MouseUpEvent {
            position: end,
            button,
            click_count: 1,
            ..Default::default()
        },
    );
    settle(app, window, view, "tooltip", unpin);
    snapshot(app, "scroll-drag");
    let dragged = scan(app);
    assert!(
        !dragged.contains(&200) && dragged.contains(&300),
        "thumb did not move"
    );
    move_to(app, point(px(2.), px(2.)), None);
    snapshot(app, "scroll-leave");
    assert!(scan(app).is_empty(), "thumb visible after mouse leave");
    move_to(app, end, None);
    assert_eq!(scan(app), dragged, "hover reset the scroll offset");
}
