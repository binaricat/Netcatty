use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Probe {
    props: Value,
    active: bool,
    ack: u64,
    events: Rc<RefCell<Vec<Value>>>,
}

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().id("surface");
        if !self.active {
            return root;
        }
        let mut tree = SemanticView::new("selections".into());
        let batch = json!({"kind":"host-ui.v2.update","instanceId":"selections","sequence":1,
        "ops":[{"op":"insert","parentId":"~","index":0,"node":{
          "id":"entry","kind":"Textarea","events":["change","keydown","keyup","select","scroll"],"props":self.props
        }}]});
        tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
            .unwrap();
        let order = interaction::Order::default();
        let events = self.events.clone();
        let el = field(
            div().w(px(360.)).h(px(120.)),
            &order,
            tree.node("entry").unwrap(),
            "entry".into(),
            Rc::new(move |event, _| {
                let mut sent = events.borrow_mut();
                sent.push(event);
                Some(sent.len() as u64)
            }),
            &UiTokens::light_snow(),
            self.ack,
            false,
            w,
            cx,
        );
        order.attach(
            root.child(el),
            "selections",
            w,
            cx,
        )
    }
}

fn render(view: &Entity<Probe>, ui: &mut VisualTestContext, update: impl FnOnce(&mut Probe)) {
    ui.update(|w, cx| {
        view.update(cx, |s, cx| {
            update(s);
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
}

fn replay(
    value: &str,
    actions: impl FnOnce(
        &Entity<Probe>,
        &mut VisualTestContext,
        &Entity<TextareaState>,
        &RefCell<Vec<Value>>,
    ),
) {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let events = Rc::new(RefCell::new(vec![]));
    let (view, ui) = app.add_window_view(|_, _| Probe {
        props: json!({"value":value,"layout":{"tabIndex":0,"height":110,"radiusPx":4}}),
        events: events.clone(),
        ..Default::default()
    });
    let seen = Rc::new(RefCell::new(None));
    let state = seen.clone();
    let _observer = ui.update(|_, cx| {
        cx.observe_new::<TextareaState>(move |_, _, cx| {
            state.replace(Some(cx.weak_entity()));
        })
    });
    ui.update(|w, _| w.activate_window());
    render(&view, ui, |s| s.active = true);
    let weak = seen.take().unwrap();
    {
        let input = weak.upgrade().unwrap();
        actions(&view, ui, &input, &events);
    }
    render(&view, ui, |s| s.active = false);
    render(&view, ui, |_| {});
    assert!(
        weak.upgrade().is_none(),
        "a selection subscription retained the removed textarea"
    );
}

fn request(s: &mut Probe, id: u64, start: usize, end: usize) {
    s.props["selectionStart"] = json!(start);
    s.props["selectionEnd"] = json!(end);
    s.props["selectionRequest"] = json!(id);
}

#[test]
fn keyboard_edits_use_utf16_and_a_request_cannot_displace_a_live_composition() {
    replay("A🍊中文\nZ", |view, ui, input, events| {
        render(view, ui, |s| request(s, 1, 1, 3));
        ui.update(|w, cx| {
            assert!(!Focusable::focus_handle(input.read(cx), cx).is_focused(w));
            assert_eq!(input.read(cx).selected_range(), 1..5);
            input.update(cx, |s, cx| s.focus(w, cx));
        });
        render(view, ui, |_| {});
        events.borrow_mut().clear();
        ui.simulate_keystrokes("f2");
        let key = events
            .borrow()
            .iter()
            .find(|e| e["type"] == "keydown")
            .cloned()
            .unwrap();
        assert_eq!(key["selectionStart"], 1);
        assert_eq!(key["selectionEnd"], 3);
        events.borrow_mut().clear();
        ui.update(|w, cx| {
            input.update(cx, |s, cx| {
                s.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx)
            })
        });
        render(view, ui, |s| request(s, 2, 0, 0));
        ui.simulate_keystrokes("enter");
        assert!(
            events.borrow().is_empty(),
            "leaked a marked range: {:?}",
            events.borrow()
        );
        ui.update(|w, cx| {
            input.update(cx, |s, cx| {
                assert!(s.is_composing());
                s.replace_text_in_range(None, "雨", w, cx);
            })
        });
        ui.run_until_parked();
        let edit = events
            .borrow()
            .iter()
            .find(|e| e["type"] == "input")
            .cloned()
            .unwrap();
        assert_eq!(edit["value"], "A雨中文\nZ");
        assert_eq!(edit["selectionStart"], 2);
        assert_eq!(edit["selectionEnd"], 2);
        render(view, ui, |s| request(s, 3, 0, 1));
        render(view, ui, |s| {
            s.props["value"] = edit["value"].clone();
            s.ack = events.borrow().len() as u64;
        });
        ui.read(|cx| assert_eq!(input.read(cx).selected_range(), 4..4));
    });
}

#[test]
fn drag_selection_survives_repaints_and_a_fresh_command_can_reselect_the_same_range() {
    replay("abcdef\nworld", |view, ui, input, events| {
        render(view, ui, |s| request(s, 1, 0, 1));
        let bounds = ui.read(|cx| input.read(cx).input_bounds());
        let from = point(bounds.left() + px(1.), bounds.top() + px(7.));
        let to = point(bounds.left() + px(35.), from.y);
        let m = Modifiers::default();
        events.borrow_mut().clear();
        ui.simulate_mouse_down(from, MouseButton::Left, m);
        ui.simulate_mouse_move(to, MouseButton::Left, m);
        ui.simulate_mouse_up(to, MouseButton::Left, m);
        ui.run_until_parked();
        let range = ui.read(|cx| input.read(cx).selected_range());
        assert!(
            range.end > range.start + 1,
            "drag at {bounds:?} gave {range:?}"
        );
        let event = events.borrow().last().cloned().unwrap();
        assert_eq!(event["type"], "select");
        assert_eq!(event["selectionStart"], range.start);
        assert_eq!(event["selectionEnd"], range.end);
        events.borrow_mut().clear();
        for _ in 0..5 {
            render(view, ui, |_| {});
        }
        ui.read(|cx| assert_eq!(input.read(cx).selected_range(), range));
        assert!(events.borrow().is_empty());
        render(view, ui, |s| request(s, 2, 0, 1));
        ui.read(|cx| assert_eq!(input.read(cx).selected_range(), 0..1));
        render(view, ui, |s| request(s, 3, 99, 3));
        ui.read(|cx| assert_eq!(input.read(cx).selected_range(), 3..3));
    });
}

#[test]
fn retaining_local_keys_prevents_native_edits_only_during_the_subscription() {
    replay("abcdef\nworld", |view, ui, input, events| {
        render(view, ui, |s| {
            request(s, 1, 1, 3);
            s.props["retainedKeys"] = json!([
                "enter",
                "mod+enter",
                "arrowdown",
                "ctrl+space",
                "mod+f",
                "mod+shift+f",
                "alt+shift+f"
            ]);
        });
        ui.update(|w, cx| input.update(cx, |s, cx| s.focus(w, cx)));
        render(view, ui, |_| {});
        events.borrow_mut().clear();
        for key in [
            "enter",
            "cmd-enter",
            "ctrl-enter",
            "down",
            "ctrl-space",
            "cmd-f",
            "ctrl-f",
            "cmd-shift-f",
            "alt-shift-f",
        ] {
            ui.simulate_keystrokes(key);
            ui.read(|cx| {
                assert_eq!(input.read(cx).selected_range(), 1..3, "{key}");
                assert_eq!(input.read(cx).value().as_ref(), "abcdef\nworld", "{key}");
            });
        }
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|e| e["type"] == "keydown")
                .count(),
            9,
            "{:?}",
            events.borrow()
        );
        render(view, ui, |s| {
            s.props.as_object_mut().unwrap().remove("retainedKeys");
        });
        ui.simulate_keystrokes("enter");
        ui.read(|cx| assert_eq!(input.read(cx).value().as_ref(), "a\ndef\nworld"));
    });
}

#[test]
fn translated_captions_use_utf16_foreground_spans_and_release_them_on_reset() {
    replay("day🌕夜", |view, ui, input, _| {
        render(view, ui, |s| {
            s.props["decorations"] = json!([
                {"start":3,"end":5,"colorRgba":0xffaa00ffu32},
                {"start":5,"end":99,"colorRgba":0x00aa00ffu32},
                {"start":9,"end":0,"colorRgba":0}
            ]);
            request(s, 1, 5, 6);
        });
        ui.read(|cx| {
            let parts = input.read(cx).decorations();
            assert_eq!(parts.len(), 2);
            assert_eq!(parts[0].range, 3..7);
            assert_eq!(parts[0].style.color, Some(rgba(0xffaa00ff).into()));
            assert_eq!(parts[1].range, 7..10);
            assert_eq!(input.read(cx).selected_range(), 7..10);
        });
        render(view, ui, |s| {
            s.props.as_object_mut().unwrap().remove("decorations");
        });
        ui.read(|cx| {
            assert!(input.read(cx).decorations().is_empty());
            assert_eq!(input.read(cx).selected_range(), 7..10);
        });
    });
}

#[test]
fn long_verse_can_pan_both_axes_then_return_to_default_wrapping() {
    let value = "the river runs past the hills ".repeat(8) + &"\nmoonlight".repeat(24);
    replay(&value, |view, ui, input, events| {
        render(view, ui, |s| s.props["softWrap"] = json!(false));
        ui.update(|_, cx| {
            input.update(cx, |s, cx| {
                s.set_scroll_offset(point(px(-60.), px(-36.)), cx)
            })
        });
        for _ in 0..3 {
            render(view, ui, |_| {});
        }
        let off = ui.read(|cx| input.read(cx).scroll_offset());
        assert!(off.x < px(-5.) && off.y < px(-5.), "{off:?}");
        let last = events
            .borrow()
            .iter()
            .rev()
            .find(|e| e["type"] == "scroll")
            .cloned()
            .unwrap();
        assert_eq!(last["scrollLeft"], -off.x.as_f32());
        assert_eq!(last["scrollTop"], -off.y.as_f32());
        events.borrow_mut().clear();
        render(view, ui, |_| {});
        assert!(events.borrow().is_empty());
        render(view, ui, |s| {
            s.props.as_object_mut().unwrap().remove("softWrap");
        });
        ui.read(|cx| assert_eq!(input.read(cx).scroll_offset().x, px(0.)));
    });
}

#[test]
fn decorated_fields_release_input_and_subscriptions_over_a_hundred_remounts() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let events = Rc::new(RefCell::new(vec![]));
    let (view, ui) = app.add_window_view(|_, _| Probe {
        props: json!({
            "value": "雨后 🌕\n".repeat(20),
            "softWrap":false,
            "layout":{"tabIndex":0,"height":100,"radiusPx":4},
            "decorations":[{"start":3,"end":5,"colorRgba":0x336699ffu32}],
        }),
        events: events.clone(),
        ..Default::default()
    });
    let seen = Rc::new(RefCell::new(None));
    let state = seen.clone();
    let _observer = ui.update(|w, cx| {
        w.activate_window();
        cx.observe_new::<TextareaState>(move |_, _, cx| {
            state.replace(Some(cx.weak_entity()));
        })
    });
    for i in 0..100 {
        render(&view, ui, |s| s.active = true);
        let weak = seen.take().expect("fresh textarea");
        ui.update(|w, cx| {
            weak.upgrade().unwrap().update(cx, |s, cx| {
                assert_eq!(s.decorations().len(), 1);
                s.focus(w, cx);
                s.set_selected_range(0..6, cx);
                s.set_scroll_offset(point(px(0.), px(-30.)), cx);
            })
        });
        render(&view, ui, |_| {});
        assert!(
            events.borrow().iter().any(|e| e["type"] == "select"),
            "iteration {i}"
        );
        render(&view, ui, |s| s.active = false);
        events.borrow_mut().clear();
        render(&view, ui, |_| {});
        assert!(weak.upgrade().is_none(), "iteration {i}");
        assert!(
            events.borrow().is_empty(),
            "late notification after iteration {i}"
        );
    }
}

