//! Two consecutive test processes use the same disposable profile. No
//! connection rows, editor tabs or plugin settings are injected by the test.
use super::*;
use std::path::Path;

const SAMPLE: [&str; 3] = [
    "-- 样例一 🐈\nSELECT 'sample-one' AS marker FROM customers LIMIT 1",
    "SELECT 'sample-two' AS marker FROM orders LIMIT 1",
    "SELECT 'sample-three' AS marker FROM customers LIMIT 1",
];
const MEMORY: &str = "SELECT 'memory-only' AS marker WHERE NOT EXISTS (SELECT 1 FROM sqlite_master WHERE name='customers')";
const RUN: &str = "plugin-button-Cmd/Ctrl + Enter";

fn press(page: &mut Live<'_>, id: &'static str) {
    eprintln!("press {id}");
    wait_for(page.ui, |ui| ui.debug_bounds(id).is_some());
    click(page.ui, id);
}

fn editor(page: &mut Live<'_>, sql: &str) {
    page.wait("active SQL editor", |all| {
        all.iter().any(|n| {
            n.kind == "Textarea"
                && n.props["retainedKeys"].is_array()
                && n.props["value"].as_str().is_some_and(|s| s.trim() == sql)
        })
    });
}

fn persist(page: &mut Live<'_>, path: &Path, name: &str, expected: &[&str]) {
    page.wait("all SQL tabs persisted for connection", |_| {
        let store: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let connections: Vec<Value> =
            serde_json::from_str(store["netcatty.database.connections.v1"].as_str().unwrap())
                .unwrap();
        let conn = connections.iter().find(|c| c["name"] == name).unwrap();
        let id = conn["id"].as_str().unwrap();
        let Some(raw) = store[format!("netcatty.database.tabs.v1.{id}")].as_str() else {
            return false;
        };
        let tabs: Vec<Value> = serde_json::from_str(raw).unwrap();
        tabs.len() == expected.len()
            && tabs
                .iter()
                .zip(expected)
                .all(|(t, sql)| t["kind"] == "sql" && t["sql"] == *sql)
    });
}

fn save(page: &mut Live<'_>, path: &Path) {
    press(page, "plugin-button-Launch Sample SQLite");
    editor(page, "-- Connected to Sample SQLite (SQLite 3.49.1)");
    for (idx, sql) in SAMPLE.iter().enumerate() {
        if idx > 0 {
            press(page, "plugin-button-New Query");
            editor(page, "");
        }
        page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
    }
    persist(page, path, "Sample SQLite", &SAMPLE);
    press(page, "plugin-button-New");
    page.wait("engine picker", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "Search engines...")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search engines...",
        "SQLite",
    );
    press(page, "plugin-button-SQLite");
    page.wait("SQLite source", |all| {
        all.iter()
            .any(|n| n.kind == "Select" && n.props["value"] == "demo")
    });
    page.change(
        "Input",
        |n| n.props["value"] == "Sample SQLite",
        "Draft Memory",
    );
    page.change("Select", |n| n.props["value"] == "demo", "memory");
    press(page, "plugin-button-Save & Connect");
    editor(page, "-- Connected to Draft Memory (SQLite 3.49.1)");
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), MEMORY);
    persist(page, path, "Draft Memory", &[MEMORY]);
    persist(page, path, "Sample SQLite", &SAMPLE);
}

fn restore(page: &mut Live<'_>, path: &Path) {
    press(page, "plugin-button-Draft Memory");
    editor(page, MEMORY);
    press(page, RUN);
    page.text("memory-only");
    press(page, "plugin-button-Sample SQLite");
    editor(page, SAMPLE[2]);
    for (button, sql, marker) in [
        (
            "plugin-button-Sample SQLite — Query 1",
            SAMPLE[0],
            "sample-one",
        ),
        (
            "plugin-button-Sample SQLite — Query 2",
            SAMPLE[1],
            "sample-two",
        ),
        (
            "plugin-button-Sample SQLite — Query 3",
            SAMPLE[2],
            "sample-three",
        ),
        (
            "plugin-button-Draft Memory — Query 4",
            MEMORY,
            "memory-only",
        ),
    ] {
        press(page, button);
        editor(page, sql);
        if sql != MEMORY {
            press(page, RUN);
        }
        page.text(marker);
    }
    persist(page, path, "Draft Memory", &[MEMORY]);
    persist(page, path, "Sample SQLite", &SAMPLE);
}

#[::core::prelude::v1::test]
#[ignore = "run twice through scripts/test-plugin-react-source.sh"]
fn original_sqlite_cold_drafts() {
    let packages = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let root = packages.join("cold-drafts");
    let saving = match std::env::var("NETCATTY_DRAFT_PHASE").as_deref() {
        Ok("save") => {
            std::fs::create_dir(&root).unwrap();
            true
        }
        Ok("restore") => {
            assert!(root.join("saved").is_file());
            false
        }
        _ => panic!("expected save or restore phase"),
    };
    with_workbench(&packages, &root, saving, |page, _, path| {
        if saving {
            save(page, path);
        } else {
            restore(page, path);
        }
    });
    if saving {
        std::fs::write(root.join("saved"), std::process::id().to_string()).unwrap();
    }
}

mod connections;
pub(super) mod sqlite_file;
#[cfg(unix)]
mod influx_token;
#[cfg(unix)]
mod postgres_password;

fn with_workbench(
    packages: &Path,
    root: &Path,
    saving: bool,
    exercise: impl FnOnce(&mut Live<'_>, &TestAppContext, &Path),
) {
    let (app, shell, mut ui) = window(root);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.simulate_resize(gpui_kit::size(px(1440.), px(1100.)));
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let owner = "com.binaricat.netcatty-database";
    if saving {
        let entry = runtime
            .block_on(host.install_ncpkg(&packages.join("database.ncpkg")))
            .unwrap();
        assert_eq!(entry.id, owner);
        assert_eq!(entry.version, "0.3.6");
        runtime.block_on(host.set_enabled(owner, true)).unwrap();
    }
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| {
            cx.global::<VaultNavSidebarPrefs>()
                .plugin_pages
                .iter()
                .any(|p| p.plugin_id == owner)
        })
    });
    let view = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs
            .plugin_pages
            .iter()
            .find(|p| p.plugin_id == owner)
            .unwrap()
            .clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    let mut page = Live {
        ui: &mut ui,
        shell: &shell,
        view: &view,
        endpoint: String::new(),
        local_prompts: 0,
        secret: "<no password>",
    };
    let path = root.join("plugins/data").join(owner).join("storage.json");
    exercise(&mut page, &app, &path);
    app.quit();
}
