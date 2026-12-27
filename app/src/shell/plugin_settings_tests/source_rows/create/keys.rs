//! All changes are made with the original designer's controls. The V1 drawer
//! exposes no action dropdown; it always supplies SQLite's NO ACTION rule.
use super::*;

const ADD_KEY: &str = "plugin-button-Add Foreign Key";
const COLUMN: &str = "col (e.g. user_id)";
const REF_TABLE: &str = "ref_table";
const REF_COLUMN: &str = "ref_col";
pub(super) const VERIFY: &str = r#"SELECT
 (SELECT group_concat(name || ':' || pk, '|') FROM
  (SELECT name, pk FROM pragma_table_info('qa_designer') ORDER BY cid)) AS key_positions,
 (SELECT group_concat("from" || '->' || "table" || '.' || "to" || ':' || on_delete, '|')
  FROM pragma_foreign_key_list('qa_designer')) AS foreign_keys"#;
pub(super) const PRIMARY: &str = "id:0|caption:1|memo:0";
pub(super) const FOREIGN: &str = "id->customers.id:NO ACTION";

fn expect(ui: &mut VisualTestContext, view: &str, fragment: &str, present: bool) {
    until(ui, view, |_, ui| {
        preview(ui, view).is_some_and(|ddl| ddl.contains(fragment) == present)
    });
    eprintln!("preview contains {fragment:?}: {present}");
}

pub(super) fn key(ui: &mut VisualTestContext, name: &'static str) {
    let keystroke = gpui_kit::Keystroke::parse(name).unwrap();
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    ui.run_until_parked();
}

pub(super) fn edit(
    ui: &mut VisualTestContext,
    view: &str,
) -> Vec<gpui_kit::WeakEntity<InputState>> {
    // Columns have four controls each: PK, Null, Unique, Auto Inc.
    for (ordinal, fragment, enabled) in [
        (3, "AUTOINCREMENT", false),
        (0, "PRIMARY KEY", false),
        (4, "\"caption\" TEXT PRIMARY KEY NOT NULL", true),
    ] {
        let position = checkbox(ui, ordinal).center();
        ui.simulate_click(position, Modifiers::default());
        expect(ui, view, fragment, enabled);
    }
    let fields = Rc::new(RefCell::new(Vec::new()));
    let watch = ui.update(|_, cx| {
        let fields = fields.clone();
        cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
    });
    let add = |ui: &mut VisualTestContext| {
        click(ui, ADD_KEY);
        until(ui, view, |_, _| {
            fields.borrow().iter().filter_map(|f| f.upgrade()).count() == 3
        });
        expect(ui, view, "FOREIGN KEY", false);
    };
    let input = |ui: &mut VisualTestContext, placeholder: &str, before: &str, value: &str| {
        let field = ui.read(|cx| {
            fields
                .borrow()
                .iter()
                .filter_map(|e| e.upgrade())
                .find(|e| e.read(cx).presentation().placeholder().as_ref() == placeholder)
                .unwrap_or_else(|| panic!("Missing {placeholder}"))
        });
        let bounds = ui.read(|cx| field.read(cx).input_bounds());
        eprintln!("key field {placeholder} {before:?} -> {value:?} {bounds:?}");
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
        ui.simulate_click(bounds.center(), Modifiers::default());
        ui.update(|w, cx| {
            field.update(cx, |s, cx| {
                assert!(s.focus_handle(cx).is_focused(w));
                assert_eq!(s.value().as_ref(), before);
                s.replace_text_in_range(Some(0..before.encode_utf16().count()), value, w, cx);
            })
        });
        until(ui, view, |_, ui| {
            ui.read(|cx| field.read(cx).value().as_ref() == value)
        });
    };
    add(ui);
    input(ui, COLUMN, "", "memo");
    expect(ui, view, "FOREIGN KEY", false);
    input(ui, REF_TABLE, "", "products");
    expect(
        ui,
        view,
        r#"FOREIGN KEY ("memo") REFERENCES "products" ("id")"#,
        true,
    );
    input(ui, REF_COLUMN, "id", "sku");
    expect(
        ui,
        view,
        r#"FOREIGN KEY ("memo") REFERENCES "products" ("sku")"#,
        true,
    );
    // The icon after ref_col is an unlabeled delete button. Exercise its
    // normal native keyboard focus and activation instead of using a node id.
    key(ui, "tab");
    key(ui, "enter");
    expect(ui, view, "FOREIGN KEY", false);
    until(ui, view, |_, _| {
        fields.borrow().iter().all(|f| f.upgrade().is_none())
    });
    eprintln!("released temporary foreign key controls");
    add(ui);
    input(ui, COLUMN, "", "id");
    input(ui, REF_TABLE, "", "products");
    expect(
        ui,
        view,
        r#"FOREIGN KEY ("id") REFERENCES "products" ("id")"#,
        true,
    );
    input(ui, REF_TABLE, "products", "customers");
    expect(
        ui,
        view,
        r#"FOREIGN KEY ("id") REFERENCES "customers" ("id") ON DELETE NO ACTION"#,
        true,
    );
    expect(ui, view, "products", false);
    eprintln!("final statement: {}", preview(ui, view).unwrap());
    drop(watch);
    fields.take()
}
