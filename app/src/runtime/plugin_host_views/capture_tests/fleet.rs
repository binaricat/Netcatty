//! Replay the pinned Monitor workbench against the same three offline hosts
//! used by Electron. The fixture clock, vault and storage are test-only.
mod alert_focus;
mod alert_rules;
mod column_resize;
mod wall_keys;
mod widget_resize;
use super::*;
use serde_json::Value;

fn labels(tree: &SemanticView, ids: &[Arc<str>], buttons: &mut Vec<(String, String)>) -> String {
    let mut text = String::new();
    for id in ids {
        let node = tree.node(id).unwrap();
        text.push_str(&node.text);
        let children = labels(tree, &node.children, buttons);
        if node.kind == "Button"
            && node.props["disabled"] != true
            && node.events.iter().any(|e| e == "click")
        {
            buttons.push((id.to_string(), children.trim().to_string()));
        }
        text.push_str(&children);
    }
    text
}

pub(super) fn run(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    storage: &std::path::Path,
    resize_columns: bool,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let zh = locale == "zh-CN";
    let click = |app: &mut HeadlessAppContext, en: &str, cn: &str| {
        let expected = if zh { cn } else { en };
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let mut buttons = vec![];
            labels(&tree, tree.roots(), &mut buttons);
            let matches = buttons
                .iter()
                .filter(|(_, name)| name == expected)
                .collect::<Vec<_>>();
            assert_eq!(matches.len(), 1, "{expected:?} in {buttons:?}");
            send_semantic(
                view,
                &mount(view, cx),
                json!({"type":"click","nodeId":matches[0].0}),
                cx,
            )
        })
        .expect("click on a mounted view");
        settle(
            app,
            window,
            view,
            "title",
            if zh { "新建面板" } else { "New Panel" },
        );
    };
    let samples = |app: &mut HeadlessAppContext, expected: &str| {
        let until = Instant::now() + Duration::from_secs(6);
        loop {
            app.run_until_parked();
            let state = std::fs::read(storage)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .and_then(|obj| obj.get("sample-state").cloned());
            if state
                .as_ref()
                .and_then(Value::as_str)
                .and_then(|v| serde_json::from_str::<String>(v).ok())
                .as_deref()
                == Some(expected)
            {
                break;
            }
            assert!(
                Instant::now() < until,
                "expected {expected}, last poll {state:?}"
            );
            std::thread::sleep(Duration::from_millis(15));
        }
    };
    click(app, "+", "+");
    snapshot(app, "dialog");
    click(app, "Cancel", "取消");
    click(app, "+ Select Vault Hosts", "+ 选择 Vault 主机");
    samples(app, "25000/3/6/6/6");
    settle_together(
        app,
        window,
        view,
        "text",
        "api-east",
        &[("text", "queue-west"), ("text", "desktop")],
    );
    snapshot(app, "cards");
    let mut focus = alert_focus::Tracker::default();
    let trace_focus = std::env::var("NETCATTY_MONITOR_ALERT_FOCUS").as_deref() == Ok("1");
    for (en, cn, stage) in [
        ("Table", "表格", "table"),
        ("Compare", "多机对比", "compare"),
        ("Wallboard", "大屏矩阵", "wallboard"),
        ("api-east", "api-east", "detail"),
        ("Widgets", "定制组件", "widgets"),
        ("Widgets", "定制组件", ""),
        ("Processes", "进程管理", "processes"),
        ("Services & Containers", "服务与容器", "services"),
        ("Network & Ports", "网络与端口", "network"),
        ("Health Checks", "健康检查", "health"),
        ("Alerts & Rules", "告警与阈值", "alerts"),
        ("← Back to Fleet", "← 返回集群", ""),
        ("Cards", "卡片", ""),
        ("Pause", "暂停监控", "paused"),
        ("Start", "开始监控", ""),
        ("Refresh", "立即刷新", "resumed"),
    ] {
        if stage == "alerts" && std::env::var("NETCATTY_MONITOR_RULES").as_deref() == Ok("1") {
            alert_rules::replay(app, window, view, zh, storage, click, snapshot);
            return;
        }
        if trace_focus && stage == "alerts" {
            focus.observe(app);
            alert_focus::open_tab(app, window, zh, &snapshot);
        } else {
            click(app, en, cn);
        }
        // The sidebar stays mounted while the workbench loads each lazy page.
        // Wait for content from the destination, not the shared navigation.
        let ready = match stage {
            "detail" => Some(("Widgets", "定制组件")),
            "processes" => Some(("Zombie", "僵尸")),
            "services" => Some(("System Logs", "系统日志")),
            "network" => Some(("Recent SSH Logins", "近期 SSH 登录记录")),
            "health" => Some(("Run All Checks", "全部检测")),
            "alerts" => Some(("Hysteresis (consecutive polls)", "防抖连续触发次数")),
            _ if en.starts_with('←') => Some(("Cards", "卡片")),
            _ => None,
        };
        if let Some((en, cn)) = ready {
            settle(app, window, view, "text", if zh { cn } else { en });
        }
        if trace_focus && en.starts_with('←') {
            focus.check_release(app, window);
        }
        if stage == "paused" {
            samples(app, "40000/0/6/6/6");
            // The scheduler can report zero pending samples before the
            // workbench displays its 15-second-old readings as stale.
            settle(app, window, view, "text", if zh { "延迟" } else { "Stale" });
        }
        if en == "Start" {
            samples(app, "40000/3/7/7/7");
        }
        if stage == "resumed" {
            samples(app, "40000/3/8/8/8");
        }
        if !stage.is_empty() {
            snapshot(app, stage);
            if stage == "widgets"
                && std::env::var("NETCATTY_MONITOR_RESIZE_MENU").as_deref() == Ok("1")
            {
                widget_resize::replay(app, window, view, zh);
                return;
            }
            if stage == "wallboard" {
                if let Ok(key) = std::env::var("NETCATTY_MONITOR_WALL_KEYS") {
                    wall_keys::replay(app, window, view, zh, &key, &snapshot);
                    return;
                }
            }
            if trace_focus && stage == "alerts" {
                focus.traverse(app, window, &snapshot);
            }
            if app.update(|cx| cx.has_global::<super::search::Recorder>()) {
                super::search::replay(app, window, view, locale, stage, |app| {
                    click(app, "api-east", "api-east");
                    click(app, en, cn);
                });
            }
            if stage == "table" && resize_columns {
                column_resize::replay(app, window, view, &snapshot);
                return;
            }
            if stage == "table"
                && !zh
                && std::env::var("NETCATTY_BASELINE_GRID_SORT").as_deref() == Ok("1")
                && std::env::var("NETCATTY_BASELINE_WIDTH").as_deref() == Ok("760")
            {
                sort_table(app, window, view, &snapshot);
            }
        }
    }
}

fn sort_table(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    // 760px English baseline. Tab from the select-all box
    // into the first heading. No synthetic sort callback.
    use super::context_menu::{press, send};
    use gpui_kit::{point, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseMoveEvent};
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    press(app, window, MouseButton::Left, 257., 256.);
    for name in ["tab", "enter"] {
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
    }
    settle(app, window, view, "text", "↑");
    app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        let words = labels(&tree, tree.roots(), &mut vec![]);
        let positions = [
            "api-east (192.0.2.11)",
            "desktop (192.0.2.13)",
            "queue-west (192.0.2.12)",
        ]
        .map(|row| words.find(row).expect("visible table row"));
        assert!(
            positions[0] < positions[1] && positions[1] < positions[2],
            "host sort failed"
        );
    });
    snapshot(app, "table-sorted");
    // Subsequent semantic clicks don't move the cursor. Park it on empty
    // sidebar space to keep hover out of the other screenshot comparisons.
    send(
        app,
        window,
        MouseMoveEvent {
            position: point(px(160.), px(420.)),
            ..Default::default()
        },
    );
}
