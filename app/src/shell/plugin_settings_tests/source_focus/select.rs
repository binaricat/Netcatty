//! Reposition a live menu after a window resize. No connection or save.
use super::super::source_connection::has;
use super::*;
use gpui_kit::{test::TestQueryExt, Role};

const PROTOCOL: &str = "plugin-select-2";
const CLOSE: &str = "plugin-button-Close";

// Inspect the painted panel as well as the trigger's expanded state.
// The shared select's deferred rows have no GPUI test-query bindings.
fn expanded(ui: &mut VisualTestContext) -> bool {
    ui.update(|w, _| {
        w.find_all_by_role(Role::ComboBox)
            .iter()
            .any(|n| n.label() == Some("Protocol") && n.expanded() == Some(true))
    })
}

fn panel(ui: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    let trigger = ui.debug_bounds(PROTOCOL)?;
    ui.update(|w, _| {
        let scale = w.scale_factor();
        w.painted_quads().into_iter().rev().find_map(|q| {
            let b = q.bounds.map(|v| px(v.0 / scale));
            let gap = (b.top() - trigger.bottom()).max(trigger.top() - b.bottom());
            (gap >= px(0.)
                && gap < px(10.)
                && b.left() < trigger.center().x
                && b.right() > trigger.center().x
                && b.size.height >= px(50.)
                && b.size.height <= px(110.)
                && b.size.width >= px(130.))
            .then_some(b)
        })
    })
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_protocol_menu_follows_resize_and_releases_focus() {
    exercise(
        "database",
        Check::Palette(|ui, view, _| {
            ui.simulate_resize(size(px(1440.), px(1100.)));
            ui.update(|w, cx| w.render_frame(cx));
            for selector in [
                "plugin-button-New",
                "plugin-button-Graph & AI",
                "plugin-button-Neo4j",
            ] {
                wait_for(ui, |ui| ui.debug_bounds(selector).is_some());
                click(ui, selector);
            }
            wait_for(ui, |ui| ui.debug_bounds(PROTOCOL).is_some());
            let original = ui.debug_bounds(PROTOCOL).unwrap();
            click(ui, PROTOCOL);
            wait_for(ui, |ui| expanded(ui) && panel(ui).is_some());
            let first = panel(ui).unwrap();
            let old = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            eprintln!("before resize: {original:?}, {first:?}");
            ui.simulate_resize(size(px(980.), px(736.)));
            wait_for(ui, |ui| {
                ui.debug_bounds(PROTOCOL)
                    .is_some_and(|b| b.left() != original.left())
            });
            wait_for(ui, |ui| expanded(ui) && panel(ui).is_some());
            let trigger = ui.debug_bounds(PROTOCOL).unwrap();
            let item = panel(ui).unwrap();
            eprintln!("after resize: {trigger:?}, {item:?}");
            assert!(first.top() >= original.bottom() && item.bottom() <= trigger.top());
            // Use the visible part of the field, clear of the pinned footer.
            let footer = ui.debug_bounds("plugin-button-Save & Connect").unwrap();
            let pos = point(trigger.center().x, trigger.top() + px(6.));
            eprintln!("second press {pos:?}, footer {footer:?}");
            assert!(pos.y < footer.top() - px(13.));
            ui.simulate_click(pos, Modifiers::default());
            wait_for(ui, |ui| {
                !expanded(ui) && panel(ui).is_none() && old.upgrade().is_none()
            });
            let field = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            ui.simulate_keystrokes("space");
            wait_for(ui, |ui| expanded(ui) && panel(ui).is_some());
            ui.simulate_keystrokes("down");
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_keystrokes("enter");
            wait_for(ui, |ui| {
                !expanded(ui)
                    && panel(ui).is_none()
                    && ui.update(|w, _| field.upgrade().is_some_and(|f| f.is_focused(w)))
            });
            wait_for(ui, |ui| {
                ui.read(|cx| {
                    let tree = views::semantic_state(view, cx).unwrap();
                    has(&tree, "Select", "http") && has(&tree, "Input", "7474")
                })
            });
            // Shrink the form until the trigger is completely clipped. A
            // detached menu must not float above unrelated fields or keep
            // intercepting arrows and Escape after its anchor disappears.
            ui.simulate_keystrokes("space");
            wait_for(ui, |ui| expanded(ui) && panel(ui).is_some());
            let popup = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            ui.simulate_resize(size(px(980.), px(480.)));
            wait_for(ui, |ui| ui.debug_bounds(PROTOCOL).unwrap().top() > px(480.));
            for _ in 0..3 {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            }
            assert!(
                !expanded(ui) && popup.upgrade().is_none(),
                "detached menu retained"
            );
            assert!(ui.debug_bounds(CLOSE).is_some());
            let tree =
                ui.read(|cx| std::sync::Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| {
                ui.debug_bounds(CLOSE).is_none()
                    && field.upgrade().is_none()
                    && tree.upgrade().is_none()
            });
        }),
    );
}
