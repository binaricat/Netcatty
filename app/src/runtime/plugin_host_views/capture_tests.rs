//! Isolated, native Metal snapshots of the plugin viewport. No system screen capture.
mod bi_restart;
mod checkboxes;
mod context_menu;
mod database_icons;
mod database_layers;
mod draft;
mod drawing;
mod er;
mod fleet;
mod graph_keyboard;
mod ime;
mod live_locale;
mod picker;
mod picker_keys;
mod resize;
mod sample;
mod search;
mod synthetic;
mod uri;
mod virtual_window;
mod welcome_a11y;
use super::*;
use crate::chrome::plugins::semantic_renderer;
use crate::tokio_bridge::TokioRuntime;
use gpui_kit::{
    div, prelude::*, px, size, test::TestWindowExt, AnyWindowHandle, HeadlessAppContext, Window,
};
use netcatty_transport::traits::PluginHostService;
use netcatty_ui::prelude::UiTokens;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

struct Viewport {
    id: String,
    tokens: UiTokens,
}

impl Render for Viewport {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = semantic_state(&self.id, cx)
            .map(|tree| semantic_renderer::render(&self.id, &tree, &self.tokens, window, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(self.tokens.background)
            .text_color(self.tokens.foreground)
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .when(cx.has_global::<search::Recorder>(), |el| {
                el.capture_key_up(|e, w, cx| search::key(&e.keystroke, "keyup", w, cx))
            })
            .children(content)
    }
}

fn find(v: &SemanticView, ids: &[Arc<str>], prop: &str, value: &str) -> Option<String> {
    ids.iter().find_map(|id| {
        let node = v.node(id)?;
        if (prop == "text" && node.text == value)
            || (prop == "textPrefix" && node.text.starts_with(value))
            || (prop == "tooltip" && node.props["layout"]["tooltip"] == value)
            || node.props[prop] == value
        {
            Some(id.to_string())
        } else {
            find(v, &node.children, prop, value)
        }
    })
}

fn settle(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    prop: &str,
    value: &str,
) -> String {
    settle_together(app, window, view, prop, value, &[])
}

// Check related controls in the same three stable frames. Waiting twice for
// the same paint ages transient notices and can mix two different trees.
fn settle_together(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    prop: &str,
    value: &str,
    also: &[(&str, &str)],
) -> String {
    let end = Instant::now() + Duration::from_secs(15);
    let mut stable = 0;
    let mut previous = None;
    loop {
        app.run_until_parked();
        app.update_window(window, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        })
        .unwrap();
        let tree = app.update(|cx| {
            if let HostDrawnPageStatus::Error(error) = render_state(view, cx) {
                panic!("{error}");
            }
            let state = &cx.global::<HostViewRegistry>().views[view];
            assert!(state.session.is_some() || state.semantic.is_none());
            if state.images.values().any(Option::is_none) {
                return None;
            }
            state.semantic.clone()
        });
        if let Some(tree) = tree {
            if let Some(id) = find(&tree, tree.roots(), prop, value).filter(|_| {
                also.iter().all(|(key, text)| find(&tree, tree.roots(), key, text).is_some())
            }) {
                if previous
                    .as_ref()
                    .is_some_and(|last| Arc::ptr_eq(last, &tree))
                {
                    stable += 1;
                    if stable >= 3 {
                        return id;
                    }
                } else {
                    stable = 0;
                }
                previous = Some(tree);
            }
        }
        assert!(Instant::now() < end, "timeout waiting for {view} / {value} / {also:?}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

// Send platform events through the rendered hitboxes, including off-target
// movement while the pressed element owns pointer capture.
fn graph_gestures(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    interrupt: bool,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    use gpui_kit::{
        point, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta,
        ScrollEvent,
    };
    fn send(app: &mut HeadlessAppContext, win: AnyWindowHandle, e: impl InputEvent) {
        app.update_window(win, |_, w, cx| w.dispatch_event(e.to_platform_input(), cx))
            .unwrap();
        app.run_until_parked();
    }
    // After the 1.2x zoom, scroll back around the same centre.
    let center = point(px(320.), px(184.));
    send(
        app,
        window,
        ScrollEvent {
            position: center,
            delta: ScrollDelta::Pixels(point(px(0.), px(-1.2_f32.ln() / 0.0016))),
            ..Default::default()
        },
    );
    settle(app, window, view, "text", "87%");
    let press = |app: &mut HeadlessAppContext, position| {
        send(
            app,
            window,
            MouseMoveEvent {
                position,
                ..Default::default()
            },
        );
        send(
            app,
            window,
            MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            },
        );
    };
    let release = |app: &mut HeadlessAppContext, position| {
        send(
            app,
            window,
            MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            },
        );
    };
    let keyboard = !interrupt && std::env::var("NETCATTY_GRAPH_KEYBOARD").as_deref() == Ok("1");
    if keyboard {
        app.update_window(window, |_, w, _| w.activate_window()).unwrap();
        app.run_until_parked();
    }
    let a = point(px(282.), px(103.));
    press(app, a);
    release(app, a);
    settle(app, window, view, "text", "LINK");
    if !interrupt {
        snapshot(app, "selected");
    }
    if keyboard {
        graph_keyboard::replay(app, window, view, snapshot);
        return;
    }
    press(app, a);
    let destination = point(px(357.), px(70.));
    send(
        app,
        window,
        MouseMoveEvent {
            position: destination,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        },
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.run_until_parked();
        app.update_window(window, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        })
        .unwrap();
        let img = app.capture_screenshot(window).unwrap();
        let red = |x, y| {
            let [r, g, b, _] = img.get_pixel(x, y).0;
            r.saturating_sub(g) > 50 && r.saturating_sub(b) > 40
        };
        if red(714, 140) && !red(564, 206) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "dragged node did not reach the pointer"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    if interrupt {
        assert!(app
            .update_window(window, |_, w, _| w.captured_hitbox().is_some())
            .unwrap());
        return;
    }
    release(app, destination);
    assert!(app
        .update_window(window, |_, w, _| w.captured_hitbox().is_none())
        .unwrap());
}

fn connection_forms(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    width: u32,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    use gpui_kit::{point, InputEvent, ScrollDelta, ScrollEvent};
    let (graph, relational, back, test, close) = if locale == "zh-CN" {
        ("图数据库与向量", "关系型", "返回", "测试连接", "关闭")
    } else {
        (
            "Graph & AI",
            "Relational",
            "Back",
            "Test Connection",
            "Close",
        )
    };
    let click = |app: &mut HeadlessAppContext, title: &str| {
        let id = settle(app, window, view, "title", title);
        app.update(|cx| {
            let generation = mount(view, cx);
            send_semantic(view, &generation, json!({"type":"click","nodeId":id}), cx)
        })
        .expect("send form click");
    };
    for (tab, engine, port, category, form) in [
        (graph, "Neo4j", "7687", "graph-tab", "neo4j"),
        (
            relational,
            "PostgreSQL",
            "5432",
            "relational-tab",
            "postgres",
        ),
    ] {
        click(app, tab);
        settle(app, window, view, "title", engine);
        snapshot(app, category);
        click(app, engine);
        settle(app, window, view, "value", port);
        settle(app, window, view, "title", test);
        snapshot(app, form);
        // A real scroll must reach the fields below the fold.
        let event = ScrollEvent {
            position: point(px(width as f32 - 180.), px(390.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-1200.))),
            ..Default::default()
        };
        app.update_window(window, |_, w, cx| {
            w.dispatch_event(event.to_platform_input(), cx)
        })
        .unwrap();
        settle(app, window, view, "value", port);
        snapshot(app, &format!("{form}-bottom"));
        click(app, back);
    }
    click(app, close);
}

