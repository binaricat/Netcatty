//! Isolated V1 SQLite. Only the row we insert in this process is edited or removed.
//! Every commit is checked against a newly opened table, not a pending local draft.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use gpui_kit::{
    component::input::{InputState, TextareaState},
    EntityInputHandler, Focusable,
};
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;
use std::{cell::RefCell, rc::Rc, sync::Arc};

const ADD: &str = "plugin-button-Add Row";
const COMMIT: &str = "plugin-button-Commit";
const CLOSE: &str = "plugin-button-Close customers";
const EMAIL: &str = "rows-qa@example.invalid";
const NAME: &str = "Ada Grid";
const REVISION: &str = "Revised QA";
const BASE: [&str; 3] = ["Ada Lovelace", "林徽因", "Grace Hopper"];

#[derive(Default, Debug)]
struct Grid {
    marker: Option<usize>,
    query: Option<String>,
    checks: usize,
    check_labels: Vec<(usize, String)>,
    width: Vec<f32>,
    data: Vec<Vec<String>>,
    cell_ids: Vec<Vec<Arc<str>>>,
    labels: Vec<String>,
    buttons: Vec<String>,
}

impl Grid {
    fn collect(&mut self, tree: &SemanticView, id: &str) {
        let node = tree.node(id).unwrap();
        if node.kind == "Textarea" && node.props["retainedKeys"].is_array() {
            self.query = node.props["value"].as_str().map(str::to_owned);
        }
        if node.kind == "Button" {
            if let Some(title) = node.props["title"].as_str() {
                self.buttons.push(title.to_owned());
            }
        }
        if node.kind == "Checkbox" {
            if node.props["layout"]["tooltip"] == "Select all rows" {
                self.marker = Some(self.checks);
            }
            if let Some(name) = node.props["layout"]["ariaLabel"].as_str() {
                self.check_labels.push((self.checks, name.to_owned()));
            }
            self.checks += 1;
        }
        if !node.text.is_empty() {
            self.labels.push(node.text.clone());
        }
        if node.kind == "ScrollArea" && node.props["axis"] == "both" {
            for row in &node.children {
                let mut values = Vec::new();
                let mut ids = Vec::new();
                let mut widths = Vec::new();
                for child in &tree.node(row).unwrap().children {
                    let cell = tree.node(child).unwrap();
                    if !cell.events.iter().any(|e| e == "dblclick") {
                        continue;
                    }
                    ids.push(cell.id.clone());
                    widths.push(cell.props["layout"]["width"].as_f64().unwrap() as f32);
                    let mut stack = cell.children.clone();
                    let mut text = String::new();
                    while let Some(part) = stack.pop() {
                        let part = tree.node(&part).unwrap();
                        if part.kind == "Input" {
                            text = format!("draft:{}", part.props["value"].as_str().unwrap());
                            break;
                        }
                        if !part.text.is_empty() {
                            text = part.text.clone();
                        }
                        stack.extend_from_slice(&part.children);
                    }
                    values.push(text);
                }
                if !values.is_empty() {
                    self.width = widths;
                    self.data.push(values);
                    self.cell_ids.push(ids);
                }
            }
        }
        for child in &node.children {
            self.collect(tree, child);
        }
    }
    fn names(&self) -> Vec<&str> {
        self.data
            .iter()
            .filter_map(|r| r.get(1).map(String::as_str))
            .collect()
    }
    fn has(&self, text: &str) -> bool {
        self.labels.iter().any(|v| v == text)
    }
    fn locate(&self) -> usize {
        let found: Vec<_> = self
            .data
            .iter()
            .enumerate()
            .filter(|(_, r)| r[2] == EMAIL)
            .collect();
        assert_eq!(found.len(), 1);
        found[0].0
    }
}

