//! Exercise cursor-relative placement in a real, offset plugin viewport.
//! All commands target the isolated SQLite sample. No query is executed.
use super::*;

const MENU: &str = "plugin-popover";
const GENERATE: &str = "plugin-button-Generate SELECT";
const SQL: &str = "SELECT * FROM \"customers\" LIMIT 100;";

fn open(ui: &mut VisualTestContext, view: &str) -> std::sync::Weak<SemanticView> {
    let row = ui
        .debug_bounds("plugin-button-customers")
        .expect("customers table");
    let at = point(row.left() + px(50.), row.center().y);
    ui.simulate_mouse_move(at, None, Modifiers::default());
    ui.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    wait_for(ui, |ui| ui.debug_bounds(GENERATE).is_some());
    let popup = ui.debug_bounds(MENU).unwrap();
    assert_eq!(popup.size, gpui_kit::size(px(220.), px(394.)));
    assert!(
        (popup.left() - at.x).as_f32().abs() <= 1.,
        "{popup:?} vs {at:?}"
    );
    assert!(
        (popup.top() - at.y - px(2.)).as_f32().abs() <= 1.,
        "{popup:?} vs {at:?}"
    );
    for name in [
        "plugin-button-Open Data",
        "plugin-button-Analyze in BI Dashboard",
        "plugin-button-Refresh",
    ] {
        assert!(
            popup.contains(&ui.debug_bounds(name).unwrap().center()),
            "{name}"
        );
    }
    ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()))
}

fn closed(ui: &mut VisualTestContext, tree: std::sync::Weak<SemanticView>) {
    wait_for(ui, |ui| {
        ui.debug_bounds(MENU).is_none()
            && ui.debug_bounds(GENERATE).is_none()
            && tree.upgrade().is_none()
    });
}

pub(super) fn exercise(ui: &mut VisualTestContext, view: &str, editor: &Entity<TextareaState>) {
    let cycles = if std::env::var("NETCATTY_CONTEXT_CYCLES").as_deref() == Ok("1") {
        100
    } else {
        2
    };
    for cycle in 1..=cycles {
        let bounds = ui.read(|cx| editor.read(cx).input_bounds());
        ui.simulate_click(bounds.center(), Modifiers::default());
        let tree = open(ui, view);
        if cycle % 2 == 1 {
            ui.simulate_keystrokes("escape");
        } else {
            let button = ui.debug_bounds("plugin-button-customers").unwrap();
            let outside = point(button.left(), button.bottom() + px(260.));
            assert!(!ui.debug_bounds(MENU).unwrap().contains(&outside));
            ui.simulate_click(outside, Modifiers::default());
        }
        closed(ui, tree);
        ui.read(|cx| assert_eq!(editor.read(cx).value().as_ref(), QUERY));
        finish_input_cycle(ui, cycle);
        if cycle % 10 == 0 {
            eprintln!("database completed {cycle} cycles");
        }
    }
    let tree = open(ui, view);
    click(ui, GENERATE);
    closed(ui, tree);
    wait_for(ui, |ui| {
        ui.read(|cx| {
            let Some(tree) = views::semantic_state(view, cx) else {
                return false;
            };
            let mut ids = tree.roots().to_vec();
            while let Some(id) = ids.pop() {
                let node = tree.node(&id).unwrap();
                if node.kind == "Textarea" && node.props["value"] == SQL {
                    return true;
                }
                ids.extend_from_slice(&node.children);
            }
            false
        })
    });
}
