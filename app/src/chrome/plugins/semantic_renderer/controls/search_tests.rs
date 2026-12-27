//! Exercise the same native field and Escape routing used by a plugin.
use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Probe {
    props: Value,
    popup: bool,
    active: bool,
    events: Rc<RefCell<Vec<Value>>>,
}

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().id("surface");
        if !self.active {
            return root;
        }
        let mut tree = SemanticView::new("search".into());
        let batch = json!({"kind":"host-ui.v2.update","instanceId":"search","sequence":1,
        "ops":[{"op":"insert","parentId":"~","index":0,"node":{
           "id":"entry","kind":"Input","events":["change","keydown"],"props":self.props
        }}]});
        tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
            .unwrap();
        let order = interaction::Order::default();
        let events = self.events.clone();
        let send: SendEvent = Rc::new(move |event, _| {
            let mut sent = events.borrow_mut();
            sent.push(event);
            Some(sent.len() as u64)
        });
        if self.popup {
            order.popup("entry", send.clone());
        }
        let bounds = field(
            div().w(px(210.)).h(px(28.)).pl(px(number(&self.props["layout"], "pl", 0.))),
            &order,
            tree.node("entry").unwrap(),
            "entry".into(),
            send,
            &UiTokens::light_snow(),
            0,
            false,
            w,
            cx,
        );
        order.attach(root.child(bounds), "search", w, cx)
    }
}

fn replay(
    props: Value,
    popup: bool,
    actions: impl FnOnce(&mut VisualTestContext, &Entity<InputState>, &RefCell<Vec<Value>>),
) {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let events = Rc::new(RefCell::new(vec![]));
    let (view, ui) = app.add_window_view(|_, _| Probe {
        props,
        popup,
        events: events.clone(),
        ..Default::default()
    });
    let seen = Rc::new(RefCell::new(None));
    let state = seen.clone();
    let _observe = ui.update(|_, cx| {
        cx.observe_new::<InputState>(move |_, _, cx| {
            state.replace(Some(cx.weak_entity()));
        })
    });
    let render = |ui: &mut VisualTestContext, active| {
        ui.update(|w, cx| {
            view.update(cx, |s, cx| {
                s.active = active;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
    };
    ui.update(|w, _| w.activate_window());
    render(ui, true);
    let weak = seen.take().unwrap();
    {
        let input = weak.upgrade().unwrap();
        ui.update(|w, cx| input.update(cx, |s, cx| s.focus(w, cx)));
        render(ui, true);
        actions(ui, &input, &events);
    }
    render(ui, false);
    render(ui, false);
    assert!(weak.upgrade().is_none(), "removed input must be released");
}

fn props() -> Value {
    json!({"type":"search","value":"A🌱B","layout":{"tabIndex":0,"radiusPx":5,"height":28}})
}

#[test]
fn padding_focus_respects_disabled_and_readonly() {
    for (disabled, read_only) in [(false, false), (false, true), (true, false)] {
        let mut p = props();
        p["layout"]["pl"] = json!(30);
        p["disabled"] = json!(disabled);
        p["readOnly"] = json!(read_only);
        replay(p, false, |ui, input, events| {
            ui.update(|w, cx| w.blur(cx));
            ui.simulate_click(point(px(12.), px(12.)), Modifiers::default());
            ui.update(|w, cx| {
                let focus = Focusable::focus_handle(input.read(cx), cx);
                assert_eq!(focus.is_focused(w), !disabled);
            });
            assert!(events.borrow().is_empty());
        });
    }
}

fn expect_cleared(
    ui: &mut VisualTestContext,
    input: &Entity<InputState>,
    events: &RefCell<Vec<Value>>,
) {
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(input.read(cx).value().as_ref(), "");
        assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
    });
    assert_eq!(*events.borrow(), [json!({"type":"input","value":""})]);
}

fn expect_escape(events: &RefCell<Vec<Value>>, value: &str) {
    let key = events.borrow_mut().remove(0);
    assert_eq!(key["type"], "keydown");
    assert_eq!(key["key"], "Escape");
    assert_eq!(key["value"], value);
}

#[test]
fn populated_escape_clears_once_then_empty_escape_reaches_plugin() {
    replay(props(), false, |ui, input, events| {
        ui.simulate_keystrokes("escape");
        expect_escape(events, "A🌱B");
        expect_cleared(ui, input, events);
        ui.simulate_keystrokes("escape");
        assert_eq!(events.borrow().len(), 2);
        assert_eq!(events.borrow()[1]["type"], "keydown");
        assert_eq!(events.borrow()[1]["key"], "Escape");
    });
}

#[test]
fn clear_button_focuses_and_clears_search() {
    for framed in [true, false] {
        let mut p = props();
        if !framed {
            p["layout"] = json!({"tabIndex":0});
        }
        replay(p, false, |ui, input, events| {
            // The native suffix follows the text area, inside the CSS padding.
            let rect = ui.read(|cx| input.read(cx).input_bounds());
            ui.simulate_click(
                point(rect.right() + px(15.), rect.center().y),
                Modifiers::default(),
            );
            expect_cleared(ui, input, events);
        });
    }
}

#[test]
fn composing_escape_cannot_clear_a_candidate_or_close_a_page() {
    replay(props(), false, |ui, input, events| {
        ui.update(|w, cx| {
            input.update(cx, |s, cx| {
                s.replace_and_mark_text_in_range(Some(1..3), "zh", Some(2..2), w, cx)
            })
        });
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| {
            assert!(input.read(cx).is_composing());
            assert_eq!(input.read(cx).value().as_ref(), "AzhB");
            assert!(events.borrow().is_empty());
            input.update(cx, |s, cx| s.replace_text_in_range(None, "中", w, cx));
        });
        ui.run_until_parked();
        assert_eq!(events.take(), [json!({"type":"input","value":"A中B"})]);
        ui.simulate_keystrokes("escape");
        expect_escape(events, "A中B");
        expect_cleared(ui, input, events);
    });
}

#[test]
fn popup_has_priority_and_ordinary_or_readonly_fields_do_not_clear() {
    for (kind, readonly, popup) in [
        ("search", false, true),
        ("text", false, false),
        ("search", true, false),
    ] {
        let mut p = props();
        p["type"] = json!(kind);
        p["readOnly"] = json!(readonly);
        replay(p, popup, |ui, input, events| {
            ui.simulate_keystrokes("escape");
            ui.read(|cx| assert_eq!(input.read(cx).value().as_ref(), "A🌱B"));
            assert_eq!(events.borrow().len(), 1);
            assert_eq!(
                events.borrow()[0]["type"],
                if popup { "dismiss" } else { "keydown" }
            );
        });
    }
}