pub(super) fn checkbox_named(
    ui: &mut VisualTestContext,
    view: &str,
    name: &str,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let panel = ui.debug_bounds("plugin-popover").unwrap();
    let g = grid(ui, view);
    let mut matches = g
        .check_labels
        .iter()
        .filter(|(_, label)| label.eq_ignore_ascii_case(name))
        .map(|(index, _)| checkbox(ui, *index).center())
        .filter(|pt| panel.contains(pt));
    let hit = matches.next().expect("missing menu checkbox");
    assert!(matches.next().is_none(), "ambiguous menu checkbox");
    hit
}

#[track_caller]
fn grid(ui: &VisualTestContext, view: &str) -> Grid {
    ui.read(|cx| {
        if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
            panic!("{e}");
        }
        let tree = views::semantic_state(view, cx).unwrap();
        let mut result = Grid::default();
        for id in tree.roots() {
            result.collect(&tree, id);
        }
        result
    })
}

#[track_caller]
fn until(
    ui: &mut VisualTestContext,
    view: &str,
    check: impl Fn(&Grid, &mut VisualTestContext) -> bool,
) {
    let caller = std::panic::Location::caller();
    let started = std::time::Instant::now();
    wait_for(ui, |ui| {
        // Deliver the native next-frame autofocus of the inline editor.
        ui.update(|w, cx| w.simulate_next_frame(cx));
        let g = grid(ui, view);
        assert!(
            started.elapsed().as_secs() < 8,
            "unexpected demo table at {caller}: {g:?}"
        );
        check(&g, ui)
    });
}

fn open(ui: &mut VisualTestContext, view: &str) {
    let row = ui.debug_bounds("plugin-button-customers").unwrap();
    let at = point(row.left() + px(50.), row.center().y);
    ui.simulate_mouse_move(at, None, Modifiers::default());
    ui.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    let command = "plugin-button-Open Data";
    until(ui, view, |_, ui| ui.debug_bounds(command).is_some());
    click(ui, command);
    until(ui, view, |g, ui| {
        // The semantic tree may lead the rendered frame. Wait for the first
        // four sample rows at most, since larger datasets are virtualized.
        let rows = g.names().len().min(4);
        rows >= 3
            && g.marker.is_some_and(|start| checkbox_bounds(ui, start + rows).is_some())
            && ui.debug_bounds(ADD).is_some()
    });
    eprintln!("customers {:?}", grid(ui, view).names());
}

fn close(ui: &mut VisualTestContext, view: &str) {
    let tree = ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
    click(ui, CLOSE);
    until(ui, view, |g, ui| {
        g.marker.is_none() && ui.debug_bounds(CLOSE).is_none() && tree.upgrade().is_none()
    });
}

fn commit(ui: &mut VisualTestContext, view: &str) {
    until(ui, view, |_, ui| ui.debug_bounds(COMMIT).is_some());
    click(ui, COMMIT);
    until(ui, view, |g, ui| {
        g.has("Committed 1 changes")
            && ui.debug_bounds(COMMIT).is_none()
            && g.names().len() >= 3
            && ui.debug_bounds(ADD).is_some()
    });
    close(ui, view);
    open(ui, view);
}

fn marker(
    ui: &mut VisualTestContext,
    g: &Grid,
    ordinal: usize,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    checkbox(ui, g.marker.unwrap() + ordinal).center()
}

fn checkbox(ui: &mut VisualTestContext, index: usize) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    checkbox_bounds(ui, index).unwrap_or_else(|| panic!("missing plugin-checkbox-{index}"))
}

fn checkbox_bounds(
    ui: &mut VisualTestContext,
    index: usize,
) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
    const CHECKS: [&str; 14] = [
        "plugin-checkbox-0",
        "plugin-checkbox-1",
        "plugin-checkbox-2",
        "plugin-checkbox-3",
        "plugin-checkbox-4",
        "plugin-checkbox-5",
        "plugin-checkbox-6",
        "plugin-checkbox-7",
        "plugin-checkbox-8",
        "plugin-checkbox-9",
        "plugin-checkbox-10",
        "plugin-checkbox-11",
        "plugin-checkbox-12",
        "plugin-checkbox-13",
    ];
    ui.debug_bounds(*CHECKS.get(index)?)
}

