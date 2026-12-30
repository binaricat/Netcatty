// Exercise V1's own Tools menu and table callbacks in a disposable database.
// The export is checked separately in the SDK without opening a file dialog.
use super::*;

const LAUNCH_ER: &str = "plugin-button-ER Diagram";
const EXPORT: &str = "plugin-button-Export SVG";
const OPEN: &str = "plugin-button-Open Data";

#[derive(Debug, Default)]
struct Diagram {
    customer: Option<(f32, f32, f32)>,
    labels: Vec<String>,
    midpoint: Option<(f32, f32)>,
}

impl Diagram {
    fn collect(&mut self, tree: &SemanticView, id: &str) {
        let n = tree.node(id).unwrap();
        let layout = &n.props["layout"];
        if !n.text.is_empty() {
            self.labels.push(n.text.clone());
        }
        if let Some(commands) = layout["drawing"].as_array() {
            for cmd in commands {
                if cmd["kind"] != "stroke" {
                    continue;
                }
                if let Some(points) = cmd["points"].as_array().filter(|p| p.len() > 40) {
                    let mid = points.len() / 4 * 2;
                    self.midpoint = Some((
                        points[mid].as_f64().unwrap() as f32,
                        points[mid + 1].as_f64().unwrap() as f32,
                    ));
                }
            }
        }
        let start = self.labels.len();
        for child in &n.children {
            self.collect(tree, child);
        }
        if layout["cursor"] == "pointer"
            && layout["shadow"].is_object()
            && self.labels[start..]
                .iter()
                .any(|s| s == "customers" || s.ends_with(".customers"))
        {
            let coord = |key: &str| layout[key].as_f64().unwrap() as f32;
            self.customer = Some((coord("left"), coord("top"), coord("width")));
        }
    }
    fn read(ui: &VisualTestContext, view: &str) -> Self {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
                panic!("opening entity relationships: {e}");
            }
            let mut result = Self::default();
            if let Some(tree) = views::semantic_state(view, cx) {
                for id in tree.roots() {
                    result.collect(&tree, id);
                }
            }
            result
        })
    }
}

pub(super) fn exercise(ui: &mut VisualTestContext, view: &str) {
    click(ui, "plugin-button-Workbench Tools");
    wait_for(ui, |ui| ui.debug_bounds(LAUNCH_ER).is_some());
    click(ui, LAUNCH_ER);
    wait_for(ui, |ui| {
        Diagram::read(ui, view).customer.is_some() && ui.debug_bounds(EXPORT).is_some()
    });
    let state = Diagram::read(ui, view);
    for text in [
        "3 tables",
        "main.orders",
        "main.products",
        "PK",
        "FK",
        "customer_id",
    ] {
        assert!(state.labels.iter().any(|s| s == text), "{state:?}");
    }
    let original = state.customer.unwrap();
    let current = |ui: &VisualTestContext| Diagram::read(ui, view).customer.unwrap();
    click(ui, "plugin-button-Zoom in");
    wait_for(ui, |ui| current(ui).2 > original.2 + 1.);
    click(ui, "plugin-button-Fit to view");
    wait_for(ui, |ui| (current(ui).2 - original.2).abs() < 0.1);
    let surface = ui.debug_bounds("plugin-measured").unwrap();
    let start = point(
        surface.left() + px(original.0 + 30.),
        surface.top() + px(original.1 + 14.),
    );
    let (x, y) = state.midpoint.expect("visible foreign key");
    ui.simulate_mouse_move(
        point(surface.left() + px(x), surface.top() + px(y)),
        None,
        Modifiers::default(),
    );
    wait_for(ui, |ui| {
        Diagram::read(ui, view)
            .labels
            .iter()
            .any(|s| s.starts_with("customer_id -> id"))
    });
    let end = point(start.x + px(30.), start.y + px(25.));
    let m = Modifiers::default();
    ui.simulate_mouse_down(start, MouseButton::Left, m);
    ui.simulate_mouse_move(end, MouseButton::Left, m);
    ui.simulate_mouse_up(end, MouseButton::Left, m);
    wait_for(ui, |ui| (current(ui).0 - original.0 - 30.).abs() < 2.);
    assert!(ui.debug_bounds(OPEN).is_none());
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
    click(ui, "plugin-button-Reset layout");
    wait_for(ui, |ui| current(ui) == original);
    ui.simulate_click(start, m);
    wait_for(ui, |ui| ui.debug_bounds(OPEN).is_some());
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    wait_for(ui, |ui| {
        ui.debug_bounds(EXPORT).is_none() && ui.debug_bounds("plugin-button-Add Row").is_some()
    });
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
}
