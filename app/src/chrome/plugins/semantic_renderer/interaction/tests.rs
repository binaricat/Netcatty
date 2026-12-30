use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Page {
    page: usize,
    hide_child: bool,
    events: Rc<RefCell<Vec<Value>>>,
    handles: Vec<WeakFocusHandle>,
    contacts: Option<WeakEntity<Contacts>>,
}

impl Render for Page {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative().id("test-page");
        self.handles.clear();
        self.contacts = None;
        let page = self.page;
        if page == 2 {
            return root;
        }
        let order = Order::default();
        let mut tree = SemanticView::new("probe".into());
        let mut parent = None;
        let pointers = super::super::pointer::Tracking::default();
        let geometry = Rc::new(Geometry::default());
        for (index, tab) in [0, 2, -1, 1, 0].into_iter().enumerate() {
            if self.hide_child && index == 1 {
                continue;
            }
            let key = SharedString::from(format!("page-{page}-{index}"));
            let id = index.to_string();
            let op = json!({"op":"insert","parentId":"~","index":0,"node":{
                "id":id,"kind":"Stack","props":{"layout":{"tabIndex":tab,"hitSlopX":if index==1 {3} else {0}}},
                "events":["mouseenter","mouseleave","focusin","focusout","keydown","keyup","pointerdown","pointerup","pointercancel","click"]}});
            let update = json!({"kind":"host-ui.v2.update","instanceId":"probe","sequence":self.handles.len()+1,"ops":[op]});
            tree.apply(&serde_json::to_vec(&update).unwrap(), Instant::now(), 0)
                .unwrap();
            let node = tree.node(&id).unwrap();
            let el = div()
                .absolute()
                .top(px(if index == 1 { 5. } else { 30. }))
                .left(px(if index == 1 {
                    5.
                } else {
                    20. + 95. * index as f32
                }))
                .w(px(if index == 1 { 50. } else { 90. }))
                .h(px(if index == 1 { 20. } else { 40. }))
                .debug_selector(move || format!("probe-{index}"));
            let send = || -> SendEvent {
                let events = self.events.clone();
                Rc::new(move |mut value, _| {
                    value["page"] = json!(page);
                    value["index"] = json!(index);
                    events.borrow_mut().push(value);
                    Some(1)
                })
            };
            let el = pointers.bind(el, node, &tree, &geometry, &key, send, w, cx);
            let bound = order.bind(el, node, &key, send, w, cx);
            self.handles
                .push(order.stops.borrow().last().unwrap().focus.downgrade());
            match index {
                0 => parent = Some(bound),
                1 => root = root.child(parent.take().unwrap().child(bound)),
                _ => root = root.child(bound),
            }
        }
        root = root.children(parent);
        let state = order.contacts.clone();
        let el = order.attach(root, &format!("test-{page}"), w, cx);
        self.contacts = state.get().cloned();
        el
    }
}

fn render(ui: &mut VisualTestContext) {
    ui.update(|w, cx| w.render_frame(cx));
    ui.run_until_parked();
}

fn setup(app: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, _| Page::default());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    render(ui);
    (view, ui)
}

fn child(ui: &mut VisualTestContext) {
    let pos = ui.debug_bounds("probe-1").unwrap().center();
    ui.simulate_mouse_move(pos, None, Modifiers::default());
    ui.simulate_click(pos, Modifiers::default());
    render(ui);
}

