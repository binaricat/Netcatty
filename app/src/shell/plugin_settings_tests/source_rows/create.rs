//! Exercise V1's table designer against the bundled in-memory SQLite demo.
//! All schema mutations go through the drawer. The editor runs only metadata queries.
mod keys;
mod traversal;
use super::*;
use gpui_kit::test::TestQueryExt;

const CREATE: &str = "plugin-button-Create Table";
const ADD_COLUMN: &str = "plugin-button-Add Column";
const VERIFY: &str = "SELECT group_concat(name || ':' || type, '|') AS verified_schema FROM (SELECT name, type FROM pragma_table_info('qa_designer') ORDER BY cid)";
const SCHEMA: &str = "id:INTEGER|caption:TEXT|memo:TEXT";

fn preview(ui: &VisualTestContext, view: &str) -> Option<String> {
    ui.read(|cx| {
        let tree = views::semantic_state(view, cx).unwrap();
        let mut stack = tree.roots().to_vec();
        while let Some(id) = stack.pop() {
            let node = tree.node(&id).unwrap();
            if node.kind == "Textarea" && node.props["readOnly"] == true {
                return node.props["value"].as_str().map(str::to_owned);
            }
            stack.extend(node.children.iter().cloned());
        }
        None
    })
}

fn menu(ui: &mut VisualTestContext, view: &str) {
    let row = ui
        .debug_bounds("plugin-button-main")
        .unwrap_or_else(|| panic!("Expected main schema: {:?}", grid(ui, view).buttons));
    let at = point(row.left() + px(50.), row.center().y);
    ui.simulate_mouse_move(at, None, Modifiers::default());
    ui.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    until(ui, view, |_, ui| ui.debug_bounds(CREATE).is_some());
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg (original V1 0.3.6)"]
fn original_sqlite_create_table_using_designer() {
    exercise(|ui, view, storage| {
        let editors = Rc::new(RefCell::new(Vec::new()));
        let watch_editors = ui.update(|_, cx| {
            let editors = editors.clone();
            cx.observe_new::<TextareaState>(move |_, _, cx| {
                editors.borrow_mut().push(cx.weak_entity())
            })
        });
        super::super::source_sample::launch(ui, view, storage).unwrap();
        let query = ui.read(|cx| {
            editors
                .borrow()
                .iter()
                .filter_map(|e| e.upgrade())
                .find(|e| {
                    e.read(cx).value().trim() == "-- Connected to Sample SQLite (SQLite 3.49.1)"
                })
                .unwrap()
        });
        menu(ui, view);
        let fields = Rc::new(RefCell::new(Vec::new()));
        let watch_fields = ui.update(|_, cx| {
            let fields = fields.clone();
            cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
        });
        click(ui, CREATE);
        until(ui, view, |g, ui| {
            g.has("Table Name") && ui.debug_bounds(ADD_COLUMN).is_some()
        });
        eprintln!(
            "designer controls: {:?}, preview {:?}",
            grid(ui, view).buttons,
            preview(ui, view)
        );
        until(ui, view, |_, ui| {
            preview(ui, view).is_some_and(|s| s.contains("\"new_table\""))
        });
        traversal::replay(ui, view, &fields);
        menu(ui, view);
        click(ui, CREATE);
        until(ui, view, |_, ui| {
            preview(ui, view)
                .is_some_and(|ddl| ddl.contains("\"new_table\"") && !ddl.contains("col_3"))
        });
        let replace = |ui: &mut VisualTestContext, old: &str, new: &str| {
            let input = ui.read(|cx| {
                fields
                    .borrow()
                    .iter()
                    .filter_map(|e| e.upgrade())
                    .find(|e| e.read(cx).value().as_ref() == old)
                    .unwrap_or_else(|| panic!("Missing field {old}"))
            });
            let bounds = ui.read(|cx| input.read(cx).input_bounds());
            eprintln!("replace {old} -> {new} at {bounds:?}");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            ui.simulate_click(bounds.center(), Modifiers::default());
            ui.update(|w, cx| {
                input.update(cx, |s, cx| {
                    assert!(s.focus_handle(cx).is_focused(w), "not focused: {old}");
                    s.replace_text_in_range(Some(0..old.encode_utf16().count()), new, w, cx);
                })
            });
            until(ui, view, |_, ui| {
                preview(ui, view).is_some_and(|s| s.contains(&format!("\"{new}\"")))
            });
        };
        replace(ui, "new_table", "qa_designer");
        replace(ui, "name", "caption");
        for (initial, revised) in [("col_3", "memo"), ("col_4", "temporary_col")] {
            click(ui, ADD_COLUMN);
            until(ui, view, |_, ui| {
                preview(ui, view).is_some_and(|s| s.contains(initial))
            });
            replace(ui, initial, revised);
        }
        drop(watch_fields);
        drop(watch_editors);
        let remove = ui.update(|w, _| {
            let controls = w.find_all_by_label("Remove column");
            assert_eq!(controls.len(), 4);
            controls[3].bounds().center()
        });
        eprintln!("removing temporary column at {remove:?}");
        ui.simulate_click(remove, Modifiers::default());
        until(ui, view, |_, ui| {
            preview(ui, view).is_some_and(|s| !s.contains("temporary_col"))
        });
        let ddl = preview(ui, view).unwrap();
        eprintln!("read-only DDL: {ddl}");
        assert!(ddl.starts_with("CREATE TABLE IF NOT EXISTS \"qa_designer\""));
        for expected in [
            "\"id\" INTEGER PRIMARY KEY",
            "\"caption\" TEXT NOT NULL",
            "\"memo\" TEXT",
        ] {
            assert!(ddl.contains(expected));
        }
        let editor = ui.read(|cx| {
            editors
                .borrow()
                .iter()
                .filter_map(|e| e.upgrade())
                .find(|e| e.read(cx).value().as_ref() == ddl)
                .unwrap()
        });
        let bounds = ui.read(|cx| editor.read(cx).input_bounds());
        eprintln!("preview at {bounds:?}");
        ui.simulate_click(bounds.center(), Modifiers::default());
        ui.update(|w, cx| assert!(editor.read(cx).focus_handle(cx).is_focused(w)));
        ui.simulate_input("x");
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(editor.read(cx).value().as_ref(), ddl));
        assert_eq!(preview(ui, view).as_deref(), Some(ddl.as_str()));
        let old = editor.downgrade();
        drop(editor);
        let key_fields = keys::edit(ui, view);
        click(ui, CREATE);
        until(ui, view, |g, ui| {
            g.has("qa_designer") && ui.debug_bounds(ADD_COLUMN).is_none()
        });
        until(ui, view, |_, _| {
            old.upgrade().is_none()
                && fields
                    .borrow()
                    .iter()
                    .chain(&key_fields)
                    .all(|i| i.upgrade().is_none())
        });
        eprintln!(
            "created table, released preview and {} form fields",
            fields.borrow().len() + key_fields.len()
        );
        let run = |ui: &mut VisualTestContext, sql: &str| {
            let center = ui.read(|cx| query.read(cx).input_bounds().center());
            ui.simulate_click(center, Modifiers::default());
            ui.update(|w, cx| {
                query.update(cx, |s, cx| {
                    assert!(s.focus_handle(cx).is_focused(w));
                    let len = s.value().encode_utf16().count();
                    s.replace_text_in_range(Some(0..len), sql, w, cx);
                })
            });
            until(ui, view, |g, _| g.query.as_deref() == Some(sql));
            click(ui, "plugin-button-Cmd/Ctrl + Enter");
        };
        run(ui, VERIFY);
        until(ui, view, |g, _| g.has(SCHEMA));
        eprintln!("SQLite schema read back: {SCHEMA}");
        run(ui, keys::VERIFY);
        until(ui, view, |g, _| {
            g.has(keys::PRIMARY) && g.has(keys::FOREIGN)
        });
        eprintln!(
            "SQLite keys read back: {} / {}",
            keys::PRIMARY,
            keys::FOREIGN
        );
    });
}
