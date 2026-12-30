//! Open a fresh, empty fixture table from the original workbench. Do not use SQL
//! to write here: every change must pass through the stock grid's commit button.
use super::super::source_rows::edit;
use super::*;
mod export;
mod independent;

const TABLE: &str = "plugin-button-gpui_sample";
const CLOSE: &str = "plugin-button-Close gpui_sample";
const BEFORE: &str = "grid-before";
const AFTER: &str = "来自表格";

fn cancel_disconnect(page: &mut Live<'_>, retained: &'static str) {
    use super::cold_drafts::sqlite_file::connection_action;
    const NAME: &str = "plugin-button-PostgreSQL Local";
    connection_action(page, NAME, "plugin-button-Disconnect");
    wait_for(page.ui, |ui| {
        assert!(ui.debug_bounds(retained).is_some(), "disconnect lost pending work");
        ui.debug_bounds("plugin-approve").is_some()
    });
    page.ui.read(|cx| {
        let shell = page.shell.read(cx);
        let request = shell.plugin_prompts.front().unwrap()
            .fixture_confirmation("com.binaricat.netcatty-database");
        assert_eq!(request["destructive"], true);
        assert_eq!(request["confirmLabel"], "Discard and disconnect");
        assert!(request["message"].as_str().unwrap().contains("PostgreSQL Local"));
    });
    click(page.ui, "plugin-cancel");
    wait_for(page.ui, |ui| ui.debug_bounds("plugin-approve").is_none());
    connection_action(page, NAME, "plugin-button-Delete");
    page.text("Disconnect before deleting this connection.");
    assert!(page.ui.debug_bounds(NAME).is_some());
}

pub(super) fn run(page: &mut Live<'_>, engine: &str, disconnect_probe: bool) {
    if !matches!(
        engine,
        "postgres"
            | "opengauss"
            | "opentenbase"
            | "highgo"
            | "custom_postgres"
            | "cloudberry"
            | "cockroachdb"
            | "databend"
            | "kwdb"
            | "mysql"
            | "sqlserver"
            | "polardb"
            | "oceanbase"
            | "custom_mysql"
            | "mariadb"
            | "doris"
            | "dolt"
            | "tidb"
            | "starrocks"
            | "greatsql"
            | "rqlite"
            | "turso"
            | "cassandra"
            | "scylladb"
    ) {
        return;
    }

    // CockroachDB and KWDB lack pg_stat_get_live_tuples used by V1 listTables.
    // StarRocks reports TABLE instead of the BASE TABLE that V1 filters on.
    // Keep navigator regressions reproducible separately from global search.
    let search = match engine {
        "cockroachdb" | "kwdb" => Some("public.gpui_sample"),
        "starrocks" => Some("probe.gpui_sample"),
        _ => None,
    }
    .filter(|_| std::env::var_os("NETCATTY_LIVE_NAVIGATOR").is_none());
    open(page, search, None);
    click(page.ui, "plugin-button-Add Row");
    page.text("+1 insert");
    edit(page.ui, page.view, 0, 0, "2");
    edit(page.ui, page.view, 0, 1, BEFORE);
    if disconnect_probe {
        assert_eq!(engine, "postgres");
        page.text("+1 insert");
        click(page.ui, CLOSE);
        page.text("Commit or discard pending changes before closing the table.");
        cancel_disconnect(page, CLOSE);
        page.text("+1 insert");
        eprintln!("PostgreSQL staged insert retained after close, disconnect cancellation and delete");
    }
    verify_commit(
        page,
        engine,
        "SELECT title FROM gpui_sample WHERE id=2",
        BEFORE,
    );

    open(page, search, Some(BEFORE));
    edit(page.ui, page.view, 0, 1, AFTER);
    page.text("~1 cell");
    verify_commit(
        page,
        engine,
        "SELECT id, title FROM gpui_sample WHERE id=2",
        AFTER,
    );

    open(page, search, Some(AFTER));
    let row = page.ui.debug_bounds("plugin-checkbox-1").unwrap();
    page.ui.simulate_click(row.center(), Modifiers::default());
    page.text("Delete Selected (1)");
    click(page.ui, "plugin-button-Delete Selected");
    page.text("-1 delete");
    verify_commit(
        page,
        engine,
        "SELECT id FROM gpui_sample WHERE id=2",
        "0 rows",
    );
    if matches!(engine, "mysql" | "mariadb")
        && std::env::var("NETCATTY_LIVE_EXPORTS").as_deref() == Ok("1")
    {
        export::roundtrip(page);
    }
}

