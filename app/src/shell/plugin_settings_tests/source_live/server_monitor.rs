//! Monitor only the disposable SQL service used by this test.
use super::*;
use std::time::{Duration, Instant};

fn uptime(all: &[&Node]) -> Option<String> {
    all.iter()
        .find_map(|n| n.text.strip_prefix("Uptime: ").map(str::to_owned))
}

fn tick(page: &mut Live<'_>, previous: &str) -> String {
    page.wait("new server uptime and chart", |all| {
        uptime(all).is_some_and(|t| t != previous)
            && all.iter().any(|n| {
                n.props["layout"]["drawing"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
            })
    });
    page.ui
        .read(|cx| uptime(&nodes(&views::semantic_state(page.view, cx).unwrap())).unwrap())
}

// Count the stock monitor's status requests on a fresh test server.
// The counter query starts with SELECT and never matches itself.
fn status_count(page: &mut Live<'_>, stage: &str) -> u64 {
    let sql = format!("SELECT '{stage}=' || sum(calls) AS total FROM pg_stat_statements WHERE query LIKE 'WITH db_stats AS%'");
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), &sql);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    let prefix = format!("{stage}=");
    let sample = |all: &[&Node]| {
        all.iter()
            .find_map(|n| n.text.strip_prefix(&prefix)?.parse::<u64>().ok())
    };
    page.wait("server poll count", |all| sample(all).is_some());
    page.ui
        .read(|cx| sample(&nodes(&views::semantic_state(page.view, cx).unwrap())).unwrap())
}

pub(super) fn run(page: &mut Live<'_>, engine: &str) {
    if engine == "postgres" {
        let sql = "CREATE EXTENSION pg_stat_statements";
        page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
        click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
        page.wait("statement statistics enabled", |all| {
            all.iter().any(|n| n.text == sql) && all.iter().any(|n| n.text.ends_with(" cols"))
        });
    }
    click(page.ui, "plugin-button-Workbench Tools");
    page.text("Server Monitor");
    click(page.ui, "plugin-button-Server Monitor");
    page.text("Overview");
    page.change("Select", |n| n.props["value"] == "5", "2");
    let first = tick(page, "");
    let second = tick(page, &first);
    click(page.ui, "plugin-button-Pause");
    page.text("Resume");
    let start = Instant::now();
    page.wait("paused for longer than the interval", |all| {
        assert_eq!(uptime(all).as_deref(), Some(second.as_str()));
        start.elapsed() >= Duration::from_millis(2500)
    });
    click(page.ui, "plugin-button-Resume");
    page.text("Pause");
    let third = tick(page, &second);
    eprintln!("server samples: {first}, {second}, pause, {third}");
    click(page.ui, "plugin-button-Variables");
    page.text("max_connections");
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search server variables / settings...",
        "max_connections",
    );
    page.wait("filtered settings", |all| {
        all.iter().any(|n| n.text == "max_connections") && !all.iter().any(|n| n.text == "port")
    });
    click(page.ui, "plugin-button-Overview");
    tick(page, "");
    let before_close = page
        .ui
        .read(|cx| Arc::downgrade(&views::semantic_state(page.view, cx).unwrap()));
    click(page.ui, "plugin-button-Close Server Monitor");
    page.wait("closed monitor", |all| {
        !all.iter().any(|n| n.text == "Overview") && before_close.upgrade().is_none()
    });
    if engine == "postgres" {
        let closed = status_count(page, "closed");
        assert!(closed >= 3);
        let start = Instant::now();
        page.wait("two idle refresh periods", |_| {
            start.elapsed() > Duration::from_millis(4500)
        });
        let idle = status_count(page, "idle");
        eprintln!("status queries after close: {closed} -> {idle}");
        assert_eq!(closed, idle);
    }
}