#[test]
fn exact_focus_and_keyboard_order_skip_negative_and_wrap() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    child(ui);
    let events = ui.read(|cx| view.read(cx).events.clone());
    let handles = ui.read(|cx| view.read(cx).handles.clone());
    let focused = |ui: &mut VisualTestContext, index: usize| {
        ui.update(|w, _| handles[index].upgrade().unwrap().is_focused(w))
    };
    assert!(focused(ui, 1));
    let log = events.take();
    let enter = log
        .iter()
        .filter(|e| e["type"] == "focusin")
        .collect::<Vec<_>>();
    assert_eq!(enter.len(), 1, "{log:?}");
    assert_eq!(enter[0]["index"], 1);
    assert_eq!(enter[0]["focusVisible"], false);
    for name in ["click", "pointerdown", "pointerup"] {
        let hits = log.iter().filter(|e| e["type"] == name).collect::<Vec<_>>();
        assert_eq!(hits.len(), 1, "{name} {log:?}");
        assert_eq!(hits[0]["index"], 1, "{name} {log:?}");
    }
    for (key, expected) in [
        ("tab", 0),
        ("tab", 4),
        ("tab", 3),
        ("tab", 1),
        ("shift-tab", 3),
        ("shift-tab", 4),
    ] {
        ui.simulate_keystrokes(key);
        render(ui);
        assert!(focused(ui, expected), "{:?}", events.borrow());
        let log = events.take();
        let count = |name: &str| log.iter().filter(|e| e["type"] == name).count();
        assert_eq!(
            (count("keydown"), count("focusout"), count("focusin")),
            (1, 1, 1),
            "{log:?}"
        );
        assert!(
            log.iter()
                .any(|e| e["index"] == expected && e["focusVisible"] == true),
            "{log:?}"
        );
    }
}

#[test]
fn deactivation_leaves_once_and_reactivation_uses_current_pointer() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    child(ui);
    let events = ui.read(|cx| view.read(cx).events.clone());
    let count = |kind: &str| {
        events
            .borrow()
            .iter()
            .filter(|e| e["index"] == 1 && e["type"] == kind)
            .count()
    };
    assert_eq!(count("mouseenter"), 1);
    ui.deactivate_window();
    render(ui);
    ui.simulate_keystrokes("tab");
    render(ui);
    assert_eq!(
        (count("mouseleave"), count("focusout"), count("keydown")),
        (1, 1, 0),
        "{:?}",
        events.borrow()
    );
    ui.simulate_mouse_move(point(px(800.), px(400.)), None, Modifiers::default());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    render(ui);
    assert_eq!(
        (count("mouseenter"), count("focusin")),
        (1, 2),
        "{:?}",
        events.borrow()
    );
}

#[test]
fn switching_hiding_and_reopening_release_old_contacts_and_keys() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    let events = ui.read(|cx| view.read(cx).events.clone());
    for next in [1, 0, 1, 2, 0, 2] {
        let old = ui.read(|cx| view.read(cx).page);
        if old != 2 {
            child(ui);
        }
        events.borrow_mut().clear();
        let (handles, state) = ui.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.page = next;
                cx.notify();
                (s.handles.clone(), s.contacts.clone())
            })
        });
        for _ in 0..3 {
            render(ui);
        }
        ui.simulate_keystrokes("tab");
        if old != 2 {
            let log = events.take();
            let count = |kind: &str| {
                log.iter()
                    .filter(|e| e["index"] == 1 && e["page"] == old && e["type"] == kind)
                    .count()
            };
            assert_eq!(
                (count("mouseleave"), count("focusout"), count("keydown")),
                (1, 1, 0),
                "{log:?}"
            );
            assert!(handles.iter().all(|h| h.upgrade().is_none()));
            assert!(state.unwrap().upgrade().is_none());
        }
    }
}

#[test]
fn removing_only_hovered_child_keeps_parent_and_drops_focus() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    child(ui);
    let events = ui.read(|cx| view.read(cx).events.clone());
    events.borrow_mut().clear();
    let handle = ui.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.hide_child = true;
            cx.notify();
            s.handles[1].clone()
        })
    });
    for _ in 0..3 {
        render(ui);
    }
    let log = events.take();
    assert_eq!(
        log.iter()
            .filter(|e| e["type"] == "mouseleave" && e["index"] == 1)
            .count(),
        1,
        "{log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|e| e["type"] == "focusout" && e["index"] == 1)
            .count(),
        1,
        "{log:?}"
    );
    assert!(handle.upgrade().is_none());
}

