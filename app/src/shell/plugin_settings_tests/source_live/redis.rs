//! Run the unchanged V1 Redis tab against the disposable, loopback-only fixture.
use super::*;
mod collections;
mod cycles;

const KEY: &str = "gpui_sample";
const RENAMED: &str = "gpui_sample_renamed";

fn cli(page: &mut Live<'_>, command: &str, expected: &str) {
    cli_check(page, command, |all| all.iter().any(|n| n.text == expected));
}

fn cli_check(page: &mut Live<'_>, command: &str, check: impl Fn(&[&Node]) -> bool) {
    page.change(
        "Input",
        |n| {
            n.props["placeholder"]
                .as_str()
                .is_some_and(|s| s.starts_with("PING, GET"))
        },
        command,
    );
    click(page.ui, "plugin-button-Run");
    page.text(&format!("> {command}"));
    page.wait(command, check);
    // Prevent an earlier result satisfying the next read.
    click(page.ui, "plugin-button-Clear");
    page.wait("empty CLI history", |all| {
        !all.iter().any(|n| n.text.starts_with("> "))
    });
}

pub(super) fn run(page: &mut Live<'_>, engine: &str, port: u64, config: &Value) {
    assert_eq!(engine, "redis");
    assert_eq!(config["host"], "127.0.0.1");
    assert_eq!(config["password"], "");
    page.wait("engine picker", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "Search engines...")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search engines...",
        "Redis",
    );
    click(page.ui, "plugin-button-Redis");
    page.wait("Redis loopback", |all| {
        all.iter().any(|n| n.props["value"] == "127.0.0.1")
            && all.iter().any(|n| n.props["value"] == "6379")
    });
    page.change("Input", |n| n.props["value"] == "6379", &port.to_string());
    click(page.ui, "plugin-button-Save & Connect");
    page.text("No keys matched");
    click(page.ui, "plugin-button-New Key");
    page.text("Create");
    page.change("Input", |n| n.props["placeholder"] == "namespace:key", KEY);
    page.change("Input", |n| n.props["placeholder"] == "value", "before");
    click(page.ui, "plugin-button-Create");
    page.text(KEY);
    page.wait("initial string editor", |all| {
        all.iter()
            .any(|n| n.kind == "Textarea" && n.props["value"] == "before")
    });
    click(page.ui, "plugin-button-CLI Console");
    page.text("redis:0> CLI");
    cli(page, "GET gpui_sample", "before");
    page.change("Textarea", |n| n.props["value"] == "before", "已编辑");
    click(page.ui, "plugin-button-Save");
    page.text("Saved string value");
    cli(page, "GET gpui_sample", "已编辑");
    page.change("Input", |n| n.props["value"] == KEY, RENAMED);
    click(page.ui, "plugin-button-Rename");
    page.text(RENAMED);
    cli(page, "GET gpui_sample", "(nil)");
    cli(page, "GET gpui_sample_renamed", "已编辑");
    click(page.ui, "plugin-button-Delete");
    page.text("No keys matched");
    cli(page, "GET gpui_sample_renamed", "(nil)");
    if config["monitorCycles"].is_null() {
        collections::run(page, port as u16);
    }
    streams(page, config);
}

fn streams(page: &mut Live<'_>, config: &Value) {
    let host = page.ui.read(|cx| {
        let profile = page
            .shell
            .read(cx)
            .settings_runtime
            .as_ref()
            .unwrap()
            .root_dir();
        views::controller(Some(profile), cx)
            .unwrap()
            .plugin_host_service()
    });
    let peers = || host.byte_streams().active_count();
    assert_eq!(peers(), 1);
    if let Some(rounds) = config["monitorCycles"].as_u64() {
        assert!(matches!(rounds, 100 | 300));
        cycles::run(
            page,
            &peers,
            config["port"].as_u64().unwrap().try_into().unwrap(),
            rounds as usize,
        );
    }
    monitor(page, &peers);
    // The third monitor remains live alongside the normal client.
    let initial = peers();
    assert_eq!(initial, 2);
    click(page.ui, "plugin-button-CLI Console");
    click(page.ui, "plugin-button-Pub/Sub");
    page.text("Messages (0)");
    for (i, payload) in ["fresh", "已收", "unload"].into_iter().enumerate() {
        click(page.ui, "plugin-button-Subscribe");
        page.text("Subscribed");
        assert_eq!(peers(), initial + 1);
        page.change("Input", |n| n.props["placeholder"] == "Message...", payload);
        click(page.ui, "plugin-button-Publish");
        page.text(&format!("Messages ({})", i + 1));
        page.text(payload);
        // Leave the final subscription open to verify that the common
        // unload path releases all three Redis connections.
        if i < 2 {
            click(page.ui, "plugin-button-Unsubscribe");
            page.wait("subscription stopped", |all| {
                !all.iter().any(|n| n.text == "Subscribed") && peers() == initial
            });
        }
    }
}

