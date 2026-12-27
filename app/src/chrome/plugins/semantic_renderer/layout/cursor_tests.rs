use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Probe {
    disabled: bool,
    hidden: bool,
    field: bool,
    dragging: Rc<Cell<bool>>,
    events: Rc<RefCell<Vec<String>>>,
}

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().id("surface").size_full().cursor_default();
        if self.hidden {
            return root;
        }
        let cursor = if self.disabled {
            "not-allowed"
        } else if self.dragging.get() {
            "grabbing"
        } else {
            "grab"
        };
        let mut node = json!({"id":"target","kind":"Button",
            "props":{"disabled":self.disabled,"variant":"plain",
                "layout":{"cursor":cursor,"width":160,"height":36,"tabIndex":0}},
            "events":["click","pointerdown","pointerup","pointercancel","pointermove"]});
        if self.field {
            node["kind"] = json!("Input");
            node["props"] = json!({"disabled":self.disabled,"value":"value",
                "layout":{"width":160,"height":36,"tabIndex":0}});
            node["events"] = json!([
                "click",
                "change",
                "submit",
                "focusin",
                "pointerdown",
                "pointerup"
            ]);
        }
        let batch = json!({"kind":"host-ui.v2.update","instanceId":"cursor","sequence":1,
            "ops":[{"op":"insert","parentId":"~","index":0,"node":node}]});
        let mut tree = SemanticView::new("cursor".into());
        tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
            .unwrap();
        let node = tree.node("target").unwrap();
        let key = SharedString::from("target");
        let send = || -> SendEvent {
            let events = self.events.clone();
            let drag = self.dragging.clone();
            Rc::new(move |event, _| {
                let kind = string(&event, "type");
                match kind {
                    "pointerdown" => drag.set(true),
                    "pointerup" | "pointercancel" => drag.set(false),
                    _ => {}
                }
                events.borrow_mut().push(kind.into());
                Some(1)
            })
        };
        let t = UiTokens::light_snow();
        let order = interaction::Order::default();
        let el = layout(div(), &node.props, &t);
        let el = pointer::Tracking::default().bind(
            el,
            node,
            &tree,
            &Rc::new(Geometry::default()),
            &key,
            send,
            w,
            cx,
        );
        let el = order.bind(el, node, &key, send, w, cx);
        let target = if self.field {
            controls::field(
                el,
                &order,
                node,
                key,
                send(),
                &t,
                0,
                false,
                w,
                cx,
            )
            .into_any_element()
        } else {
            components::button(el, node, key, &t, false, send(), "Drag".into(), None, None)
        };
        order.attach(root.child(target), "cursor", w, cx)
    }
}

fn probe(app: &mut TestAppContext, field: bool) -> (Entity<Probe>, &mut VisualTestContext) {
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, _| Probe {
        field,
        ..Default::default()
    });
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    ui.run_until_parked();
    (view, ui)
}

fn render(view: &Entity<Probe>, ui: &mut VisualTestContext, mutate: impl FnOnce(&mut Probe)) {
    ui.update(|w, cx| {
        view.update(cx, |s, cx| {
            mutate(s);
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.run_until_parked();
}

#[track_caller]
fn cursor(ui: &mut VisualTestContext, style: CursorStyle) {
    ui.read(|cx| assert_eq!(cx.debug_state()["windows"][0]["cursor_style"], json!(style)));
}

fn hover(ui: &mut VisualTestContext, pos: Point<Pixels>) {
    ui.simulate_event(MouseMoveEvent {
        position: pos,
        ..Default::default()
    });
    ui.run_until_parked();
}

#[test]
fn drag_cursor_reverts_on_leave_release_cancel_and_unmount() {
    let mut app = TestAppContext::single();
    let (view, ui) = probe(&mut app, false);
    let inside = point(px(36.), px(15.));
    let outside = point(px(250.), px(90.));
    for exit in ["up", "escape", "hide", "disable"] {
        render(&view, ui, |s| {
            s.disabled = false;
            s.hidden = false;
        });
        hover(ui, inside);
        cursor(ui, CursorStyle::OpenHand);
        hover(ui, outside);
        cursor(ui, CursorStyle::Arrow);
        hover(ui, inside);
        ui.simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
        render(&view, ui, |_| {});
        cursor(ui, CursorStyle::ClosedHand);
        ui.simulate_mouse_move(outside, MouseButton::Left, Modifiers::default());
        cursor(ui, CursorStyle::ClosedHand);
        match exit {
            "up" => ui.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default()),
            "escape" => ui.simulate_keystrokes("escape"),
            "hide" => render(&view, ui, |s| s.hidden = true),
            _ => render(&view, ui, |s| s.disabled = true),
        }
        render(&view, ui, |_| {});
        ui.update(|w, cx| {
            assert!(w.captured_hitbox().is_none(), "{exit}");
            assert!(!view.read(cx).dragging.get(), "{exit}");
        });
        cursor(ui, CursorStyle::Arrow);
        if exit != "up" {
            ui.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
        }
    }
}

#[test]
fn disabled_button_does_not_capture_or_dispatch() {
    let mut app = TestAppContext::single();
    let (view, ui) = probe(&mut app, false);
    render(&view, ui, |s| s.disabled = true);
    let inside = point(px(36.), px(15.));
    hover(ui, inside);
    cursor(ui, CursorStyle::OperationNotAllowed);
    ui.simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
    ui.simulate_mouse_up(inside, MouseButton::Left, Modifiers::default());
    ui.read(|cx| assert!(view.read(cx).events.borrow().is_empty()));
}

#[test]
fn disabled_default_input_is_not_interactive() {
    let mut app = TestAppContext::single();
    let (view, ui) = probe(&mut app, true);
    let inside = point(px(36.), px(15.));
    render(&view, ui, |s| s.disabled = true);
    hover(ui, inside);
    cursor(ui, CursorStyle::Arrow);
    ui.simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(inside, MouseButton::Left, Modifiers::default());
    ui.simulate_keystrokes("a enter");
    render(&view, ui, |_| {});
    ui.read(|cx| {
        assert!(
            view.read(cx).events.borrow().is_empty(),
            "{:?}",
            view.read(cx).events
        )
    });
}

#[test]
fn disabling_a_focused_input_removes_the_edit_cursor_and_blocks_submission() {
    let mut app = TestAppContext::single();
    let (view, ui) = probe(&mut app, true);
    let inside = point(px(36.), px(15.));
    hover(ui, inside);
    cursor(ui, CursorStyle::IBeam);
    ui.simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(inside, MouseButton::Left, Modifiers::default());
    ui.simulate_keystrokes("enter");
    render(&view, ui, |_| {});
    ui.read(|cx| {
        let activity = view.read(cx).events.take();
        assert!(activity.iter().any(|e| e == "submit"), "{activity:?}");
    });
    render(&view, ui, |s| s.disabled = true);
    cursor(ui, CursorStyle::Arrow);
    ui.simulate_keystrokes("a enter");
    render(&view, ui, |_| {});
    ui.read(|cx| {
        let activity = view.read(cx).events.take();
        assert!(activity.is_empty(), "{activity:?}");
    });
}
