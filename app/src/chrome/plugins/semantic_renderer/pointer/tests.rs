use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Probe {
    events: Rc<RefCell<Vec<Value>>>,
    hidden: bool,
    parked: Rc<Cell<bool>>,
    expand: bool,
    drag_only: bool,
    clickable: bool,
    ack: u64,
    lifetime: std::rc::Weak<()>,
}

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().relative();
        if self.hidden {
            return root;
        }
        let lifetime = Rc::new(());
        self.lifetime = Rc::downgrade(&lifetime);
        let mut tree = SemanticView::new("probe".into());
        let events = [
            "pointerdown",
            "pointermove",
            "pointerup",
            "pointercancel",
            "dblclick",
            "contextmenu",
        ];
        let mut frame = json!({"kind":"host-ui.v2.update","instanceId":"probe","sequence":1,
            "ops":[{"op":"insert","parentId":"~","index":0,"node":{
                "id":"parent","kind":"Box","props":{},"events":events,
                "children":[{"id":"child","kind":"Box","props":{},"events":events}]}}]});
        if self.expand {
            frame["ops"][0]["node"]["children"][0]["props"] =
                json!({"layout":{"hitSlopX":3,"hitSlopY":2}});
        }
        if self.drag_only {
            let parent = &mut frame["ops"][0]["node"];
            parent["props"]["layout"]["dragOnly"] = json!(true);
            parent["children"][0]["props"]["layout"]["dragOnly"] = json!(true);
        }
        frame["acknowledgedEvent"] = json!(self.ack);
        tree.apply(
            &serde_json::to_vec(&frame).unwrap(),
            Instant::now(),
            self.ack,
        )
        .unwrap();
        let tracking = Tracking::default();
        let geometry = Rc::new(Geometry::default());
        geometry.bounds.set(Bounds::new(
            point(px(20.), px(10.)),
            size(px(500.), px(500.)),
        ));
        let mut bind = |el: Div, name: &'static str| {
            let data = self.events.clone();
            let parked = self.parked.clone();
            let hold = lifetime.clone();
            tracking.bind(
                el,
                tree.node(name).unwrap(),
                &tree,
                &geometry,
                &SharedString::from(name),
                move || {
                    Rc::new(move |mut e, _| {
                        let _ = &hold;
                        // Match the host's parked-view boundary while the old
                        // frame still contains this control's hitbox.
                        if parked.get() && e["type"] != "pointercancel" {
                            return None;
                        }
                        e["nodeId"] = json!(name);
                        data.borrow_mut().push(e);
                        Some(data.borrow().len() as u64)
                    })
                },
                w,
                cx,
            )
        };
        let parent = bind(
            div()
                .absolute()
                .left(px(80.))
                .top(px(60.))
                .w(px(300.))
                .h(px(200.)),
            "parent",
        );
        let child = bind(
            div()
                .absolute()
                .left(px(40.))
                .top(px(30.))
                .w(px(if self.expand { 1. } else { 8. }))
                .h(px(100.))
                .debug_selector(|| "drag-target".into()),
            "child",
        );
        if self.clickable {
            let log = self.events.clone();
            let clickable = child.id("click-target").on_click(move |_, _, _| {
                log.borrow_mut()
                    .push(json!({"type":"click", "nodeId":"child"}));
            });
            return root.child(parent.child(clickable));
        }
        root.child(parent.child(child))
    }
}

fn probe(app: &mut TestAppContext) -> (Entity<Probe>, &mut VisualTestContext) {
    app.update(gpui_kit::init);
    let (probe, ui) = app.add_window_view(|_, _| Probe::default());
    ui.update(|w, cx| w.render_frame(cx));
    (probe, ui)
}

#[test]
fn only_the_deepest_hit_tracks_drag_outside_across_frames() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let m = Modifiers {
        shift: true,
        ..Default::default()
    };
    let outside = point(px(35.), px(300.));
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    ui.update(|w, cx| {
        assert!(w.captured_hitbox().is_some());
        probe.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
    });
    ui.simulate_mouse_move(outside, MouseButton::Left, m);
    ui.simulate_mouse_up(outside, MouseButton::Left, m);
    ui.simulate_mouse_move(pos, MouseButton::Left, m);
    ui.update(|w, cx| {
        assert!(w.captured_hitbox().is_none());
        let data = probe.read(cx).events.borrow();
        assert_eq!(data.len(), 3, "{data:?}");
        assert!(data
            .iter()
            .all(|e| e["nodeId"] == "child" && e["shiftKey"] == true));
        assert_eq!(data[0]["type"], "pointerdown");
        for (name, value) in [
            ("x", 104.),
            ("y", 130.),
            ("parentX", 44.),
            ("parentY", 80.),
            ("parentWidth", 300.),
            ("parentHeight", 200.),
            ("clientWidth", 8.),
            ("clientHeight", 100.),
        ] {
            assert_eq!(data[0][name].as_f64(), Some(value), "{data:?}");
        }
        assert_eq!(data[1]["type"], "pointermove");
        assert_eq!(data[1]["parentX"].as_f64(), Some(-45.));
        assert_eq!(data[2]["type"], "pointerup");
        assert_eq!(data[2]["buttons"], 0);
    });
}