// Only the disposable PostgreSQL fixture has an independent transaction observer.
pub(super) fn batch_retry(page: &mut Live<'_>, disconnect_probe: bool) {
    let signals = std::path::PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap());
    open(page, None, None);
    for (row, title) in ["batch-first", "批次重试"].into_iter().enumerate() {
        click(page.ui, "plugin-button-Add Row");
        page.text(&format!("+{} insert", row + 1));
        edit(page.ui, page.view, row, 0, "41");
        edit(page.ui, page.view, row, 1, title);
    }
    click(page.ui, "plugin-button-Commit");
    page.wait("duplicate key with both drafts retained", |all| {
        all.iter().any(|n| n.text.contains("duplicate key value"))
            && ["+2 insert", "batch-first", "批次重试"]
                .iter()
                .all(|value| all.iter().any(|n| n.text == *value))
            && !all.iter().any(|n| n.text == "Committed 2 changes")
    });
    std::fs::write(signals.join("batch-failed"), []).unwrap();
    wait_for(page.ui, |_| signals.join("batch-rolled-back").exists());

    edit(page.ui, page.view, 1, 0, "42");
    page.text("+2 insert");
    click(page.ui, "plugin-button-Commit");
    page.wait("retried both inserts", |all| {
        all.iter().any(|n| n.text == "Committed 2 changes")
            && !all.iter().any(|n| n.text == "+2 insert")
    });
    std::fs::write(signals.join("batch-retried"), []).unwrap();
    wait_for(page.ui, |_| signals.join("batch-verified").exists());
    close_table(page);
    open(page, None, Some("batch-first"));
    page.text("批次重试");
    close_table(page);
    manual_batches(page, &signals, disconnect_probe);
    read_only(page);
}

// Keep the database account writable so the test exercises the plugin's
// switch. The observer checks the sequence independently of rolled-back rows.
fn read_only(page: &mut Live<'_>) {
    click(page.ui, "plugin-button-Writable");
    page.text("Read-Only");
    const RUN: &str = "plugin-button-Cmd/Ctrl + Enter";
    const BLOCKED: &str = "Read-only connection: write operation blocked";
    for (key, action) in [(46, RUN), (47, "plugin-button-Analyze")] {
        let sql = format!(
            "INSERT INTO gpui_sample VALUES ({key}, nextval('public.gpui_read_only_guard')::text)"
        );
        page.change("Textarea", |n| n.props["retainedKeys"].is_array(), &sql);
        click(page.ui, action);
        page.wait("read-only write warning in SQL messages", |all| {
            all.iter().any(|n| n.text == BLOCKED)
                && !all.iter().any(|n| n.text == "Executing query...")
        });
        let marker = format!("read-only-{key}");
        let select = format!("SELECT '{marker}' AS marker, count(*) FROM gpui_sample");
        page.change("Textarea", |n| n.props["retainedKeys"].is_array(), &select);
        click(page.ui, RUN);
        // Let the previous toast leave before checking the next action.
        page.wait("read-only query result without stale warning", |all| {
            all.iter().any(|n| n.text == marker) && !all.iter().any(|n| n.text == BLOCKED)
        });
    }
    click(page.ui, TABLE);
    page.wait("read-only table loaded", |all| {
        all.iter().any(|n| n.text == "manual-persist-1")
            && all.iter().any(|n| n.text == "Read-Only Mode")
            && !all
                .iter()
                .any(|n| matches!(n.text.as_str(), "Add Row" | "Commit" | "Delete Selected"))
    });
    close_table(page);
    // Leave the lock in place for the server monitor's process list.
}