// Submit through the original console. CLIENT LIST is read on the Keys
// tab, so neither the monitor's own logs nor the other Clear button match.
fn clients(page: &mut Live<'_>, monitors: usize) {
    cli_check(page, "CLIENT LIST", |all| {
        let fields = all.iter().flat_map(|n| n.text.split_ascii_whitespace());
        fields.clone().filter(|s| s.starts_with("id=")).count() == 1 + monitors
            && fields.clone().filter(|s| *s == "cmd=monitor").count() == monitors
            && fields.clone().any(|s| s == "cmd=client|list")
    });
}

fn monitor(page: &mut Live<'_>, peers: impl Fn() -> usize) {
    clients(page, 0);
    click(page.ui, "plugin-button-CLI Console");
    click(page.ui, "plugin-button-Monitor");
    page.text("Stopped");
    for (i, marker) in ["watch_one", "watch_two", "watch_unload"]
        .into_iter()
        .enumerate()
    {
        click(page.ui, "plugin-button-Start MONITOR");
        page.text("Streaming");
        assert_eq!(peers(), 2);
        click(page.ui, "plugin-button-Keys");
        click(page.ui, "plugin-button-CLI Console");
        page.text("redis:0> CLI");
        clients(page, 1);
        cli(page, &format!("SET gpui_watch {marker}"), "OK");
        cli(page, "GET gpui_watch", marker);
        cli(page, "DEL gpui_watch", "1");
        click(page.ui, "plugin-button-CLI Console");
        click(page.ui, "plugin-button-Monitor");
        page.text("Streaming");
        // A later positive record fences the negative assertion across
        // restarts, without waiting a fixed number of milliseconds.
        let cmd = format!(r#""SET" "gpui_watch" "{marker}""#);
        page.wait("one live event, no stopped events", |all| {
            assert!(!all.iter().any(|n| n.text.contains("while_stopped")));
            all.iter().filter(|n| n.text.contains(&cmd)).count() == 1
        });
        if i == 2 {
            click(page.ui, "plugin-button-Keys");
            click(page.ui, "plugin-button-CLI Console");
            page.text("redis:0> CLI");
            cli(page, "GET gpui_watch", "(nil)");
            break;
        }
        stop(page);
        assert_eq!(peers(), 1);
        click(page.ui, "plugin-button-Keys");
        click(page.ui, "plugin-button-CLI Console");
        page.text("redis:0> CLI");
        clients(page, 0);
        cli(page, "SET gpui_watch while_stopped", "OK");
        cli(page, "GET gpui_watch", "while_stopped");
        click(page.ui, "plugin-button-CLI Console");
        click(page.ui, "plugin-button-Monitor");
        page.text("Stopped");
    }
    eprintln!(
        "redis-monitor: server listeners 0-1-0-1-0-1, readbacks and stopped intervals verified"
    );
}

fn stop(page: &mut Live<'_>) {
    // V1 small button padding is 10px, followed by a 15px square.
    let rect = page.ui.debug_bounds("plugin-button-Stop MONITOR").unwrap();
    let icon = point(rect.left() + px(18.), rect.center().y);
    page.ui
        .simulate_mouse_move(icon, None, Modifiers::default());
    page.ui.simulate_click(icon, Modifiers::default());
    page.text("Stopped");
}