#[test]
fn cancellation_and_unmount_release_capture_and_listeners() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let events = ui.read(|cx| probe.read(cx).events.clone());
    let m = Modifiers::default();
    for i in 0..10 {
        ui.simulate_mouse_down(pos, MouseButton::Left, m);
        if i % 2 == 0 {
            ui.simulate_keystrokes("escape");
        } else {
            ui.simulate_event(MouseMoveEvent {
                position: pos,
                ..Default::default()
            });
        }
        ui.simulate_mouse_up(pos, MouseButton::Left, m);
        ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        let data = events.borrow();
        assert_eq!(data.len(), (i + 1) * 2, "{data:?}");
        assert_eq!(data.last().unwrap()["type"], "pointercancel");
    }
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    let owner = ui.read(|cx| probe.read(cx).lifetime.clone());
    ui.update(|_, cx| {
        probe.update(cx, |s, cx| {
            s.hidden = true;
            cx.notify();
        })
    });
    for _ in 0..3 {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    }
    assert!(owner.upgrade().is_none());
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
    let count = events.borrow().len();
    ui.simulate_keystrokes("escape");
    ui.simulate_mouse_move(pos, MouseButton::Left, m);
    ui.simulate_mouse_up(pos, MouseButton::Left, m);
    assert_eq!(events.borrow().len(), count);
}