#[::core::prelude::v1::test]
#[ignore = "requires source test packages and a capture destination"]
fn native_plugin_viewport() {
    capture_viewport(false);
}

fn capture_viewport(resize_columns: bool) {
    capture_scenario(resize_columns, false);
}

fn capture_scenario(resize_columns: bool, checkboxes: bool) {
    let name = std::env::var("NETCATTY_BASELINE_PLUGIN").unwrap();
    let locale = std::env::var("NETCATTY_BASELINE_LOCALE").unwrap_or_else(|_| "en".into());
    // Check actual plugin text in both states. A localized manifest or host
    // setting alone cannot prove that the original source changed languages.
    let (button, dialog) = match (name.as_str(), locale.as_str()) {
        ("ridge" | "orbit", "en") => ("Ready 1x", "Hover 1x"),
        ("virtual", "en") => ("Schedule", "Calendar ready"),
        ("typography", "en") => ("Swap", "Updated"),
        ("graph", "zh-CN") => ("放大", "104%"),
        ("graph", "en") => ("Zoom in", "104%"),
        ("database", "en") => ("New Connection", "Select Database Engine"),
        ("database", "zh-CN") => ("新建连接", "选择数据库引擎"),
        ("monitor", "en") => ("New Panel", "Panel Name"),
        ("monitor", "zh-CN") => ("新建面板", "面板名称"),
        _ => panic!("unknown plugin fixture or language"),
    };
    let suffix = if locale == "en" { "" } else { "-zh-CN" };
    let width: u32 = std::env::var("NETCATTY_BASELINE_WIDTH")
        .unwrap()
        .parse()
        .unwrap();
    let height = if name == "graph" {
        assert_eq!(width, 640);
        368
    } else {
        assert!(matches!(width, 760 | 1100));
        760
    };
    let theme = std::env::var("NETCATTY_BASELINE_THEME").unwrap();
    // Resolve the actual product presets, including readable accent foregrounds.
    use crate::theme::{resolve_ui_theme, AccentMode, NetcattyTokens, ResolvedThemeMode};
    let (mode, preset) = match theme.as_str() {
        "light" => (ResolvedThemeMode::Light, "snow"),
        "dark" => (ResolvedThemeMode::Dark, "midnight"),
        _ => panic!("unknown theme"),
    };
    let tokens = crate::ui_bridge::to_ui_tokens(&NetcattyTokens::from_preset(
        mode,
        resolve_ui_theme(mode, preset),
        AccentMode::Theme,
        "",
    ));
    let pkg = PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap())
        .join(format!("{name}.ncpkg"));
    let output = PathBuf::from(std::env::var_os("NETCATTY_BASELINE_OUT").unwrap());
    let root = tempfile::tempdir().unwrap();
    let restart = name == "database" && std::env::var("NETCATTY_BI_RESTART").as_deref() == Ok("1");
    let plugins = if restart {
        bi_restart::seed(root.path(), &pkg)
    } else {
        root.path().join("plugins")
    };
    let host = Arc::new(DefaultPluginHostService::new(plugins.clone()));
    crate::assets::register_canvas_fonts();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    // The real package worker wakes this test scheduler from another thread.
    app.allow_parking();
    let runtime = app.update(|cx| {
        gpui_kit::init(cx);
        // Freeze transition progress only in this isolated screenshot app.
        // The scrollbar otherwise samples wall time during a wheel replay.
        cx.set_reduce_motion(true);
        TokioRuntime::init(cx);
        let messages = netcatty_ui::i18n::Messages::for_locale(&locale);
        assert_eq!(messages.locale(), locale);
        cx.set_global(messages);
        cx.set_global(HostViewRegistry {
            service: Some(host.clone()),
            ..Default::default()
        });
        TokioRuntime::handle(cx)
    });
    host.set_tokio_handle(runtime.clone());
    // Workers capture their request sink at activation.
    let mut exports = (std::env::var("NETCATTY_BASELINE_EXPORT").as_deref() == Ok("1"))
        .then(|| host.plugin_requests());
    app.update(|cx| update_environment(tokens, ".SystemUIFont".into(), cx));
    let fleet = name == "monitor" && std::env::var("NETCATTY_BASELINE_FLEET").as_deref() == Ok("1");
    if checkboxes {
        assert!(fleet || name == "database");
    }
    if resize_columns {
        assert!(
            fleet && locale == "en" && width == 1100,
            "expected the 1100px English Fleet fixture"
        );
    }
    let search = fleet && std::env::var("NETCATTY_BASELINE_SEARCH").as_deref() == Ok("1");
    if search {
        app.update(search::install);
    }
    let plugin = runtime.block_on(async {
        if restart {
            let mut entries = host.list_installed().await.unwrap();
            assert_eq!(entries.len(), 1);
            let entry = entries.pop().unwrap();
            assert!(entry.enabled);
            assert_eq!(entry.id, "com.binaricat.netcatty-database");
            assert_eq!(entry.version, "0.3.6");
            return entry.id;
        }
        let entry = host.install_ncpkg(&pkg).await.unwrap();
        if fleet {
            let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
            host.set_permission_mode(&entry.id, "storage", "allow", &policy.policy_revision).unwrap();
        }
        host.set_enabled(&entry.id, true).await.unwrap();
        entry.id
    });
    let view = host
        .vault_page_views()
        .unwrap()
        .into_iter()
        .find(|page| page.plugin_id == plugin)
        .unwrap()
        .view_id;
    app.update(|cx| ensure_view(&plugin, &view, cx));
    let window: AnyWindowHandle = app
        .open_window(size(px(width as f32), px(height as f32)), |_, cx| {
            cx.new(|_| Viewport {
                id: view.clone(),
                tokens,
            })
        })
        .unwrap()
        .into();
    // Compare actual glyph advances against the Electron viewport.
    let advance = app
        .update_window(window, |_, w, _| {
            let mut style = w.text_style();
            style.font_family = ".SystemUIFont".into();
            style.font_weight = gpui_kit::FontWeight::NORMAL;
            let label = "Query History";
            w.text_system()
                .shape_line(label.into(), px(12.), &[style.to_run(label.len())], None)
                .width
        })
        .unwrap();
    std::fs::write(
        output.join(format!("{name}-{width}-{theme}{suffix}.advance")),
        f32::from(advance).to_string(),
    )
    .unwrap();
    // Do not let PNG compression age transient UI between input events.
    // Join the previous encoder before dispatching another full-size frame.
    let encoder = std::cell::Cell::new(None::<std::thread::JoinHandle<()>>);
    let snapshot = |app: &mut HeadlessAppContext, stage: &str| {
        let image = app.capture_screenshot(window).unwrap();
        assert_eq!(image.dimensions(), (width * 2, height * 2));
        assert!(
            image.pixels().any(|p| p != image.get_pixel(0, 0)),
            "empty screenshot"
        );
        use image::{
            codecs::png::{CompressionType, FilterType, PngEncoder},
            ImageEncoder,
        };
        let file = std::io::BufWriter::new(
            std::fs::File::create(
                output.join(format!("{name}-{stage}-{width}-{theme}{suffix}.png")),
            )
            .unwrap(),
        );
        if let Some(previous) = encoder.take() {
            previous.join().unwrap();
        }
        encoder.set(Some(std::thread::spawn(move || {
            PngEncoder::new_with_quality(file, CompressionType::Fast, FilterType::Sub)
                .write_image(
                    image.as_raw(),
                    image.width(),
                    image.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
        })));
    };
    let stress = name == "graph" && std::env::var("NETCATTY_GRAPH_CYCLES").as_deref() == Ok("1");
    let rounds = if stress { 100 } else { 1 };
    let mut replay = |round: usize| {
        if round > 1 {
            app.update(|cx| ensure_view(&plugin, &view, cx));
        }
        if matches!(name.as_str(), "ridge" | "orbit") {
            drawing::replay(&mut app, window, &view, width, &snapshot);
            return false;
        }
        let id = settle(&mut app, window, &view, "title", button);
        if round == 1 {
            snapshot(&mut app, "home");
            if restart {
                let storage = plugins.join("data").join(&plugin).join("storage.json");
                bi_restart::replay(&mut app, window, &view, &locale, &storage, &snapshot);
                return false;
            }
            if name == "database" && std::env::var("NETCATTY_BASELINE_SYNTHETIC").as_deref() == Ok("1") {
                synthetic::replay(&mut app, window, &view, &locale, &snapshot);
                return false;
            }
            if name == "database" && std::env::var("NETCATTY_DB_LAYERS").as_deref() == Ok("1") {
                database_layers::replay(&mut app, window, &view, &locale, &snapshot);
                return false;
            }
            if name == "database" && std::env::var("NETCATTY_PICKER_KEYS").as_deref() == Ok("1") {
                picker_keys::replay(&mut app, window, &view, &id, &locale, &snapshot);
                return false;
            }
            if name == "database" && std::env::var("NETCATTY_DB_ICONS").as_deref() == Ok("1") {
                database_icons::replay(&mut app, window, &view, &locale, &snapshot);
                return false;
            }
            if name == "database" && std::env::var("NETCATTY_WELCOME_A11Y").as_deref() == Ok("1") {
                welcome_a11y::observe(
                    &mut app,
                    window,
                    &view,
                    output.join(format!("welcome-{width}-{theme}{suffix}.json")),
                );
                return false;
            }
            if search {
                search::replay(&mut app, window, &view, &locale, "home", |_| unreachable!());
            }
            if fleet {
                let storage = root.path().join("plugins/data").join(&plugin).join("storage.json");
                fleet::run(
                    &mut app,
                    window,
                    &view,
                    &locale,
                    &storage,
                    resize_columns,
                    |app, stage| {
                        snapshot(app, stage);
                        if checkboxes && stage == "widgets" {
                            checkboxes::monitor(app, window, &view, &locale, width, &snapshot);
                        }
                    },
                );
                return false;
            }
            if name == "monitor"
                && std::env::var("NETCATTY_BASELINE_SPLITTER").as_deref() == Ok("1")
            {
                use gpui_kit::{point, InputEvent, MouseMoveEvent};
                // Headless windows open unfocused. The host suppresses hover
                // traffic to parked surfaces until activation.
                app.update_window(window, |_, w, _| w.activate_window())
                    .unwrap();
                app.run_until_parked();
                // Check both edges of the expanded hit area from the painted output.
                // A hover must leave the original 1px divider in the same column.
                for x in [222, 220, 221, 224, 227, 228] {
                    app.update_window(window, |_, w, cx| {
                        let event = MouseMoveEvent {
                            position: point(px(x as f32), px(380.)),
                            ..Default::default()
                        };
                        w.dispatch_event(event.to_platform_input(), cx);
                    })
                    .unwrap();
                    settle(&mut app, window, &view, "title", button);
                    snapshot(&mut app, &format!("splitter-{x}"));
                }
            }
        }
        if name == "graph" {
            settle(&mut app, window, &view, "text", "87%");
            if round == 1 {
                snapshot(&mut app, "fit");
            }
        }
        let generation = app.update(|cx| mount(&view, cx));
        if name == "database" && std::env::var("NETCATTY_BASELINE_TOOLS").as_deref() == Ok("1") {
            let (trigger, first, last) = if locale == "en" {
                ("Workbench Tools", "Query History", "Export Connections")
            } else {
                ("工作台工具", "查询历史", "导出连接")
            };
            let button = settle(&mut app, window, &view, "title", trigger);
            app.update(|cx| {
                send_semantic(
                    &view,
                    &generation,
                    json!({"type":"click","nodeId":button}),
                    cx,
                )
            })
            .expect("open menu");
            settle(&mut app, window, &view, "text", first);
            settle(&mut app, window, &view, "text", last);
            let history = settle(&mut app, window, &view, "title", first);
            snapshot(&mut app, "tools");
            let click = |app: &mut HeadlessAppContext, id: String| {
                app.update(|cx| {
                    send_semantic(&view, &generation, json!({"type":"click","nodeId":id}), cx)
                })
                .expect("activate history control");
            };
            click(&mut app, history);
            let (empty, close) = if locale == "en" {
                ("No results", "Close")
            } else {
                ("暂无结果", "关闭")
            };
            settle(&mut app, window, &view, "text", empty);
            let dismiss = settle(&mut app, window, &view, "title", close);
            snapshot(&mut app, "history");
            click(&mut app, dismiss);
            settle(&mut app, window, &view, "title", trigger);
            app.update(|cx| {
                let tree = semantic_state(&view, cx).unwrap();
                assert!(find(&tree, tree.roots(), "text", empty).is_none());
                assert!(find(&tree, tree.roots(), "title", close).is_none());
            });
            snapshot(&mut app, "restored");
            return false;
        }
        let menu = std::env::var("NETCATTY_BASELINE_CONTEXT").as_deref() == Ok("1");
        let chart = std::env::var("NETCATTY_BASELINE_CHART").as_deref() == Ok("1");
        let diagram = std::env::var("NETCATTY_BASELINE_ER").as_deref() == Ok("1");
        if name == "database"
            && (menu
                || chart
                || diagram
                || std::env::var("NETCATTY_BASELINE_SAMPLE").as_deref() == Ok("1"))
        {
            let (launch, ready) = if locale == "en" {
                ("Launch Sample SQLite", "Ready")
            } else {
                ("启动示例 SQLite", "就绪")
            };
            let card = settle(&mut app, window, &view, "title", launch);
            app.update(|cx| {
                send_semantic(
                    &view,
                    &generation,
                    json!({"type":"click","nodeId":card}),
                    cx,
                )
            })
            .expect("launch sample");
            // All table names must be present in the same stable tree. Waiting
            // for each individually consumed the lifetime of the connection toast.
            settle_together(
                &mut app,
                window,
                &view,
                "text",
                ready,
                &[("text", "customers"), ("text", "orders"), ("text", "products")],
            );
            if menu {
                snapshot(&mut app, "connected");
                context_menu::replay(&mut app, window, &view, &locale, snapshot);
                return false;
            }
            if diagram {
                er::replay(&mut app, window, &view, &locale, &snapshot);
                return false;
            }
            let editor = app.update(|cx| {
                let tree = semantic_state(&view, cx).unwrap();
                let mut ids = tree.roots().to_vec();
                while let Some(id) = ids.pop() {
                    let node = tree.node(&id).unwrap();
                    if node.kind == "Textarea"
                        && node.props["value"].as_str().is_some_and(|v| {
                            v.trim() == "-- Connected to Sample SQLite (SQLite 3.49.1)"
                        })
                    {
                        return id.to_string();
                    }
                    ids.extend_from_slice(&node.children);
                }
                panic!("missing query field");
            });
            snapshot(&mut app, "connected");
            let query = "SELECT c.tier, COUNT(*) AS cnt, SUM(o.total_amount) AS revenue FROM orders o JOIN customers c ON o.customer_id = c.id GROUP BY c.tier ORDER BY revenue DESC";
            app.update(|cx| {
                send_semantic(
                    &view,
                    &generation,
                    json!({"type":"input","nodeId":editor,"value":query}),
                    cx,
                )
            })
            .expect("enter sample query");
            settle(&mut app, window, &view, "value", query);
            snapshot(&mut app, "query");
            if std::env::var("NETCATTY_BASELINE_REPLACE").as_deref() == Ok("1") {
                // A keystroke originates in the focused editor. An inactive
                // test window would suppress the paint of all text selections.
                app.update_window(window, |_, w, _| w.activate_window()).unwrap();
                app.run_until_parked();
                checkboxes::click(&mut app, window, 378., 176.);
                settle(&mut app, window, &view, "value", query);
                app.update(|cx| {
                    send_semantic(
                        &view,
                        &generation,
                        json!({"type":"keydown","nodeId":editor,"key":"f",
                            "metaKey":true,"altKey":true,"value":query,
                            "selectionStart":7,"selectionEnd":13}),
                        cx,
                    )
                })
                .expect("open replacement from selected text");
                let placeholder = if locale == "en" { "Replace" } else { "替换" };
                let field = settle_together(
                    &mut app, window, &view, "placeholder", placeholder, &[("text","1 / 2")]
                );
                app.update(|cx| {
                    send_semantic(
                        &view,
                        &generation,
                        json!({"type":"input","nodeId":field,"value":"c.name"}),
                        cx,
                    )
                })
                .expect("fill replacement");
                settle(&mut app, window, &view, "value", "c.name");
                snapshot(&mut app, "replace");
                return false;
            }
            if chart || std::env::var("NETCATTY_BASELINE_RESULT").as_deref() == Ok("1") {
                let storage = root
                    .path()
                    .join("plugins/data")
                    .join(&plugin)
                    .join("storage.json");
                sample::run(
                    &mut app,
                    window,
                    &view,
                    &locale,
                    &storage,
                    &snapshot,
                    exports.as_mut(),
                );
                if std::env::var("NETCATTY_BASELINE_LIVE_LOCALE").as_deref() == Ok("1") {
                    assert!(chart);
                    live_locale::replay(&mut app, window, &view, &locale, tokens, &snapshot);
                }
            }
            return false;
        }
        if std::env::var("NETCATTY_BASELINE_IME").as_deref() == Ok("1") {
            assert!(matches!(name.as_str(), "monitor" | "database"));
            ime::replay(&mut app, window, &view, &name, &locale, button, &snapshot);
            return false;
        }
        // Trigger the semantic button. The graph test also sends raw mouse
        // events to the rendered viewport after the zoom.
        app.update(|cx| send_semantic(&view, &generation, json!({"type":"click","nodeId":id}), cx))
            .expect("click not sent");
        settle(&mut app, window, &view, "text", dialog);
        if round == 1 {
            snapshot(&mut app, "dialog");
        }
        if checkboxes && name == "database" {
            checkboxes::database(&mut app, window, &view, &locale, width, &snapshot);
            return false;
        }
        if name == "virtual" {
            virtual_window::replay(&mut app, window, &view, &snapshot);
        }
        if name == "monitor" && std::env::var("NETCATTY_BASELINE_RESIZE").as_deref() == Ok("1") {
            resize::replay(
                &mut app, window, &view, width, &locale, button, dialog, &snapshot,
            );
        }
        if name == "database" && std::env::var("NETCATTY_BASELINE_PICKER").as_deref() == Ok("1") {
            picker::replay(
                &mut app,
                window,
                &view,
                width,
                if locale == "en" { "Next" } else { "下一步" },
                output.join(format!("picker-{width}-{theme}{suffix}.json")),
                &snapshot,
            );
        }
        if name == "database" && std::env::var("NETCATTY_BASELINE_URI").as_deref() == Ok("1") {
            uri::replay(&mut app, window, &view, &locale, width, &snapshot);
        }
        if name == "database" && std::env::var("NETCATTY_BASELINE_DRAFT").as_deref() == Ok("1") {
            draft::replay(
                &mut app,
                window,
                &view,
                &locale,
                width,
                output.join(format!("draft-{width}-{theme}{suffix}.json")),
                &snapshot,
            );
        }
        if name == "database" && std::env::var("NETCATTY_BASELINE_FORMS").as_deref() == Ok("1") {
            connection_forms(&mut app, window, &view, &locale, width, &snapshot);
        }
        if name == "graph" {
            graph_gestures(&mut app, window, &view, stress, &snapshot);
        }
        if round == rounds {
            return false;
        }
        let tree = app.update(|cx| Arc::downgrade(&semantic_state(&view, cx).unwrap()));
        app.update(|cx| invalidate_plugin(&plugin, cx));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.run_until_parked();
            let released = app
                .update_window(window, |_, w, cx| {
                    // A headless draw alone does not deliver pending frame
                    // callbacks. Flush them even when a drag is interrupted.
                    w.simulate_next_frame(cx);
                    w.render_frame(cx);
                    w.captured_hitbox().is_none()
                })
                .unwrap();
            if released && generation.upgrade().is_none() && tree.upgrade().is_none() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "retained drag, mount or tree at round {round}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        // Test time stands still across real worker replies. Drain idle
        // callbacks after verifying immediate release, before measuring.
        app.advance_clock(Duration::from_secs(3));
        app.run_until_parked();
        true
    };
    for round in 1..=rounds {
        // Match the native event loop. Drawing and dispatch create temporary
        // Foundation objects too, not just the idle callbacks after close.
        if !objc2::rc::autoreleasepool(|_| replay(round)) {
            break;
        }
        if round % 10 == 0 {
            crate::runtime::plugin_test_memory::report();
            eprintln!("graph completed {round} cycles");
        }
    }
    if let Some(last) = encoder.take() {
        last.join().unwrap();
    }
    let generation = app.update(|cx| mount(&view, cx));
    let last_tree = app.update(|cx| Arc::downgrade(&semantic_state(&view, cx).unwrap()));
    app.update_window(window, |_, w, _| w.remove_window())
        .unwrap();
    app.update(|cx| invalidate_plugin(&plugin, cx));
    runtime.block_on(host.set_enabled(&plugin, false)).unwrap();
    // The worker owns the sender until it has processed the close. Poll the
    // receiver so its final strong generation reference can be dropped too.
    let deadline = Instant::now() + Duration::from_secs(10);
    while generation.upgrade().is_some() || last_tree.upgrade().is_some() {
        assert!(
            Instant::now() < deadline,
            "Plugin view still retained after disable"
        );
        app.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    if search {
        search::finish(
            &mut app,
            output.join(format!("search-{width}-{theme}{suffix}.json")),
        );
    }
    // No window or plugin now owns the old tree. Finish the one-shot
    // scrollbar idle timer (2s) before dropping the synthetic dispatcher.
    // Wall time does not advance its clock, even during a long capture.
    app.advance_clock(Duration::from_secs(3));
    app.run_until_parked();
    assert!(generation.upgrade().is_none() && last_tree.upgrade().is_none());
    if stress {
        crate::runtime::plugin_test_memory::report();
        eprintln!("graph completed 100 cycles");
    }
}