fn at(
    ui: &mut VisualTestContext,
    g: &Grid,
    ordinal: usize,
    col: usize,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let mut pt = marker(ui, g, ordinal);
    pt.x += px(49. + g.width[..col].iter().sum::<f32>() + g.width[col] / 2.);
    pt
}

pub(super) fn click_first_cell(ui: &mut VisualTestContext, view: &str, expected: &str) {
    let g = grid(ui, view);
    assert_eq!(g.data[0][0], expected);
    let pt = at(ui, &g, 1, 0);
    ui.simulate_click(pt, Modifiers::default());
}

pub(super) fn edit(ui: &mut VisualTestContext, view: &str, row: usize, col: usize, value: &str) {
    eprintln!("editing row {row}, column {col}");
    let inputs = Rc::new(RefCell::new(Vec::new()));
    let observe = ui.update(|_, cx| {
        let inputs = inputs.clone();
        cx.observe_new::<InputState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
    });
    let g = grid(ui, view);
    let pt = at(ui, &g, row + 1, col);
    ui.simulate_click(pt, Modifiers::default());
    ui.simulate_keystrokes("enter");
    until(ui, view, |g, ui| {
        g.data[row][col].starts_with("draft:")
            && ui.update(|w, cx| {
                inputs
                    .borrow()
                    .iter()
                    .filter_map(|e| e.upgrade())
                    .any(|input| input.read(cx).focus_handle(cx).is_focused(w))
            })
    });
    drop(observe);
    ui.update(|w, cx| {
        let input = inputs
            .borrow()
            .iter()
            .filter_map(|e| e.upgrade())
            .find(|input| input.read(cx).focus_handle(cx).is_focused(w))
            .unwrap();
        input.update(cx, |field, cx| {
            let len = field.value().encode_utf16().count();
            field.replace_text_in_range(Some(0..len), value, w, cx);
        });
    });
    until(ui, view, |g, _| {
        g.data[row][col] == format!("draft:{value}")
    });
    ui.simulate_keystrokes("enter");
    until(ui, view, |g, _| {
        g.data[row][col] == value && inputs.borrow().iter().all(|e| e.upgrade().is_none())
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg (original V1 0.3.6)"]
fn original_sqlite_customers_roundtrip() {
    exercise(roundtrip);
}

fn exercise(check: fn(&mut VisualTestContext, &str, &std::path::Path)) {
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
    check(&mut ui, &view, &storage);
    let (mount, tree) = ui.read(|cx| {
        (
            views::mount(&view, cx),
            Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
        )
    });
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none()
    });
    drop(host);
    drop(runtime);
    close_plugin_window(app, shell, ui);
}

fn roundtrip(ui: &mut VisualTestContext, view: &str, storage: &std::path::Path) {
    super::source_sample::launch(ui, view, storage).unwrap();
    open(ui, view);
    let g = grid(ui, view);
    assert_eq!(g.names(), BASE);
    let original = g.data.clone();
    let sort = at(ui, &g, 0, 1);
    ui.simulate_click(sort, Modifiers::default());
    until(ui, view, |g, _| {
        g.has("↑") && g.names() == [BASE[0], BASE[2], BASE[1]]
    });
    click(ui, "plugin-button-Click to clear ORDER BY");
    until(ui, view, |g, _| !g.has("↑") && g.names() == BASE);
    click(ui, ADD);
    until(ui, view, |g, _| g.has("+1 insert") && g.data.len() == 4);
    for (col, value) in [
        (1, NAME),
        (2, EMAIL),
        (3, "standard"),
        (4, "2025-04-01 00:00:00"),
    ] {
        edit(ui, view, 3, col, value);
    }
    commit(ui, view);
    let g = grid(ui, view);
    let row = g.locate();
    assert_eq!(g.data[row][1], NAME);
    assert_eq!(g.data[row][0], "4");
    edit(ui, view, row, 1, REVISION);
    until(ui, view, |g, _| g.has("~1 cell"));
    commit(ui, view);
    let g = grid(ui, view);
    let row = g.locate();
    assert_eq!(g.data[row][1], REVISION);
    let selected = marker(ui, &g, row + 1);
    ui.simulate_click(selected, Modifiers::default());
    // The accessible name stays fixed, while the visible count is a
    // separate child. Require exactly one selected row before deletion.
    let remove = "plugin-button-Delete Selected";
    until(ui, view, |g, ui| {
        g.has("Delete Selected (1)") && ui.debug_bounds(remove).is_some()
    });
    click(ui, remove);
    until(ui, view, |g, _| g.has("-1 delete"));
    commit(ui, view);
    let g = grid(ui, view);
    assert_eq!(g.names(), BASE);
    assert_eq!(
        g.data, original,
        "the three existing demo rows must not change"
    );
    assert!(!g.has(EMAIL));
    close(ui, view);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg (original V1 0.3.6)"]
fn original_sqlite_large_table_scroll_edit_and_release() {
    exercise(large_table);
}

fn seed(ui: &mut VisualTestContext, view: &str, storage: &std::path::Path) {
    let inputs = Rc::new(RefCell::new(Vec::new()));
    let watch = ui.update(|_, cx| {
        let inputs = inputs.clone();
        cx.observe_new::<TextareaState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
    });
    // launch() checks that the only open connection is an in-memory SQLite demo.
    super::source_sample::launch(ui, view, storage).unwrap();
    drop(watch);
    let editor = ui.read(|cx| {
        inputs
            .borrow()
            .iter()
            .filter_map(|e| e.upgrade())
            .find(|e| e.read(cx).value().trim() == "-- Connected to Sample SQLite (SQLite 3.49.1)")
            .unwrap()
    });
    if std::env::var("NETCATTY_ROWS_WHEEL").as_deref() == Ok("1") {
        wheel::replay(ui, view, &editor);
    }
    // Keep the single-statement load as the default. Replaying the same
    // total in increasing batches separates setup cost from grid rendering.
    // Distinct counts make stale status messages fail the next assertion.
    let ends: &[usize] = if std::env::var_os("NETCATTY_ROWS_PROFILE_SEED").as_deref()
        == Some(std::ffi::OsStr::new("1"))
    {
        &[1003, 3003, 6003, 10000]
    } else {
        &[10000]
    };
    let mut start = 4;
    for &end in ends {
        let insert = format!("INSERT INTO customers(name,email,tier) WITH RECURSIVE n(i) AS (VALUES({start}) UNION ALL SELECT i+1 FROM n WHERE i<{end}) SELECT 'Virtual ' || i, 'virtual' || i || '@example.invalid', 'standard' FROM n");
        let count = end - start + 1;
        let at = ui.read(|cx| editor.read(cx).input_bounds().center());
        ui.simulate_click(at, Modifiers::default());
        ui.update(|w, cx| {
            editor.update(cx, |s, cx| {
                assert!(s.focus_handle(cx).is_focused(w));
                let len = s.value().encode_utf16().count();
                s.replace_text_in_range(Some(0..len), &insert, w, cx);
            })
        });
        until(ui, view, |g, _| g.query.as_deref() == Some(insert.as_str()));
        let expected = format!("{count} rows affected");
        let started = std::time::Instant::now();
        eprintln!("seed {count} rows started");
        click(ui, "plugin-button-Cmd/Ctrl + Enter");
        until(ui, view, |g, _| {
            g.labels.iter().any(|s| s.contains(&expected))
        });
        eprintln!("seed {count} rows confirmed in {:?}", started.elapsed());
        start = end + 1;
    }
}

fn page_of_500(ui: &mut VisualTestContext, view: &str) {
    open(ui, view);
    until(ui, view, |g, _| g.has("Page 1 / 200"));
    click(ui, "plugin-select-3");
    for key in ["down", "down", "enter"] {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_keystrokes(key);
    }
    until(ui, view, |g, _| {
        g.has("Page 1 / 20") && g.has("Ada Lovelace")
    });
}

fn scroll(ui: &mut VisualTestContext, view: &str, bottom: bool) {
    let g = grid(ui, view);
    let position = at(ui, &g, 5, 1);
    let previous = ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
    ui.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(if bottom { -50000. } else { 50000. }))),
        ..Default::default()
    });
    until(ui, view, |g, _| {
        let Some(first) = g.data.first() else {
            return false;
        };
        let last = g.data.last().unwrap();
        previous.upgrade().is_none()
            && g.data.len() < 50
            && if bottom {
                first[0] != "1" && last[0] == "500"
            } else {
                first[0] == "1" && last[0] != "500"
            }
    });
}