// The grid and SQL editor share the original driver. A grid success notice
// alone does not mean PostgreSQL has committed the user's outer transaction.
fn manual_batches(page: &mut Live<'_>, signals: &std::path::Path, disconnect_probe: bool) {
    const MODE: &str = "plugin-button-Toggle Auto / Manual Transaction Mode";
    let checkpoint = |page: &mut Live<'_>, name: &str| {
        std::fs::write(signals.join(name), []).unwrap();
        wait_for(page.ui, |_| {
            signals.join(format!("{name}-observed")).exists()
        });
    };
    click(page.ui, MODE);
    page.text("Manual Tx");
    for (case, end) in [
        ("duplicate", "Rollback"),
        ("discard", "Rollback"),
        ("persist", "Commit"),
    ] {
        click(page.ui, "plugin-button-Begin");
        page.text("Rollback");
        open(page, None, Some("batch-first"));
        for row in 0..2 {
            click(page.ui, "plugin-button-Add Row");
            page.text(&format!("+{} insert", row + 1));
            let id = if row == 0 || case == "duplicate" {
                "43"
            } else {
                "44"
            };
            edit(page.ui, page.view, row + 2, 0, id);
            edit(
                page.ui,
                page.view,
                row + 2,
                1,
                &format!("manual-{case}-{row}"),
            );
        }
        click(page.ui, "plugin-button-Commit");
        if case == "duplicate" {
            page.wait("manual transaction failed with drafts retained", |all| {
                all.iter().any(|n| n.text.contains("duplicate key value"))
                    && ["+2 insert", "manual-duplicate-0", "manual-duplicate-1"]
                        .iter()
                        .all(|v| all.iter().any(|n| n.text == *v))
            });
        } else {
            page.wait("staged rows in manual transaction", |all| {
                all.iter().any(|n| n.text == "Committed 2 changes")
                    && !all.iter().any(|n| n.text == "+2 insert")
                    && (0..2).all(|i| all.iter().any(|n| n.text == format!("manual-{case}-{i}")))
            });
        }
        checkpoint(page, &format!("manual-{case}"));
        if case == "duplicate" {
            click(page.ui, "plugin-button-Discard");
            page.wait("discard failed drafts", |all| {
                !all.iter().any(|n| n.text == "+2 insert")
            });
        }
        close_table(page);
        page.text("Rollback");
        if disconnect_probe && case == "persist" {
            cancel_disconnect(page, "plugin-button-Rollback");
            page.text("Rollback");
            eprintln!("PostgreSQL open transaction retained after disconnect cancellation and delete");
        }
        click(
            page.ui,
            if end == "Commit" {
                "plugin-button-Commit"
            } else {
                "plugin-button-Rollback"
            },
        );
        page.text("Begin");
        checkpoint(page, &format!("manual-{case}-ended"));
    }
    click(page.ui, MODE);
    page.text("Auto Tx");
    open(page, None, Some("manual-persist-0"));
    page.text("manual-persist-1");
    close_table(page);
}

fn open(page: &mut Live<'_>, search: Option<&str>, expected: Option<&str>) {
    if let Some(found) = search {
        click(page.ui, "plugin-button-Workbench Tools");
        page.text("Global Search");
        click(page.ui, "plugin-button-Global Search");
        page.text("Global Database Search");
        page.change(
            "Input",
            |n| n.props["placeholder"] == "Search tables, views, columns, routines, comments...",
            "gpui_sample",
        );
        click(page.ui, "plugin-button-Search");
        page.text(found);
        click(page.ui, "plugin-button-Data");
    } else {
        // The stock query editor refreshes the navigator after CREATE.
        page.text("gpui_sample");
        click(page.ui, TABLE);
    }
    page.wait("editable table", |all| {
        all.iter().any(|n| n.text == "Add Row")
            && all.iter().any(|n| n.text == "title")
            && !all
                .iter()
                .any(|n| n.kind == "Textarea" && n.props["retainedKeys"].is_array())
    });
    if let Some(text) = expected {
        page.text(text);
    }
}