#[test]
fn double_click_follows_both_clicks_in_the_same_dispatch() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    ui.update(|w, cx| {
        probe.update(cx, |s, cx| {
            s.clickable = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let position = ui.debug_bounds("drag-target").unwrap().center();
    for click_count in [1, 2] {
        ui.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count,
            ..Default::default()
        });
        ui.read(|cx| {
            let data = probe.read(cx).events.borrow();
            let mut expected = vec!["pointerdown", "pointerup", "click"];
            if click_count == 2 {
                expected.push("dblclick");
            }
            assert_eq!(
                data.iter()
                    .map(|e| e["type"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(data.iter().all(|e| e["nodeId"] == "child"));
        });
        ui.read(|cx| probe.read(cx).events.borrow_mut().clear());
        ui.update(|w, cx| w.render_frame(cx));
    }
}

#[test]
fn double_click_and_context_menu_are_delivered_once() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: pos,
        click_count: 2,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: pos,
        click_count: 2,
        ..Default::default()
    });
    ui.simulate_mouse_down(pos, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(pos, MouseButton::Right, Modifiers::default());
    ui.read(|cx| {
        let data = probe.read(cx).events.borrow();
        assert_eq!(data.len(), 4, "{data:?}");
        assert_eq!(data[2]["type"], "dblclick");
        assert_eq!(data[3]["type"], "contextmenu");
        assert_eq!(data[3]["button"], 2);
        assert!(data.iter().all(|e| e["nodeId"] == "child"));
    });
}

#[test]
fn slop_enlarges_only_hitbox_and_preserves_measured_bounds() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    ui.update(|w, cx| {
        probe.update(cx, |s, cx| {
            s.expand = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let handle = ui.debug_bounds("drag-target").unwrap();
    assert_eq!(handle.size.width, px(1.));
    for (dx, dy, owner, width) in [
        (-2., -1., "child", 1.),
        (3., 1., "child", 1.),
        (-4., 1., "parent", 300.),
        (0., -3., "parent", 300.),
    ] {
        let pos = handle.origin + point(px(dx), px(dy));
        ui.simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_up(pos, MouseButton::Left, Modifiers::default());
        ui.read(|cx| {
            let mut data = probe.read(cx).events.borrow_mut();
            assert_eq!(data.len(), 2, "{data:?}");
            assert_eq!(data[0]["nodeId"], owner, "{data:?}");
            assert_eq!(data[0]["clientWidth"].as_f64(), Some(width));
            if owner == "child" {
                assert_eq!(data[0]["clientHeight"].as_f64(), Some(100.));
                assert_eq!(data[0]["parentWidth"].as_f64(), Some(300.));
            }
            data.clear();
        });
    }
}

#[test]
fn window_deactivation_cancels_drag_and_drops_listeners() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, _| assert!(w.is_window_active()));
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    ui.simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
    ui.deactivate_window();
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
    ui.simulate_mouse_up(pos, MouseButton::Left, Modifiers::default());
    ui.read(|cx| {
        let data = probe.read(cx).events.borrow();
        assert_eq!(data.len(), 2, "{data:?}");
        assert_eq!(data[1]["type"], "pointercancel");
    });
}

#[test]
fn high_rate_drag_keeps_latest_move_until_ack_or_release() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let events = ui.read(|cx| probe.read(cx).events.clone());
    let m = Modifiers::default();
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    for i in 1..=1000 {
        ui.simulate_mouse_move(
            point(pos.x + px(i as f32 / 4.), pos.y),
            MouseButton::Left,
            m,
        );
    }
    assert_eq!(events.borrow().len(), 2);
    ui.update(|w, cx| {
        probe.update(cx, |s, cx| {
            s.ack = 2;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert_eq!(events.borrow().len(), 3);
    assert_eq!(events.borrow()[2]["parentX"].as_f64(), Some(294.));
    for i in 1..=5 {
        ui.simulate_mouse_move(point(pos.x - px(i as f32), pos.y), MouseButton::Left, m);
    }
    assert_eq!(events.borrow().len(), 3);
    ui.simulate_mouse_up(point(pos.x - px(5.), pos.y), MouseButton::Left, m);
    let data = events.borrow();
    assert_eq!(data.len(), 5);
    assert_eq!(data[3]["type"], "pointermove");
    assert_eq!(data[3]["parentX"].as_f64(), Some(39.));
    assert_eq!(data[4]["type"], "pointerup");
}

#[test]
fn a_parked_frame_cannot_capture_and_mid_drag_rejection_cancels_once() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let moved = point(pos.x + px(60.), pos.y);
    let (events, parked) = ui.read(|cx| {
        let state = probe.read(cx);
        (state.events.clone(), state.parked.clone())
    });
    let m = Modifiers::default();
    parked.set(true);
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
    ui.simulate_mouse_up(pos, MouseButton::Left, m);
    assert!(events.borrow().is_empty());

    for i in 0..20 {
        parked.set(false);
        ui.simulate_mouse_down(pos, MouseButton::Left, m);
        ui.update(|w, _| assert!(w.captured_hitbox().is_some()));
        parked.set(true);
        if i % 2 == 0 {
            ui.simulate_mouse_move(moved, MouseButton::Left, m);
            ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        }
        ui.simulate_mouse_up(pos, MouseButton::Left, m);
        ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        parked.set(false);
        ui.simulate_keystrokes("escape");
        let mut data = events.borrow_mut();
        assert_eq!(data.len(), 2, "{data:?}");
        assert_eq!(data[0]["type"], "pointerdown");
        assert_eq!(data[1]["type"], "pointercancel");
        data.clear();
    }
    // Returning to the same view must allow a new drag immediately.
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    ui.simulate_mouse_up(pos, MouseButton::Left, m);
    assert_eq!(events.borrow()[1]["type"], "pointerup");
}

#[test]
fn final_motion_coalesced_into_release_supersedes_pending_samples() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let m = Modifiers::default();
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    for dx in [10., 20.] {
        ui.simulate_mouse_move(point(pos.x + px(dx), pos.y), MouseButton::Left, m);
    }
    ui.simulate_mouse_up(point(pos.x + px(30.), pos.y), MouseButton::Left, m);
    ui.update(|w, cx| {
        assert!(w.captured_hitbox().is_none());
        let data = probe.read(cx).events.borrow();
        assert_eq!(data.len(), 4, "{data:?}");
        assert_eq!(data[2]["type"], "pointermove");
        assert_eq!(data[2]["parentX"].as_f64(), Some(74.));
        assert_eq!(data[3]["type"], "pointerup");
        assert_eq!(data[2]["x"], data[3]["x"]);
    });
}

#[test]
fn escape_after_capture_transfer_does_not_release_the_new_owner() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let other = point(pos.x + px(30.), pos.y);
    let m = Modifiers::default();
    ui.simulate_mouse_down(other, MouseButton::Left, m);
    let other_hit = ui.update(|w, _| w.captured_hitbox().unwrap());
    ui.simulate_mouse_up(other, MouseButton::Left, m);
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    ui.update(|w, _| {
        assert_ne!(w.captured_hitbox(), Some(other_hit));
        w.capture_pointer(other_hit);
    });
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| {
        assert!(!w.default_prevented(), "the previous grip consumed Escape");
        assert_eq!(w.captured_hitbox(), Some(other_hit));
        let data = probe.read(cx).events.borrow();
        assert_eq!(data.len(), 4, "{data:?}");
        assert_eq!(data[3]["type"], "pointercancel");
        w.release_pointer();
    });
    ui.simulate_mouse_up(pos, MouseButton::Left, m);
}

#[test]
fn drag_only_skips_idle_motion_and_releases_capture_and_old_listeners() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let outside = point(px(12.), px(320.));
    let events = ui.read(|cx| probe.read(cx).events.clone());
    let refresh = |ui: &mut VisualTestContext, drag_only: bool| {
        ui.update(|w, cx| {
            probe.update(cx, |s, cx| {
                s.drag_only = drag_only;
                cx.notify();
            });
            w.render_frame(cx);
        });
    };
    refresh(ui, true);
    let lifetime = ui.read(|cx| probe.read(cx).lifetime.clone());
    for i in 0..=1000 {
        ui.simulate_mouse_move(
            point(pos.x, pos.y + px(i as f32 / 25.)),
            None,
            Modifiers::default(),
        );
    }
    assert!(events.borrow().is_empty());
    for _ in 0..100 {
        ui.simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_move(outside, MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_move(pos, None, Modifiers::default());
        ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        let data = std::mem::take(&mut *events.borrow_mut());
        assert_eq!(data.len(), 3, "{data:?}");
        assert!(data.iter().all(|e| e["nodeId"] == "child"));
        assert_eq!(data[0]["type"], "pointerdown");
        assert_eq!(data[1]["type"], "pointermove");
        assert_eq!(data[2]["type"], "pointerup");
    }
    refresh(ui, false);
    refresh(ui, false);
    assert!(lifetime.upgrade().is_none());
    ui.simulate_mouse_move(pos, None, Modifiers::default());
    assert_eq!(events.borrow()[0]["type"], "pointermove");
}

#[test]
fn hover_coalesces_without_press_and_drops_pending_on_leave() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let events = ui.read(|cx| probe.read(cx).events.clone());
    for i in 0..=1000 {
        ui.simulate_mouse_move(
            point(pos.x, pos.y + px(i as f32 / 25.)),
            None,
            Modifiers::default(),
        );
    }
    assert_eq!(events.borrow().len(), 1);
    assert_eq!(events.borrow()[0]["nodeId"], "child");
    assert_eq!(events.borrow()[0]["buttons"], 0);
    ui.update(|w, cx| {
        probe.update(cx, |s, cx| {
            s.ack = 1;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert_eq!(events.borrow().len(), 2);
    assert_eq!(events.borrow()[1]["parentY"].as_f64(), Some(120.));
    ui.simulate_mouse_move(pos, None, Modifiers::default());
    ui.simulate_mouse_move(point(px(1.), px(2.)), None, Modifiers::default());
    ui.update(|w, cx| {
        probe.update(cx, |s, cx| {
            s.ack = 2;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert_eq!(events.borrow().len(), 2);
}

#[test]
fn middle_release_during_left_drag_preserves_capture_without_leaking_it() {
    let mut app = TestAppContext::single();
    let (probe, ui) = probe(&mut app);
    ui.update(|w, _| w.activate_window());
    let pos = ui.debug_bounds("drag-target").unwrap().center();
    let events = ui.read(|cx| probe.read(cx).events.clone());
    let m = Modifiers::default();
    let outside = point(px(411.), px(320.));
    for cycle in 0..100 {
        ui.simulate_mouse_down(pos, MouseButton::Left, m);
        ui.simulate_mouse_down(pos, MouseButton::Middle, m);
        ui.simulate_mouse_up(pos, MouseButton::Middle, m);
        ui.update(|w, cx| {
            assert!(w.captured_hitbox().is_some(), "lost left drag at {cycle}");
            w.render_frame(cx);
        });
        ui.simulate_mouse_move(outside, MouseButton::Left, m);
        if cycle % 2 == 1 {
            ui.simulate_keystrokes("escape");
        }
        ui.simulate_mouse_up(outside, MouseButton::Left, m);
        ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        let data = events.take();
        let end = if cycle % 2 == 1 {
            "pointercancel"
        } else {
            "pointerup"
        };
        assert_eq!(
            data.iter()
                .map(|e| e["type"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["pointerdown", "pointermove", end],
            "cycle {cycle}"
        );
        assert!(data.iter().all(|e| e["nodeId"] == "child"));
    }
}
