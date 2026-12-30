//! postgres-reconnect.mjs ends the sleeping backend of this disposable workbench.
use super::*;

fn query(page: &mut Live<'_>, sql: &str, result: Option<&str>) {
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    if let Some(expected) = result {
        page.wait("marker result", |all| {
            all.iter().any(|n| n.text == sql) && all.iter().any(|n| n.text == expected)
        });
    }
}

pub(super) fn run(page: &mut Live<'_>) {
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
    let streams = || host.byte_streams().active_count();
    assert_eq!(streams(), 1);
    let setup = "CREATE TABLE gpui_recovery (id int PRIMARY KEY, title text)";
    query(page, setup, Some("0 cols"));
    query(
        page,
        "INSERT INTO gpui_recovery VALUES (1, 'saved-0') RETURNING title",
        Some("saved-0"),
    );
    for cycle in 1..=3 {
        // Lose an uncommitted write, keeping the previous durable value.
        query(page, "BEGIN", Some("0 cols"));
        query(
            page,
            "UPDATE gpui_recovery SET title='discarded' WHERE id=1 RETURNING title",
            Some("discarded"),
        );
        let interrupted = format!("SELECT pg_sleep(30) AS gpui_reconnect_{cycle}");
        query(page, &interrupted, None);
        let draft = |all: &[&Node]| {
            all.iter()
                .any(|n| n.kind == "Textarea" && n.props["value"] == interrupted)
        };
        let banner = |all: &[&Node]| all.iter().any(|n| n.text.starts_with("Connection lost ("));
        page.wait("connection lost", |all| {
            banner(all) && !all.iter().any(|n| n.text == "Executing query...") && draft(all)
        });
        click(page.ui, "plugin-button-Reconnect");
        page.wait("restored SQL draft", |all| !banner(all) && draft(all));
        assert_eq!(streams(), 1);
        query(
            page,
            "SELECT title FROM gpui_recovery WHERE id=1",
            Some(&format!("saved-{}", cycle - 1)),
        );
        query(
            page,
            &format!("UPDATE gpui_recovery SET title='saved-{cycle}' WHERE id=1 RETURNING title"),
            Some(&format!("saved-{cycle}")),
        );
        eprintln!(
            "reconnected {cycle}: draft retained, rollback confirmed, write returned, one stream"
        );
    }
}
