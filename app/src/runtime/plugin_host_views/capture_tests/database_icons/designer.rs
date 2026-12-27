//! Original Database drawer, native pointer and text input on the in-memory sample.
use super::*;
use gpui_kit::{component::input::InputState, EntityInputHandler, Focusable};
use std::{cell::RefCell, rc::Rc};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    query: impl Fn(&mut HeadlessAppContext, &str),
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (create, add, foreign, toast) = if locale == "en" {
        (
            "Create Table",
            "Add Column",
            "Add Foreign Key",
            "Connected: Sample SQLite",
        )
    } else {
        ("新建数据表", "新增列", "新增外键", "已连接: Sample SQLite")
    };
    let end = Instant::now() + Duration::from_secs(8);
    while app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        find(&tree, tree.roots(), "textPrefix", toast).is_some()
    }) {
        assert!(Instant::now() < end, "connection notice did not expire");
        settle(app, window, view, "text", "customers");
    }
    let bounds = |app: &mut HeadlessAppContext, label: &str| {
        app.update_window(window, |_, w, _| {
            // The dialog and its heading share the submit label. Only the
            // footer control sits below them.
            w.find_all_by_label(label)
                .iter()
                .map(|node| node.bounds())
                .max_by_key(|bounds| f32::from(bounds.center().y).round() as i32)
                .unwrap_or_else(|| panic!("missing {label}"))
        })
        .unwrap()
    };
    let hit = |app: &mut HeadlessAppContext, label: &str| {
        let p = bounds(app, label).center();
        eprintln!("designer click {label} {p:?}");
        press(app, window, MouseButton::Left, p.x.into(), p.y.into());
    };
    let row = bounds(app, "main");
    press(
        app,
        window,
        MouseButton::Right,
        (row.left() + px(50.)).into(),
        row.center().y.into(),
    );
    settle(app, window, view, "text", create);
    let fields = Rc::new(RefCell::new(Vec::new()));
    let observer = app.update(|cx| {
        let fields = fields.clone();
        cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
    });
    hit(app, create);
    settle(app, window, view, "value", "new_table");
    let capture = |app: &mut HeadlessAppContext, stage: &str| {
        let ddl = app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let mut ids = tree.roots().to_vec();
            while let Some(id) = ids.pop() {
                let n = tree.node(&id).unwrap();
                if n.kind == "Textarea" && n.props["readOnly"] == true {
                    return n.props["value"].as_str().unwrap().to_owned();
                }
                ids.extend_from_slice(&n.children);
            }
            panic!("missing SQL preview");
        });
        let points = [add, foreign, create].map(|label| {
            let p = bounds(app, label).center();
            [f32::from(p.x), f32::from(p.y)]
        });
        eprintln!(
            "designer frame {}",
            json!({"stage":stage,"ddl":ddl,"buttons":points})
        );
        snapshot(app, stage);
        ddl
    };
    assert!(capture(app, "design-initial").contains("\"new_table\""));
    let replace = |app: &mut HeadlessAppContext, old: &str, new: &str, placeholder: &str| {
        let input = app.update(|cx| {
            fields
                .borrow()
                .iter()
                .filter_map(|e| e.upgrade())
                .find(|e| {
                    let state = e.read(cx);
                    state.value().as_ref() == old
                        && (placeholder.is_empty()
                            || state.presentation().placeholder().as_ref() == placeholder)
                })
                .unwrap_or_else(|| panic!("missing {old} {placeholder}"))
        });
        let p = app.update(|cx| input.read(cx).input_bounds().center());
        eprintln!("designer input {old} {placeholder} at {p:?} -> {new}");
        press(app, window, MouseButton::Left, p.x.into(), p.y.into());
        app.update_window(window, |_, w, cx| {
            assert!(input.read(cx).focus_handle(cx).is_focused(w));
            input.update(cx, |s, cx| {
                s.replace_text_in_range(Some(0..old.encode_utf16().count()), new, w, cx)
            });
        })
        .unwrap();
        settle(app, window, view, "value", new);
    };
    replace(app, "new_table", "qa_designer", "");
    replace(app, "name", "caption", "");
    hit(app, add);
    settle(app, window, view, "value", "col_3");
    replace(app, "col_3", "memo", "");
    assert!(capture(app, "design-columns").contains("\"memo\" TEXT"));
    hit(app, foreign);
    settle(app, window, view, "placeholder", "ref_table");
    replace(app, "", "memo", "col (e.g. user_id)");
    replace(app, "", "customers", "ref_table");
    drop(observer);
    let ddl = capture(app, "design-key");
    for fragment in [
        "\"id\" INTEGER PRIMARY KEY AUTOINCREMENT",
        "\"caption\" TEXT NOT NULL",
        "FOREIGN KEY (\"memo\") REFERENCES \"customers\" (\"id\")",
    ] {
        assert!(ddl.contains(fragment), "{ddl}");
    }
    hit(app, create);
    settle(app, window, view, "text", "qa_designer");
    assert!(fields.borrow().iter().all(|f| f.upgrade().is_none()));
    eprintln!("designer released {} fields", fields.borrow().len());
    query(
        app,
        r#"SELECT (SELECT group_concat(name || ':' || type || ':' || pk, '|') FROM (SELECT name, type, pk FROM pragma_table_info('qa_designer') ORDER BY cid)) AS columns, "from" || '->' || "table" || '.' || "to" AS relation FROM pragma_foreign_key_list('qa_designer')"#,
    );
    let schema = "id:INTEGER:1|caption:TEXT:0|memo:TEXT:0";
    let relation = "memo->customers.id";
    settle_together(app, window, view, "text", schema, &[("text", relation)]);
    eprintln!("designer SQLite readback {schema} {relation}");
}
