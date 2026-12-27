//! Use the V1 InfluxQL toolbar to copy, overwrite and remove time-series points.
use super::*;

fn execute(page: &mut Live<'_>, sql: &str) {
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    page.wait("InfluxQL result", |all| {
        all.iter().any(|n| n.text == sql) && all.iter().any(|n| n.text.ends_with(" cols"))
    });
}

fn read(page: &mut Live<'_>, target: Option<(&str, &str)>) {
    execute(page, "SELECT current_reading, caption FROM readings");
    page.wait("independent point and targeted timestamp", |all| {
        let has = |s: &str| all.iter().any(|n| n.text == s);
        has("2026-01-02T00:00:00Z")
            && has("120")
            && has("keep")
            && match target {
                Some((reading, caption)) => {
                    has("2 rows") && has("2026-01-01T00:00:00Z") && has(reading) && has(caption)
                }
                None => has("1 rows") && !has("2026-01-01T00:00:00Z") && !has("已编辑"),
            }
    });
}

pub(super) fn points(page: &mut Live<'_>) {
    execute(
        page,
        "SELECT a AS current_reading, first AS caption INTO readings FROM seed",
    );
    page.text("written");
    read(page, Some(("37", "before")));
    execute(page,"SELECT b AS current_reading, second AS caption INTO readings FROM seed WHERE time = '2026-01-01T00:00:00Z'");
    page.text("written");
    read(page, Some(("53", "已编辑")));
    execute(
        page,
        "DELETE FROM readings WHERE time = '2026-01-01T00:00:00Z'",
    );
    read(page, None);
    eprintln!("influx-points: 37 before, 53 edited, removed, neighboring point retained");
}

// VictoriaMetrics has a read-only PromQL driver. Verify series fetched from
// the navigator and the table filter separately from the query editor.
pub(super) fn metrics(page: &mut Live<'_>, read_only: bool) {
    page.wait("one selected series", |all| {
        all.iter().any(|n| n.text == "1 rows")
            && all.iter().any(|n| n.text == r#"{"site":"东区"}"#)
            && !all.iter().any(|n| n.text == "6135")
    });
    page.text("gpui_sample");
    click(page.ui, "plugin-button-gpui_sample");
    let check = |page: &mut Live<'_>, east: bool| {
        page.wait("VictoriaMetrics series", |all| {
            let has = |s: &str| all.iter().any(|n| n.text == s);
            has("WHERE")
                && has("6135")
                && has("3210") == east
                && has(if east { "2 total rows" } else { "1 total rows" })
                && has(r#"{"site":"西区"}"#)
                && all.iter().any(|n| n.text == r#"{"site":"东区"}"#) == east
        });
    };
    check(page, true);
    grid_capabilities(page, read_only);
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Filter WHERE clause...",
        r#"site="西区""#,
    );
    click(page.ui, "plugin-button-Apply");
    check(page, false);
    click(page.ui, "plugin-button-Clear");
    check(page, true);
    click(page.ui, "plugin-button-Close gpui_sample");
    page.wait("restored selected PromQL query", |all| {
        all.iter()
            .any(|n| n.kind == "Textarea" && n.props["value"] == r#"gpui_sample{site="东区"}"#)
            && all.iter().any(|n| n.text == "3210")
            && !all.iter().any(|n| n.text == "6135" || n.text == "WHERE")
    });
}

fn grid_capabilities(page: &mut Live<'_>, read_only: bool) {
    page.wait("time-series grid capabilities", |all| {
        let has = |s: &str| all.iter().any(|n| n.text == s);
        assert_eq!(has("Read-Only Mode"), read_only);
        assert_eq!(has("Add Row"), !read_only);
        assert_eq!(has("Delete Selected"), !read_only);
        assert_eq!(
            has("Double-click cell to edit · Right-click for actions"),
            !read_only
        );
        true
    });
}

pub(super) const SPARSE: &str = "SELECT region, reading, caption FROM sample ORDER BY region";

pub(super) fn sparse(page: &mut Live<'_>, repaired: bool) {
    page.wait("sparse InfluxDB 3 results", |all| {
        let has = |s: &str| all.iter().any(|n| n.text == s);
        has("2 rows")
            && has("north")
            && has("south")
            && has("37")
            && has("53")
            && has("温度") == repaired
            && has("caption") == repaired
            && has(if repaired { "3 cols" } else { "2 cols" })
    });
    page.text("sample");
    click(page.ui, "plugin-button-sample");
    let check = |page: &mut Live<'_>, both: bool| {
        page.wait("InfluxDB table and filter", |all| {
            let has = |s: &str| all.iter().any(|n| n.text == s);
            has("WHERE")
                && has("south")
                && has("53")
                && has("north") == both
                && has("37") == both
                && has(if both { "2 total rows" } else { "1 total rows" })
                && ((both && !repaired) || has("温度"))
        });
    };
    check(page, true);
    grid_capabilities(page, repaired);
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Filter WHERE clause...",
        "region = 'south'",
    );
    click(page.ui, "plugin-button-Apply");
    check(page, false);
    click(page.ui, "plugin-button-Clear");
    check(page, true);
    click(page.ui, "plugin-button-Close sample");
    page.wait("restored InfluxDB query", |all| {
        all.iter()
            .any(|n| n.kind == "Textarea" && n.props["value"] == SPARSE)
            && all.iter().any(|n| n.text == "温度") == repaired
            && !all.iter().any(|n| n.text == "WHERE")
    });
    if repaired {
        for (from, to, table, value, absent) in [
            ("probe", "second", "remote_sample", "7081", "sample"),
            ("second", "probe", "sample", "53", "remote_sample"),
        ] {
            page.change(
                "Select",
                |n| {
                    n.props["value"] == from
                        && n.props["options"]
                            .as_array()
                            .is_some_and(|options| options.iter().any(|o| o["value"] == to))
                },
                to,
            );
            page.wait("InfluxDB catalog switch", |all| {
                all.iter().any(|n| n.text == table)
                    && !all
                        .iter()
                        .any(|n| n.text == absent && n.events.iter().any(|e| e == "click"))
            });
            let sql = format!("SELECT reading FROM {table} ORDER BY reading");
            page.change("Textarea", |n| n.props["retainedKeys"].is_array(), &sql);
            click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
            page.wait("InfluxDB selected database result", |all| {
                all.iter().any(|n| n.text == sql)
                    && all.iter().any(|n| n.text == value)
                    && all.iter().any(|n| n.text == "7081") == (to == "second")
                    && all.iter().any(|n| n.text == "37") == (to == "probe")
            });
        }
    }
}

