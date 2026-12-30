//! Launch the unmodified V1 offline demo through the actual workbench card.
//! A saved connection alone does not prove the SQLite driver or editor works.
mod context_menu;
mod dictionary;
mod er;
mod find;
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use gpui_kit::{EntityInputHandler, Focusable, component::input::TextareaState};
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const LAUNCH: &str = "plugin-button-Launch Sample SQLite";
const RUN: &str = "plugin-button-Cmd/Ctrl + Enter";
const GREETING: &str = "-- Connected to Sample SQLite (SQLite 3.49.1)";
const QUERY: &str = "SELECT c.tier, COUNT(*) AS cnt, SUM(o.total_amount) AS revenue FROM orders o JOIN customers c ON o.customer_id = c.id GROUP BY c.tier ORDER BY revenue DESC";
const CONNECTIONS: &str = "netcatty.database.connections.v1";

fn saved_demo(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let store: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let Some(encoded) = store[CONNECTIONS].as_str() else {
        return false;
    };
    let entries: Vec<Value> = serde_json::from_str(encoded).unwrap();
    if entries.is_empty() {
        return false;
    }
    assert_eq!(entries.len(), 1);
    let demo = &entries[0];
    assert_eq!(demo["name"], "Sample SQLite");
    assert_eq!(demo["engine"], "sqlite");
    assert_eq!(demo["sqliteMode"], "demo");
    assert!(demo["sqliteFileHandleId"].is_null());
    true
}

#[derive(Default)]
struct Page {
    labels: Vec<String>,
    editor: bool,
    edited: bool,
    draft: Option<String>,
    suggestions: bool,
}

impl Page {
    fn collect(&mut self, tree: &SemanticView, id: &str) {
        let node = tree.node(id).unwrap();
        if !node.text.is_empty() {
            self.labels.push(node.text.clone());
        }
        if node.kind == "Textarea"
            && node.props["value"]
                .as_str()
                .is_some_and(|v| v.trim() == GREETING)
            && node.props["readOnly"] != true
            && node.props["disabled"] != true
            && node.events.iter().any(|e| e == "change")
        {
            self.editor = true;
        }
        if node.kind == "Textarea" && node.props["retainedKeys"].is_array() {
            self.edited = node.props["value"] == QUERY;
            self.draft = node.props["value"].as_str().map(str::to_owned);
            self.suggestions = node.props["retainedKeys"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e == "tab");
        }
        for child in &node.children {
            self.collect(tree, child);
        }
    }

    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|s| s == label)
    }
}

