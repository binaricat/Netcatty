//! Read only the name of each fixture database. No grant changes, no writes.
//! The normal CRUD flow follows, so restoration must happen before returning.
use super::*;

pub(super) fn read_two_databases(page: &mut Live<'_>) {
    const SQL: &str = "SELECT CONCAT('db:', LOWER(DATABASE())) AS active_name";
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), SQL);
    page.text("Multi-DB");
    click(page.ui, "plugin-button-Multi-DB Batch Execute");
    page.text("Target Databases");
    page.wait("two named databases", |nodes| {
        ["probe", "information_schema"].iter().all(|name| {
            nodes.iter().any(|n| {
                n.kind == "Checkbox"
                    && n.props["layout"]["ariaLabel"]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case(name))
            })
        })
    });
    for (i, name) in ["probe", "information_schema"].iter().enumerate() {
        let point = super::super::source_rows::checkbox_named(page.ui, page.view, name);
        page.ui.simulate_click(point, Modifiers::default());
        page.text(&format!("Run ({})", i + 1));
    }
    click(page.ui, "plugin-button-Run (2)");
    page.text("db:probe");
    page.text("Result 2");
    click(page.ui, "plugin-button-Result 2");
    page.text("db:information_schema");
    click(page.ui, "plugin-button-Export");
    page.text("Export XLSX");
    assert_eq!(
        page.ui.debug_bounds("plugin-popover").unwrap().size.width,
        px(210.)
    );
    page.ui.simulate_keystrokes("escape");
    page.wait("export menu dismissed", |nodes| {
        !nodes.iter().any(|n| n.kind == "Popover")
    });
    page.change(
        "Textarea",
        |n| n.props["retainedKeys"].is_array(),
        "SELECT CONCAT('restored:', LOWER(DATABASE())) AS active_name",
    );
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    page.text("restored:probe");
    eprintln!("multi-db: both result sets, export menu and original database verified");
}