const FLUX: &str = r#"from(bucket: "probe") |> range(start: -1h) |> filter(fn: (r) => r._measurement == "sample")"#;

pub(super) fn catalog(page: &mut Live<'_>, fixed: bool) {
    page.text("sample");
    let choices = |n: &Node| {
        n.kind == "Select" && n.props["options"].as_array().is_some_and(|options| {
            options.iter().any(|o| o["value"] == "probe")
                && options.iter().any(|o| o["value"] == "zzz_remote")
        })
    };
    page.wait("reader bucket list", |all| {
        if let Some(select) = all.iter().find(|n| choices(n)) {
            assert_eq!(select.props["options"].as_array().unwrap().len(), 2);
            assert_eq!(select.props["value"], "probe");
            assert!(fixed);
            return true;
        }
        !fixed
    });
    if fixed {
        page.change("Select", choices, "zzz_remote");
        page.text("remote_sample");
        click(page.ui, "plugin-button-remote_sample");
        for text in ["WHERE", "7081", "北区"] {
            page.text(text);
        }
        click(page.ui, "plugin-button-Close remote_sample");
        page.change("Select", choices, "probe");
        page.wait("original bucket after remote read", |all| {
            all.iter().any(|n| n.text == "sample")
                && !all.iter().any(|n| n.text == "remote_sample")
        });
    }
    eprintln!("InfluxDB 2 later bucket visible: {fixed}");
}

pub(super) fn bucket(page: &mut Live<'_>, repaired: bool) {
    execute(page, FLUX);
    for text in ["2 rows", "37", "53", "东区", "西区"] {
        page.text(text);
    }
    page.text("sample");
    click(page.ui, "plugin-button-sample");
    for text in ["WHERE", "37", "53", "东区", "西区"] {
        page.text(text);
    }
    grid_capabilities(page, repaired);
    eprintln!("InfluxDB 2: authenticated Flux query and measurement grid, read-only={repaired}");
}

pub(super) fn restore(page: &mut Live<'_>, data: &std::path::Path, clear: bool) {
    restore_version(page, data, clear, false)
}

pub(super) fn restore_version(page: &mut Live<'_>, data: &std::path::Path, clear: bool, v2: bool) {
    let token = page.secret;
    let verify = |saved: bool| {
        let raw = std::fs::read_to_string(data.join("storage.json")).unwrap();
        assert!(!raw.contains(token), "token in ordinary plugin storage");
        let store: Value = serde_json::from_str(&raw).unwrap();
        let rows: Vec<Value> =
            serde_json::from_str(store["netcatty.database.connections.v1"].as_str().unwrap())
                .unwrap();
        assert_eq!(rows.len(), 1);
        if v2 {
            assert_eq!(rows[0]["org"], "gpui-test");
            eprintln!("InfluxDB 2 saved starting bucket empty: {}", rows[0]["database"] == "");
        }
        assert_eq!(rows[0]["hasApiKey"], saved);
        let path = data.join("secrets.json");
        if saved {
            let blob = std::fs::read(path).unwrap();
            assert!(!blob.is_empty());
            assert!(!blob.windows(token.len()).any(|s| s == token.as_bytes()));
        } else {
            assert!(!path.try_exists().unwrap());
        }
        assert!(rows[0].get("apiKey").is_none());
    };
    verify(true);
    wait_for(page.ui, |ui| ui.debug_bounds("plugin-button-Edit").is_some());
    click(page.ui, "plugin-button-Edit");
    page.wait("saved token marker without plaintext", |all| {
        assert!(!all.iter().any(|n| n.props["value"] == token));
        all.iter().any(|n| n.props["placeholder"] == "Saved API key")
    });
    if clear {
        click(page.ui, "plugin-button-Clear");
        page.wait("token cleared in draft", |all| {
            all.iter().any(|n| n.props["placeholder"] == "Optional bearer token or API key")
        });
        click(page.ui, "plugin-button-Save");
        page.wait("connection saved without token", |all| {
            !all.iter().any(|n| n.text == "Save & Connect")
                && !data.join("secrets.json").exists()
        });
        verify(false);
        eprintln!("InfluxDB: cleared saved token and removed last secret");
        return;
    }
    click(page.ui, "plugin-button-Save & Connect");
    page.text("sample");
    page.wait("reopened SQL editor", |all| {
        all.iter().any(|n| n.kind == "Textarea" && n.props["retainedKeys"].is_array())
    });
    if v2 {
        execute(page, &format!("{FLUX} |> group() |> sum()"));
        page.text("90");
        verify(true);
        eprintln!("InfluxDB 2: saved organization, protected token and fresh sum 90");
        return;
    }
    execute(page, "SELECT reading + 1000 AS fresh_reading FROM sample WHERE region = 'south'");
    page.text("1053");
    verify(true);
    eprintln!("InfluxDB 3: worker restart, protected token, fresh query 1053");
}