pub(super) fn launch(ui: &mut VisualTestContext, view: &str, storage: &Path) -> Result<(), String> {
    wait_for(ui, |ui| {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
                panic!("opening the original workbench: {e}");
            }
        });
        ui.debug_bounds(LAUNCH).is_some()
    });
    assert!(!saved_demo(storage));
    assert!(ui.debug_bounds(RUN).is_none());
    let before = ui.read(|cx| views::semantic_state(view, cx).unwrap().acknowledged());
    let mut previous: Vec<String> = Vec::new();
    let started = Instant::now();
    click(ui, LAUNCH);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let saved = saved_demo(storage);
        let (status, state) = ui.read(|cx| {
            (
                views::render_state(view, cx),
                views::semantic_state(view, cx),
            )
        });
        if let HostDrawnPageStatus::Error(e) = status {
            return Err(format!(
                "original SQLite launch after {:.2?}, saved={saved}: {e}",
                started.elapsed()
            ));
        }
        let mut page = Page::default();
        let mut ack = before;
        if let Some(tree) = state {
            ack = tree.acknowledged();
            for id in tree.roots() {
                page.collect(&tree, id);
            }
        }
        let schema = ["customers", "orders", "products"]
            .iter()
            .all(|s| page.has(s));
        let run = ui
            .debug_bounds(RUN)
            .is_some_and(|b| b.size.width > px(0.) && b.size.height > px(0.));
        if let Some(failure) = page.labels.iter().find(|label| {
            label.starts_with("Unsupported source preview component:")
                || label.as_str() == "Plugin view could not be rendered."
        }) {
            return Err(format!("SQLite after {ack} acknowledged events: {failure}"));
        }
        let step = if !saved {
            "save demo connection"
        } else if !page.has("Sample SQLite (SQLite 3.49.1)") {
            "open bundled sql.js database"
        } else if !schema {
            "list the three sample tables"
        } else {
            "show the editable query and Run button"
        };
        // A driver exception is a short-lived toast. Capture it before V1
        // removes it, even if no further host error is delivered.
        if page.labels != previous {
            let added: Vec<_> = page
                .labels
                .iter()
                .filter(|label| !previous.contains(*label))
                .collect();
            eprintln!(
                "SQLite +{:.2?} ack={ack} saved={saved} tables={schema} editor={} run={run} added={added:?}",
                started.elapsed(),
                page.editor
            );
            previous = page.labels.clone();
        }
        if ack > before
            && saved
            && schema
            && page.has("Sample SQLite (SQLite 3.49.1)")
            && page.has("Ready")
            && page.editor
            && run
        {
            return Ok(());
        }
        if started.elapsed() >= Duration::from_secs(10) {
            return Err(format!(
                "SQLite did not {step}: ack={before}->{ack} saved={saved} tables={schema} editor={} run={run} ready={}",
                page.editor,
                page.has("Ready")
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg (original V1 0.3.6)"]
fn original_sqlite_demo_launch() {
    exercise(Scenario::Edit);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg (original V1 0.3.6)"]
fn original_sqlite_context_menu() {
    exercise(Scenario::Menu);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg (original V1 0.3.6)"]
fn original_sqlite_entity_relationships() {
    exercise(Scenario::Diagram);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg (original V1 0.3.6)"]
fn original_sqlite_editor_find() {
    exercise(Scenario::Find);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn sqlite_dictionary_clipboard() {
    exercise(Scenario::Dictionary);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn sqlite_table_name_clipboard() {
    exercise(Scenario::CopyName);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn sqlite_model_exports() {
    exercise(Scenario::Models);
}

enum Scenario {
    Models,
    CopyName,
    Dictionary,
    Find,
    Edit,
    Menu,
    Diagram,
}

fn exercise(scenario: Scenario) {
    let context = matches!(scenario, Scenario::Menu);
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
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
    let package = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap())
        .join("database.ncpkg");
    let entry = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    assert_eq!(entry.id, "com.binaricat.netcatty-database");
    assert_eq!(entry.version, "0.3.6");
    let storage = root
        .path()
        .join("plugins/data")
        .join(&entry.id)
        .join("storage.json");
    runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
    if matches!(scenario, Scenario::Dictionary | Scenario::CopyName | Scenario::Models) {
        let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
        host.set_permission_mode(&entry.id, "clipboard.write", "allow", &policy.policy_revision)
            .unwrap();
    }
    if matches!(scenario, Scenario::Models) {
        let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
        host.set_permission_mode(&entry.id, "ui.interact", "allow", &policy.policy_revision)
            .unwrap();
    }
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let view = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs.plugin_pages[0].clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    let inputs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let watch = ui.update(|_, cx| {
        let inputs = inputs.clone();
        cx.observe_new::<TextareaState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
    });
    let mut query_field = None;
    let outcome = launch(&mut ui, &view, &storage).and_then(|_| {
        if matches!(scenario, Scenario::Models) {
            dictionary::models(&mut ui, &view, &shell, &app);
            return Ok(());
        }
        if matches!(scenario, Scenario::CopyName) {
            dictionary::table_name(&mut ui, &view, &shell);
            return Ok(());
        }
        if matches!(scenario, Scenario::Dictionary) {
            dictionary::exercise(&mut ui, &view, &shell);
            return Ok(());
        }
        if matches!(scenario, Scenario::Diagram) {
            er::exercise(&mut ui, &view);
            return Ok(());
        }
        let editor = ui
            .read(|cx| {
                inputs
                    .borrow()
                    .iter()
                    .filter_map(|e| e.upgrade())
                    .find(|e| e.read(cx).value().trim() == GREETING)
            })
            .ok_or("missing native query field")?;
        query_field = Some(editor.downgrade());
        let bounds = ui.read(|cx| editor.read(cx).input_bounds());
        eprintln!("query area: {bounds:?}");
        if bounds.size.height < px(150.) || bounds.size.width < px(200.) {
            return Err(format!("clipped query input {bounds:?}"));
        }
        ui.simulate_click(bounds.center(), Modifiers::default());
        if matches!(scenario, Scenario::Find) {
            find::exercise(&mut ui, &view, &editor);
            return Ok(());
        }
        let state = |ui: &VisualTestContext| {
            ui.read(|cx| {
                let tree = views::semantic_state(&view, cx).unwrap();
                let mut page = Page::default();
                for root in tree.roots() {
                    page.collect(&tree, root);
                }
                page
            })
        };
        if !context {
            const PREFIX: &str = "SELECT * FROM cust";
            const COMPLETE: &str = "SELECT * FROM customers";
            ui.update(|w, cx| {
                editor.update(cx, |s, cx| {
                    let end = s.value().encode_utf16().count();
                    s.replace_text_in_range(Some(0..end), PREFIX, w, cx);
                })
            });
            wait_for(&mut ui, |ui| state(ui).draft.as_deref() == Some(PREFIX));
            ui.simulate_keystrokes("ctrl-space");
            wait_for(&mut ui, |ui| state(ui).suggestions);
            ui.simulate_keystrokes("enter");
            wait_for(&mut ui, |ui| {
                let page = state(ui);
                !page.suggestions
                    && page.draft.as_deref() == Some(COMPLETE)
                    && ui.read(|cx| {
                        editor.read(cx).value().as_ref() == COMPLETE
                            && editor.read(cx).selected_range() == (COMPLETE.len()..COMPLETE.len())
                    })
            });
        }
        ui.update(|w, cx| {
            editor.update(cx, |s, cx| {
                assert!(s.focus_handle(cx).is_focused(w));
                let len = s.value().encode_utf16().count();
                s.replace_text_in_range(Some(0..len), QUERY, w, cx);
            })
        });
        wait_for(&mut ui, |ui| {
            ui.read(|cx| {
                let Some(tree) = views::semantic_state(&view, cx) else {
                    return false;
                };
                let mut page = Page::default();
                for root in tree.roots() {
                    page.collect(&tree, root);
                }
                page.edited && page.has("Ready")
            })
        });
        // The original toolbar reacts to the editor selection. Verify both
        // directions through the worker without executing any statement.
        const RUN_SELECTION: &str = "plugin-button-Run Selection";
        assert!(ui.debug_bounds(RUN_SELECTION).is_none());
        ui.update(|_, cx| editor.update(cx, |s, cx| s.set_selected_range(0..6, cx)));
        wait_for(&mut ui, |ui| ui.debug_bounds(RUN_SELECTION).is_some());
        ui.read(|cx| assert_eq!(editor.read(cx).selected_range(), 0..6));
        ui.simulate_keystrokes("right");
        wait_for(&mut ui, |ui| ui.debug_bounds(RUN_SELECTION).is_none());
        ui.read(|cx| {
            let field = editor.read(cx);
            assert!(field.selected_range().is_empty());
            assert_eq!(field.value().as_ref(), QUERY);
        });
        if context {
            context_menu::exercise(&mut ui, &view, &editor);
        } else {
            // Invalid text on both sides makes whole-buffer execution fail.
            // The multibyte prefix exercises the native UTF-8 -> JS UTF-16 range.
            for (key, marker) in [("cmd-enter", "选区🐈-cmd"), ("ctrl-enter", "选区🐈-ctrl")]
            {
                let selected = format!("SELECT '{marker}' AS marker");
                let sql = format!("-- 前缀 🐈\ninvalid prefix {selected} invalid suffix");
                ui.update(|w, cx| {
                    assert!(w.is_window_active());
                    editor.update(cx, |s, cx| {
                        let end = s.value().encode_utf16().count();
                        s.replace_text_in_range(Some(0..end), &sql, w, cx);
                    })
                });
                wait_for(&mut ui, |ui| {
                    state(ui).draft.as_deref() == Some(sql.as_str())
                });
                let start = sql.find(&selected).unwrap();
                let selection = start..start + selected.len();
                ui.update(|_, cx| {
                    editor.update(cx, |s, cx| s.set_selected_range(selection.clone(), cx))
                });
                wait_for(&mut ui, |ui| {
                    ui.debug_bounds("plugin-button-Run Selection").is_some()
                });
                ui.simulate_keystrokes(key);
                wait_for(&mut ui, |ui| state(ui).has(marker));
                ui.read(|cx| {
                    assert_eq!(editor.read(cx).value().as_ref(), sql);
                    assert_eq!(editor.read(cx).selected_range(), selection);
                });
                eprintln!("PASS {key} selected SQL {marker}");
            }
        }
        Ok(())
    });
    drop(watch);
    let (mount, tree) = ui.read(|cx| {
        (
            views::mount(&view, cx),
            views::semantic_state(&view, cx).map(|t| Arc::downgrade(&t)),
        )
    });
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    // No click on a replacement control to help the window forget the
    // last focused field. The old text and focus must go away on disable.
    wait_for(&mut ui, |_| {
        mount.upgrade().is_none() && tree.as_ref().is_none_or(|weak| weak.upgrade().is_none())
    });
    if let Some(field) = query_field {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        gpui_kit::AnyWeakEntity::from(field).assert_released();
    }
    app.quit();
    if let Err(message) = outcome {
        panic!("{message}");
    }
}