fn large_table(ui: &mut VisualTestContext, view: &str, storage: &std::path::Path) {
    seed(ui, view, storage);
    let rounds = std::env::var("NETCATTY_ROWS_ROUNDS")
        .map(|s| s.parse::<usize>().unwrap())
        .unwrap_or(2);
    assert!((1..=1000).contains(&rounds));
    for cycle in 1..=rounds {
        if cycle % 10 == 1 {
            page_of_500(ui, view);
        }
        scroll(ui, view, true);
        let g = grid(ui, view);
        let row = 4;
        let id = g.data[row][0].clone();
        assert_eq!(g.data[row][1], format!("Virtual {id}"));
        let pending = format!("Edit {cycle}");
        edit(ui, view, row, 1, &pending);
        until(ui, view, |g, _| g.has("~1 cell"));
        scroll(ui, view, false);
        assert!(!grid(ui, view).has(&pending));
        scroll(ui, view, true);
        until(ui, view, |g, _| {
            g.data.iter().any(|r| r[0] == id && r[1] == pending)
        });
        click(ui, "plugin-button-Undo (Cmd/Ctrl+Z)");
        until(ui, view, |g, _| {
            !g.has("~1 cell")
                && g.data
                    .iter()
                    .any(|r| r[0] == id && r[1] == format!("Virtual {id}"))
        });
        scroll(ui, view, false);
        if cycle == 1 && std::env::var("NETCATTY_ROWS_WHEEL").as_deref() == Ok("1") {
            wheel::row_selection(ui, view);
        }
        if cycle % 10 == 0 || cycle == rounds {
            close(ui, view);
        }
        finish_input_cycle(ui, cycle);
        if cycle % 10 == 0 {
            eprintln!("database completed {cycle} cycles");
        }
    }
}

