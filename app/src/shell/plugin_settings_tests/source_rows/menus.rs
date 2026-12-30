//! V1 table menus have per-instance React anchors. Keep the table mounted
//! while switching columns, opening a nested select and filtering real rows.
use super::*;
use gpui_kit::test::TestQueryExt;

const MENU: &str = "plugin-popover";
const COLUMNS: &str = "plugin-button-Columns";
const EXPORT: &str = "plugin-button-Export";
const FILTER: &str = "plugin-button-Distinct Values Filter";

fn show(ui: &mut VisualTestContext, view: &str, trigger: &'static str, width: f32) {
    assert!(ui.debug_bounds(MENU).is_none());
    click(ui, trigger);
    until(ui, view, |_, ui| {
        ui.debug_bounds(MENU)
            .is_some_and(|r| r.size.height > px(20.))
    });
    let anchor = ui.debug_bounds(trigger).unwrap();
    let popup = ui.debug_bounds(MENU).unwrap();
    assert_eq!(popup.size.width, px(width));
    assert!(
        (popup.top() - anchor.bottom() - px(4.)).as_f32().abs() <= 1.,
        "{popup:?} vs {anchor:?}"
    );
    assert!(popup.left() <= anchor.center().x && popup.right() >= anchor.center().x);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_sqlite_column_menus() {
    exercise(|ui, view, storage| {
        super::super::source_sample::launch(ui, view, storage).unwrap();
        open(ui, view);
        let original = grid(ui, view).data;
        assert_eq!(original[0].len(), 5);
        show(ui, view, COLUMNS, 230.);
        let panel = ui.debug_bounds(MENU).unwrap();
        let g = grid(ui, view);
        let names = g
            .check_labels
            .iter()
            .filter(|(i, _)| panel.contains(&checkbox(ui, *i).center()))
            .collect::<Vec<_>>();
        assert_eq!(
            names.len(),
            5,
            "Expected a named checkbox for each visible column: {names:?}"
        );
        let email = checkbox_named(ui, view, "email");
        ui.simulate_click(email, Modifiers::default());
        let mut hidden = original.clone();
        for r in &mut hidden {
            r.remove(2);
        }
        until(ui, view, |g, ui| {
            g.data == hidden && ui.debug_bounds("plugin-button-Show All").is_some()
        });
        click(ui, "plugin-button-Show All");
        until(ui, view, |g, ui| {
            g.data == original && ui.debug_bounds("plugin-button-Show All").is_none()
        });
        click(ui, COLUMNS);
        until(ui, view, |g, ui| {
            !g.has("Visible Columns") && ui.debug_bounds(MENU).is_none()
        });
        show(ui, view, EXPORT, 210.);
        until(ui, view, |_, ui| {
            ui.debug_bounds("plugin-button-Export XLSX").is_some()
        });
        ui.simulate_keystrokes("escape");
        until(ui, view, |g, ui| {
            !g.has("Export XLSX") && ui.debug_bounds(MENU).is_none()
        });
        show(ui, view, FILTER, 250.);
        click(ui, "plugin-select-5");
        ui.simulate_keystrokes("escape");
        until(ui, view, |_, ui| {
            ui.debug_bounds("plugin-select-5").is_some()
                && ui.update(|w, _| {
                    w.find_all_by_role(gpui_kit::Role::ComboBox)
                        .iter()
                        .any(|b| b.label() == Some("id") && b.expanded() == Some(false))
                })
        });
        click(ui, "plugin-select-5");
        for key in ["down", "enter"] {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_keystrokes(key);
        }
        let item = "plugin-button-林徽因";
        until(ui, view, |_, ui| ui.debug_bounds(item).is_some());
        click(ui, item);
        until(ui, view, |g, ui| {
            g.names() == [BASE[1]] && ui.debug_bounds(MENU).is_none()
        });
        click(ui, "plugin-button-Clear");
        until(ui, view, |g, _| g.data == original);
        close(ui, view);
    });
}