#[test]
fn explicit_edits_undo_once_and_cannot_resurrect_a_different_document() {
    use gpui_kit::component::input::{Redo, Undo};
    replay("alpha🌱\nZ", |view, ui, input, events| {
        ui.update(|w, cx| input.update(cx, |s, cx| s.focus(w, cx)));
        render(view, ui, |s| {
            s.props["editRequest"] = json!(1);
            s.props["value"] = json!("alpha🌲\nZ");
        });
        assert!(!events.borrow().iter().any(|e| e["type"] == "input"));
        ui.update(|w, cx| w.dispatch_action(Box::new(Undo), cx));
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(input.read(cx).value().as_ref(), "alpha🌱\nZ"));
        render(view, ui, |s| {
            s.ack = events.borrow().len() as u64;
            s.props["value"] = json!("alpha🌱\nZ");
        });
        ui.update(|w, cx| w.dispatch_action(Box::new(Redo), cx));
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(input.read(cx).value().as_ref(), "alpha🌲\nZ"));
        render(view, ui, |s| {
            s.ack = events.borrow().len() as u64;
            s.props["value"] = json!("new document");
        });
        ui.update(|w, cx| w.dispatch_action(Box::new(Undo), cx));
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(input.read(cx).value().as_ref(), "new document"));
    });
}

#[test]
fn repeated_large_controlled_edits_bound_history_and_keep_the_latest_undo() {
    use gpui_kit::component::input::Undo;
    let a = "a".repeat(32768);
    let b = "b".repeat(32768);
    replay(&a, |view, ui, input, events| {
        ui.update(|w, cx| input.update(cx, |s, cx| s.focus(w, cx)));
        // At 64 KiB per change the 65th replacement starts a fresh history.
        for id in 1..=100 {
            render(view, ui, |s| {
                s.ack = events.borrow().len() as u64;
                s.props["editRequest"] = json!(id);
                s.props["value"] = json!(if id % 2 == 1 { &b } else { &a });
            });
            if id == 65 {
                for _ in 0..2 {
                    ui.update(|w, cx| w.dispatch_action(Box::new(Undo), cx));
                    ui.run_until_parked();
                    ui.read(|cx| assert_eq!(input.read(cx).value().as_ref(), a));
                    render(view, ui, |s| {
                        s.ack = events.borrow().len() as u64;
                        s.props["value"] = json!(a);
                    });
                }
            }
        }
        ui.read(|cx| assert_eq!(input.read(cx).value().as_ref(), a));
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|e| e["type"] == "input")
                .count(),
            1
        );
    });
}