mod create;
mod menus;
mod wheel;

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn sqlite_sorted_row_event() {
    exercise(|ui, view, storage| {
        let control = std::env::var("NETCATTY_SORTED_ROW_CONTROL").as_deref() == Ok("1");
        super::source_sample::launch(ui, view, storage).unwrap();
        open(ui, view);
        let initial = grid(ui, view);
        assert_eq!(initial.names(), BASE);
        let old = &initial.cell_ids[1][1];
        let sort = at(ui, &initial, 0, 1);
        ui.simulate_click(sort, Modifiers::default());
        until(ui, view, |g, _| {
            g.has("↑") && g.names() == [BASE[0], BASE[2], BASE[1]]
        });
        let sorted = grid(ui, view);
        assert_eq!(&sorted.cell_ids[1][1] == old, control);
        ui.update(|_, cx| {
            views::send_semantic(
                view,
                &views::mount(view, cx),
                serde_json::json!({"type":"dblclick", "nodeId":old.as_ref()}),
                cx,
            )
            .unwrap();
        });
        if control {
            until(ui, view, |g, _| g.data[1][1] == "draft:Grace Hopper");
            eprintln!("old double click on 林徽因 opened Grace Hopper");
        } else {
            // Let a separate, valid row selection make the event queue observable.
            let checkbox = marker(ui, &sorted, 1);
            ui.simulate_click(checkbox, Modifiers::default());
            until(ui, view, |g, _| g.has("Delete Selected (1)"));
            assert_eq!(grid(ui, view).data, sorted.data);
            let point = at(ui, &grid(ui, view), 3, 1);
            ui.simulate_click(point, Modifiers::default());
            ui.simulate_keystrokes("enter");
            until(ui, view, |g, _| g.data[2][1] == "draft:林徽因");
            eprintln!("stale double click ignored, fresh edit opened 林徽因");
        }
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn sqlite_staged_sort() {
    exercise(|ui, view, storage| {
        super::source_sample::launch(ui, view, storage).unwrap();
        open(ui, view);
        click(ui, ADD);
        until(ui, view, |g, _| g.has("+1 insert") && g.data.len() == 4);
        edit(ui, view, 3, 1, NAME);
        let sort = at(ui, &grid(ui, view), 0, 1);
        ui.simulate_click(sort, Modifiers::default());
        if std::env::var("NETCATTY_STAGED_SORT_CONTROL").as_deref() == Ok("1") {
            until(ui, view, |g, _| {
                g.has("↑") && !g.has("+1 insert") && g.names() == [BASE[0], BASE[2], BASE[1]]
            });
            eprintln!("original sort discarded staged insert");
            return;
        }
        until(ui, view, |g, _| {
            g.has("Commit or discard pending changes before reloading the table.")
                && g.has("+1 insert")
                && !g.has("↑")
        });
        assert_eq!(grid(ui, view).data[3][1], NAME);
        click(ui, "plugin-button-Discard");
        until(ui, view, |g, _| !g.has("+1 insert") && g.names() == BASE);
        // The SDK debounces sort intents on the same header for 500 ms.
        std::thread::sleep(std::time::Duration::from_millis(550));
        let sort = at(ui, &grid(ui, view), 0, 1);
        ui.simulate_click(sort, Modifiers::default());
        until(ui, view, |g, _| {
            g.has("↑") && g.names() == [BASE[0], BASE[2], BASE[1]]
        });
        eprintln!("insert retained until discard, then sort completed");
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires a GPUI Database package"]
fn sqlite_pending_tab_close() {
    exercise(|ui, view, storage| {
        super::source_sample::launch(ui, view, storage).unwrap();
        open(ui, view);
        click(ui, ADD);
        until(ui, view, |g, _| g.has("+1 insert") && g.data.len() == 4);
        edit(ui, view, 3, 1, NAME);
        let control = std::env::var("NETCATTY_TAB_CLOSE_CONTROL").unwrap_or_default();
        for (mode, command) in [
            ("single", CLOSE),
            ("others", "plugin-button-Close Others"),
            ("all", "plugin-button-Close All"),
        ] {
            if !control.is_empty() && mode != control {
                continue;
            }
            eprintln!("attempting {mode} with pending insert");
            if command != CLOSE {
                let at = ui.debug_bounds("plugin-button-Sample SQLite — Query 1").unwrap().center();
                ui.simulate_mouse_move(at, None, Modifiers::default());
                ui.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
                ui.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
                wait_for(ui, |ui| ui.debug_bounds(command).is_some());
            }
            let before = ui.read(|cx| views::semantic_state(view, cx).unwrap().acknowledged());
            click(ui, command);
            wait_for(ui, |ui| {
                ui.read(|cx| views::semantic_state(view, cx).unwrap().acknowledged() > before)
                    && ui.debug_bounds("plugin-popover").is_none()
            });
            assert!(ui.debug_bounds(CLOSE).is_some(), "{mode} closed a table with staged edits");
            until(ui, view, |g, _| {
                g.has("Commit or discard pending changes before closing the table.")
                    && g.has("+1 insert") && g.data.len() == 4 && g.data[3][1] == NAME
            });
        }
        click(ui, "plugin-button-Discard");
        until(ui, view, |g, _| !g.has("+1 insert") && g.names() == BASE);
        close(ui, view);
        open(ui, view);
        assert_eq!(grid(ui, view).names(), BASE);
        close(ui, view);
    });
}
