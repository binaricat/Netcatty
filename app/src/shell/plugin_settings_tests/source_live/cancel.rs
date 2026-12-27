//! Cancel a slow statement on the disposable SQL server, then resume the
//! regular workbench workflow using the same session.
use super::*;
use std::time::{Duration, Instant};

fn execute(page: &mut Live<'_>, sql: &str) {
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
}

pub(super) fn run(page: &mut Live<'_>, engine: &str) {
    let host = page.ui.read(|cx| {
        let root = page
            .shell
            .read(cx)
            .settings_runtime
            .as_ref()
            .unwrap()
            .root_dir();
        views::controller(Some(root), cx)
            .unwrap()
            .plugin_host_service()
    });
    let initial = host.byte_streams().active_count();
    assert!(initial > 0);
    let (id, slow, error, after) = match engine {
        "postgres" => {
            // Sequence values survive a statement rollback. Only this session
            // can read currval, and only the sleeping query calls nextval.
            let setup = "CREATE TEMP SEQUENCE gpui_cancel START WITH 713";
            execute(page, setup);
            page.text(setup);
            (
                "pg_backend_pid()",
                "SELECT pg_sleep(nextval('gpui_cancel') * 0 + 30)",
                "[57014] canceling statement due to user request",
                "currval('gpui_cancel')",
            )
        }
        "mysql" | "mariadb" => (
            "CONNECTION_ID()",
            "SELECT 42 AS completed WHERE SLEEP(30) = 0",
            "MySQL Error 1317",
            "700 + 13",
        ),
        _ => panic!("unsupported cancellation fixture"),
    };
    execute(
        page,
        &format!("SELECT CONCAT('before-', {id}) AS session_id"),
    );
    let pid = |all: &[&Node]| {
        all.iter()
            .find_map(|n| n.text.strip_prefix("before-")?.parse::<u64>().ok())
    };
    page.wait("session identifier", |all| pid(all).is_some());
    let session = page
        .ui
        .read(|cx| pid(&nodes(&views::semantic_state(page.view, cx).unwrap())).unwrap());
    execute(page, slow);
    page.text("Executing query...");
    // Leave time for the server to start executing the statement. Success
    // requires the actual database cancellation error, never a timer alone.
    let sent = Instant::now();
    page.wait("active cancel button", |_| {
        sent.elapsed() >= Duration::from_millis(300)
    });
    let button = page.ui.debug_bounds("plugin-button-Cancel").unwrap();
    let square = point(button.left() + px(18.), button.center().y);
    page.ui
        .simulate_mouse_move(square, None, Modifiers::default());
    let start = Instant::now();
    page.ui.simulate_click(square, Modifiers::default());
    page.wait("server acknowledged query cancellation", |all| {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "cancellation stalled"
        );
        all.iter().any(|n| n.text.contains(error))
            && !all.iter().any(|n| n.text == "Executing query...")
    });
    let ms = start.elapsed().as_millis();
    assert!(page.ui.debug_bounds("plugin-button-Cancel").is_none());
    wait_for(page.ui, |_| host.byte_streams().active_count() == initial);
    execute(
        page,
        &format!("SELECT CONCAT('after-', {id}, '-', {after}) AS recovered"),
    );
    page.text(&format!("after-{session}-713"));
    assert_eq!(host.byte_streams().active_count(), initial);
    eprintln!("cancel-query: {engine} server acknowledged in {ms} ms, same session and stream count verified");
}

/// The observer keeps an exclusive table lock until PostgreSQL reports
/// that the workbench has stopped waiting, even if the UI already says Stop.
pub(super) fn global_search(page: &mut Live<'_>) {
    let signals = std::path::PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap());
    let wait_signal = |page: &mut Live<'_>, name: &str| {
        page.wait(name, |_| signals.join(name).is_file());
    };
    click(page.ui, "plugin-button-Workbench Tools");
    page.text("Global Search");
    click(page.ui, "plugin-button-Global Search");
    page.text("Global Database Search");
    click(page.ui, "plugin-button-Cross-Table Data Search");
    page.text("0 matching rows across 0 tables");
    page.wait("search table available", |all| {
        all.iter().any(|n| n.text == "gpui_search_target")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search text or exact numbers across table rows...",
        "cancel-marker",
    );
    std::fs::write(signals.join("ready"), []).unwrap();
    wait_signal(page, "locked");
    click(page.ui, "plugin-button-Search");
    page.text("Scanning 1 / 1...");
    wait_signal(page, "waiting");
    let stop = page.ui.debug_bounds("plugin-button-Stop").unwrap();
    let icon = point(stop.left() + px(18.), stop.center().y);
    page.ui.simulate_mouse_move(icon, None, Modifiers::default());
    page.ui.simulate_click(icon, Modifiers::default());
    page.text("0 matching rows across 0 tables");
    assert!(page.ui.debug_bounds("plugin-button-Stop").is_none());
    wait_signal(page, "cancelled");
    click(page.ui, "plugin-button-Search");
    page.text("1 matching rows across 1 tables");
    click(page.ui, "plugin-button-Close");
    page.wait("search drawer dismissed", |all| {
        !all.iter().any(|n| n.text == "Global Database Search")
    });
}