fn verify_commit(page: &mut Live<'_>, engine: &str, sql: &str, expected: &str) {
    click(page.ui, "plugin-button-Commit");
    if engine == "sqlserver" && expected == BEFORE {
        if let Some(path) = std::env::var_os("NETCATTY_TDS_COMMIT_GATE") {
            let gate = std::path::PathBuf::from(path);
            page.wait("loopback insert held", |_| gate.join("insert").exists());
            let control = std::env::var("NETCATTY_COMMIT_CONTROL").as_deref() == Ok("1");
            page.wait("pending commit controls", |nodes| {
                ["Commit", "Discard"].iter().all(|label| {
                    nodes.iter().any(|n| {
                        n.kind == "Button" && n.props["title"] == *label
                            && (n.props["disabled"] == true) != control
                    })
                })
            });
            if !control {
                click(page.ui, "plugin-button-Commit");
                click(page.ui, "plugin-button-Discard");
                page.text("+1 insert");
            }
            eprintln!("held insert, commit and discard disabled={}", !control);
            std::fs::write(gate.join("resume"), []).unwrap();
        }
    }
    page.wait("committed grid change", |all| {
        all.iter().any(|n| n.text == "Committed 1 changes")
            && !all
                .iter()
                .any(|n| matches!(n.text.as_str(), "+1 insert" | "~1 cell" | "-1 delete"))
    });
    close_table(page);
    if engine == "databend" {
        let rows = match expected {
            BEFORE | AFTER => json!([["2", expected]]),
            "0 rows" => json!([]),
            _ => panic!("unexpected fixture value"),
        };
        independent::readback(page, engine, rows);
    }
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    page.wait("independent readback", |all| {
        all.iter().any(|n| n.text == sql)
            && all.iter().any(|n| n.text == expected)
            && all.iter().any(|n| n.text.ends_with(" cols"))
    });
}

fn close_table(page: &mut Live<'_>) {
    let tree = page
        .ui
        .read(|cx| Arc::downgrade(&views::semantic_state(page.view, cx).unwrap()));
    click(page.ui, CLOSE);
    page.wait("table closed", |all| {
        tree.upgrade().is_none()
            && all
                .iter()
                .any(|n| n.kind == "Textarea" && n.props["retainedKeys"].is_array())
    });
}

// Database 0.3.6 explicitly excludes ClickHouse from cell editing. The
// supported workflow is SQL writes followed by read-only table browsing.
pub(super) fn clickhouse_grid(page: &mut Live<'_>, expected: &str) {
    page.text("gpui_sample");
    click(page.ui, TABLE);
    page.wait("ClickHouse table readback", |all| {
        all.iter().any(|n| n.text == "title")
            && all.iter().any(|n| {
                n.text
                    == if expected == "0 rows" {
                        "0 total rows"
                    } else {
                        expected
                    }
            })
            && !all
                .iter()
                .any(|n| n.kind == "Textarea" && n.props["retainedKeys"].is_array())
    });
    page.ui.read(|cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        assert!(!nodes(&tree)
            .iter()
            .any(|n| matches!(n.text.as_str(), "Add Row" | "Commit" | "Delete Selected")));
    });
    close_table(page);
    let rows = match expected {
        "before" | "已编辑" => json!([[1, expected]]),
        "0 rows" => json!([]),
        _ => panic!("unexpected fixture value"),
    };
    independent::readback(page, "clickhouse", rows);
}
