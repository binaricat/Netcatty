//! Save two credential-free drafts in this test's disposable profile only.
//! Never invoke Test or Save & Connect. Measure the real notice and button.
use super::*;
use gpui_kit::{test::TestQueryExt, Role};

const SAVE: &str = "plugin-button-Save";
const CLOSE: &str = "plugin-button-Close";

fn draft(ui: &mut VisualTestContext) {
    for selector in ["plugin-button-New", "plugin-button-Graph & AI", "plugin-button-Neo4j"] {
        wait_for(ui, |ui| ui.debug_bounds(selector).is_some());
        click(ui, selector);
    }
    wait_for(ui, |ui| ui.debug_bounds(SAVE).is_some());
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_notice_allows_clicking_covered_control() {
    exercise(
        "database",
        Check::Palette(|ui, view, _| {
            draft(ui);
            click(ui, SAVE);
            wait_for(ui, |ui| ui.debug_bounds(CLOSE).is_none());
            draft(ui);
            let save = ui.debug_bounds(SAVE).unwrap();
            let notice = ui.update(|w, _| {
                let statuses = w.find_all_by_role(Role::Status);
                for s in &statuses {
                    eprintln!("status: {:?} {:?}", s.label(), s.bounds());
                }
                statuses.iter().find(|s| s.label().is_some_and(|t| t.contains("Saved connection: Neo4j Local")))
                    .expect("first notice must still be visible").bounds()
            });
            let pos = save.intersect(&notice).center();
            assert!(save.contains(&pos) && notice.contains(&pos), "no overlap {save:?} {notice:?}");
            eprintln!("save at {save:?} covered at {pos:?}");
            let old = ui.read(|cx| std::sync::Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
            ui.simulate_click(pos, Modifiers::default());
            wait_for(ui, |ui| {
                ui.debug_bounds(CLOSE).is_none() && old.upgrade().is_none() &&
                ui.update(|w, _| w.find_all_by_role(Role::Status).iter().any(|s| {
                    s.label().is_some_and(|t| t.matches("Saved connection: Neo4j Local").count() == 2)
                }))
            });
        }),
    );
}