#[test]
fn hover_uses_the_same_expanded_area_as_mouse_down() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    let bounds = ui.debug_bounds("probe-1").unwrap();
    let events = ui.read(|cx| view.read(cx).events.clone());
    let move_to = |ui: &mut VisualTestContext, offset: f32| {
        ui.simulate_mouse_move(
            point(bounds.right() + px(offset), bounds.center().y),
            None,
            Modifiers::default(),
        );
        render(ui);
    };
    move_to(ui, 2.);
    move_to(ui, -1.);
    move_to(ui, 1.);
    move_to(ui, 4.);
    let events = events.borrow();
    let transitions = events
        .iter()
        .filter(|e| e["index"] == 1)
        .map(|e| e["type"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(transitions, ["mouseenter", "mouseleave"]);
}

#[test]
fn key_handlers_on_clickable_containers_do_not_get_an_extra_click_on_release() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    let events = ui.read(|cx| view.read(cx).events.clone());
    child(ui);
    let clicks = |log: &[Value]| log.iter().filter(|e| e["type"] == "click").count();
    assert_eq!(clicks(&events.take()), 1);
    for (key, name) in [("enter", "Enter"), ("space", " ")] {
        let keystroke = Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
        let log = events.take();
        let keys = log
            .iter()
            .filter(|e| e["key"] == name && e["index"] == 1)
            .map(|e| e["type"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(keys, ["keydown", "keyup"], "{log:?}");
        assert_eq!(clicks(&log), 0, "{log:?}");
    }
    child(ui);
    assert_eq!(clicks(&events.take()), 1);
}

// SDK eventProps forwards ancestor key subscriptions on the target button.
// Their presence must never disable the native button's default activation.
#[test]
fn plain_button_clicks_once_with_or_without_ancestor_key_subscriptions() {
    struct Buttons(Rc<RefCell<Vec<Value>>>);
    impl Render for Buttons {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let order = Order::default();
            let mut root = div().id("buttons").flex().flex_col().size_full();
            for id in ["plain", "inherited"] {
                let mut tree = SemanticView::new("buttons".into());
                let events = if id == "inherited" {
                    vec!["click", "keydown", "keyup"]
                } else {
                    vec!["click"]
                };
                let batch = json!({"kind":"host-ui.v2.update","instanceId":"buttons","sequence":1,"ops":[
                 {"op":"insert","parentId":"~","index":0,"node":{"id":id,"kind":"Button","props":{"variant":"plain","title":id,"layout":{"tabIndex":0}},"events":events}}]});
                tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
                    .unwrap();
                let node = tree.node(id).unwrap();
                let notify = || -> SendEvent {
                    let events = self.0.clone();
                    Rc::new(move |mut event, _| {
                        event["id"] = json!(id);
                        events.borrow_mut().push(event);
                        Some(1)
                    })
                };
                let key = SharedString::from(id);
                let el = order.bind(div().w(px(96.)).h(px(36.)), node, &key, notify, w, cx);
                root = root.child(components::button(
                    el,
                    node,
                    key,
                    &UiTokens::light_snow(),
                    false,
                    notify(),
                    id.into(),
                    None,
                    None,
                ));
            }
            order.attach(root, "buttons", w, cx)
        }
    }
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let events = Rc::new(RefCell::new(Vec::new()));
    let (_, ui) = app.add_window_view(|_, _| Buttons(events.clone()));
    ui.update(|w, _| w.activate_window());
    render(ui);
    for id in ["plain", "inherited"] {
        let selector = if id == "plain" {
            "plugin-button-plain"
        } else {
            "plugin-button-inherited"
        };
        let pos = ui.debug_bounds(selector).unwrap().center();
        ui.simulate_click(pos, Modifiers::default());
        render(ui);
        assert_eq!(events.take(), [json!({"type":"click","id":id})]);
        for key in ["enter", "space", "shift-enter"] {
            let keystroke = Keystroke::parse(key).unwrap();
            ui.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            let before = events.borrow().len();
            ui.simulate_event(KeyUpEvent { keystroke });
            let log = events.take();
            assert!(log.iter().all(|e| e["id"] == id));
            let types = log
                .iter()
                .map(|e| e["type"].as_str().unwrap())
                .collect::<Vec<_>>();
            let mut press = vec![];
            let mut release = vec![];
            if id == "inherited" {
                press.push("keydown");
                release.push("keyup");
            }
            if key == "enter" {
                press.push("click");
            }
            if key == "space" {
                release.push("click");
            }
            assert_eq!(
                types.split_at(before),
                (press.as_slice(), release.as_slice()),
                "{id} {key}"
            );
        }
    }
}
