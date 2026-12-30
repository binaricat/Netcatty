use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Probe {
    events: Rc<RefCell<Vec<Value>>>,
    hidden: bool,
}

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().id("fields").size_full().flex().flex_col();
        if self.hidden {
            return root;
        }
        let order = interaction::Order::default();
        let mut tree = SemanticView::new("check".into());
        for (index, name) in ["alpha", "disabled", "beta"].into_iter().enumerate() {
            let update = json!({"kind":"host-ui.v2.update","instanceId":"check","sequence":index+1,
            "ops":[{"op":"insert","parentId":"~","index":index,"node":{
                "id":name,"kind":"Checkbox","events":["change"],
                "props":{"layout":{"tabIndex":0,"height":16,"width":16},
                    "disabled":index==1,"checked":false}
            }}]});
            tree.apply(&serde_json::to_vec(&update).unwrap(), Instant::now(), 0)
                .unwrap();
            let node = tree.node(name).unwrap();
            let key = SharedString::from(name);
            let events = self.events.clone();
            let send: SendEvent = Rc::new(move |mut event, _| {
                event["field"] = json!(name);
                events.borrow_mut().push(event);
                Some(events.borrow().len() as u64)
            });
            let el = div()
                .size(px(16.))
                .debug_selector(move || format!("field-{name}"));
            let mut el = order.bind(el, node, &key, || send.clone(), w, cx);
            let control = toggle(&mut el, node, key, send, &UiTokens::light_snow(), 0, w, cx);
            root = root.child(el.child(control));
        }
        order.attach(root, "checks", w, cx)
    }
}

#[test]
fn checkbox_space_commits_once_on_release_only_with_uninterrupted_focus() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (probe, ui) = app.add_window_view(|_, _| Probe::default());
    let paint = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    ui.update(|w, _| w.activate_window());
    paint(ui);
    let events = ui.read(|cx| probe.read(cx).events.clone());
    let click = |ui: &mut VisualTestContext, id| {
        let at = ui.debug_bounds(id).unwrap().center();
        ui.simulate_click(at, Modifiers::default());
        paint(ui);
    };
    click(ui, "field-disabled");
    click(ui, "field-alpha");
    assert_eq!(events.borrow().len(), 1);
    let down = |ui: &mut VisualTestContext, key, is_held| {
        ui.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        paint(ui);
    };
    let up = |ui: &mut VisualTestContext, key| {
        ui.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
        paint(ui);
    };
    down(ui, "enter", false);
    up(ui, "enter");
    up(ui, "space");
    down(ui, "space", false);
    down(ui, "space", true);
    assert_eq!(events.borrow().len(), 1);
    up(ui, "space");
    assert_eq!(events.borrow().len(), 2);
    down(ui, "space", false);
    down(ui, "tab", false);
    up(ui, "tab");
    up(ui, "space");
    assert_eq!(events.borrow().len(), 2);
    down(ui, "space", false);
    up(ui, "space");
    assert_eq!(
        *events.borrow(),
        vec![
            json!({"type":"change","field":"alpha","checked":true}),
            json!({"type":"change","field":"alpha","checked":false}),
            json!({"type":"change","field":"beta","checked":true}),
        ]
    );
    down(ui, "space", false);
    probe.update(ui, |p, cx| {
        p.hidden = true;
        cx.notify();
    });
    paint(ui);
    up(ui, "space");
    assert_eq!(events.borrow().len(), 3);
    assert_eq!(
        Rc::strong_count(&events),
        2,
        "removed controls retained handlers"
    );
}
