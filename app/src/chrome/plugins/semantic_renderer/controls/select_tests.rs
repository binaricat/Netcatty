use super::*;
use gpui_kit::test::TestWindowExt;
use std::prelude::v1::test;

#[derive(Default)]
struct Probe {
    disabled: bool,
    borderless: bool,
    long: bool,
    bottom: bool,
    hidden: bool,
    changed: Rc<RefCell<Vec<Value>>>,
    trigger: Option<FocusHandle>,
}

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .size_full()
            .flex()
            .p(px(24.))
            .when(self.bottom, |d| d.items_end())
            .when(!self.bottom, |d| d.items_start());
        if self.hidden {
            return root;
        }
        let mut props = json!({
            "value":"a", "disabled":self.disabled, "controlFont":true,
            "layout":{"height":28,"border":"all","borderRgba":24},
            "options":[
                {"label":"A","value":"a"},
                {"label":"B","value":"b","disabled":true},
                {"label":"C","value":"c"}
            ]
        });
        if self.long {
            props["options"] = Value::Array(
                (0..40)
                    .map(|i| json!({"label":format!("Choice {i}"),"value":i.to_string(),"disabled": i == 0 || i == 39}))
                    .collect(),
            );
            props["value"] = json!("36");
        }
        if self.borderless {
            props["layout"] =
                json!({"backgroundRgba":255,"radiusPx":0,"pl":7,"pr":7,"minHeight":24});
        }
        let changed = self.changed.clone();
        let send: SendEvent = Rc::new(move |event, _| {
            changed.borrow_mut().push(event);
            Some(1)
        });
        let focus = self.trigger.get_or_insert_with(|| cx.focus_handle());
        let mut field = div().track_focus(focus);
        field.interactivity().element_id = Some("field".into());
        let field = if self.disabled {
            field
        } else {
            bind_select(field, &"example".into(), w, cx)
        };
        root.child(field.child(select(
            &props,
            "example".into(),
            send,
            &UiTokens::light_snow(),
            false,
            w,
            cx,
        )))
    }
}

fn probe(app: &mut TestAppContext) -> (Entity<Probe>, &mut VisualTestContext, Point<Pixels>) {
    app.update(gpui_kit::init);
    let (probe, ui) = app.add_window_view(|_, _| Probe::default());
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    ui.run_until_parked();
    let at = ui.debug_bounds("plugin-select-3").unwrap().center();
    (probe, ui, at)
}

fn click_at(ui: &mut VisualTestContext, at: Point<Pixels>) {
    ui.simulate_click(at, Modifiers::default());
    ui.update(|w, cx| w.render_frame(cx));
}

const OPTION: &str = "example:menu-option-2";

#[test]
fn repeated_press_and_outside_click_dismiss_without_changes() {
    let mut app = TestAppContext::single();
    let (probe, ui, at) = probe(&mut app);
    for pos in [at, point(px(400.), px(200.))] {
        click_at(ui, at);
        assert!(ui.debug_bounds(OPTION).is_some());
        click_at(ui, pos);
        assert!(ui.debug_bounds(OPTION).is_none(), "{pos:?}");
    }
    ui.read(|cx| assert!(probe.read(cx).changed.borrow().is_empty()));
}

#[test]
fn escape_cancels_and_return_commits_enabled_option_once() {
    let mut app = TestAppContext::single();
    let (probe, ui, at) = probe(&mut app);
    click_at(ui, at);
    ui.simulate_keystrokes("down escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds(OPTION).is_none());
    ui.read(|cx| assert!(probe.read(cx).changed.borrow().is_empty()));
    click_at(ui, at);
    ui.simulate_keystrokes("down");
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds(OPTION).is_none());
    ui.read(|cx| {
        assert_eq!(
            *probe.read(cx).changed.borrow(),
            vec![json!({"type":"change","value":"c"})]
        )
    });
}

#[test]
fn mouse_ignores_disabled_and_unchanged_choices() {
    let mut app = TestAppContext::single();
    let (probe, ui, at) = probe(&mut app);
    click_at(ui, at);
    let disabled = ui.debug_bounds("example:menu-option-1").unwrap().center();
    click_at(ui, disabled);
    let current = ui.debug_bounds("example:menu-option-0").unwrap().center();
    click_at(ui, current);
    assert!(ui.debug_bounds(OPTION).is_none());
    ui.read(|cx| assert!(probe.read(cx).changed.borrow().is_empty()));
    click_at(ui, at);
    let next = ui.debug_bounds(OPTION).unwrap().center();
    click_at(ui, next);
    assert!(ui.debug_bounds(OPTION).is_none());
    ui.read(|cx| {
        assert_eq!(
            *probe.read(cx).changed.borrow(),
            vec![json!({"type":"change","value":"c"})]
        )
    });
}

#[test]
fn disabled_deactivated_and_removed_menus_release_their_focus() {
    let mut app = TestAppContext::single();
    let (probe, ui, at) = probe(&mut app);
    for i in 0..30 {
        click_at(ui, at);
        assert!(ui.debug_bounds(OPTION).is_some());
        let focus = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
        if i % 3 == 0 {
            ui.deactivate_window();
        } else {
            ui.update(|_, cx| {
                probe.update(cx, |p, cx| {
                    p.disabled = i % 3 == 1;
                    p.hidden = !p.disabled;
                    cx.notify();
                })
            });
        }
        for _ in 0..3 {
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
        }
        assert!(ui.debug_bounds(OPTION).is_none(), "open at iteration {i}");
        assert!(
            focus.upgrade().is_none(),
            "retained menu focus at iteration {i}"
        );
        ui.update(|w, cx| {
            probe.update(cx, |p, cx| {
                p.hidden = false;
                p.disabled = false;
                cx.notify();
            });
            w.activate_window();
            w.render_frame(cx);
        });
        ui.run_until_parked();
    }
    ui.read(|cx| assert!(probe.read(cx).changed.borrow().is_empty()));
}

#[test]
fn keyboard_open_and_cancel_restore_the_existing_tab_stop() {
    let mut app = TestAppContext::single();
    let (probe, ui, _) = probe(&mut app);
    let focus = ui.read(|cx| probe.read(cx).trigger.clone().unwrap());
    ui.update(|w, cx| focus.focus(w, cx));
    for key in ["space", "down", "up", "enter"] {
        ui.simulate_keystrokes(key);
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds(OPTION).is_some(), "{key}");
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(focus.is_focused(w), "focus lost after {key}");
        });
        assert!(ui.debug_bounds(OPTION).is_none());
    }
    ui.read(|cx| assert!(probe.read(cx).changed.borrow().is_empty()));
}

#[test]
fn flat_select_respects_its_authored_height_and_remains_interactive() {
    let mut app = TestAppContext::single();
    let (probe, ui, _) = probe(&mut app);
    probe.update(ui, |p, cx| {
        p.borderless = true;
        cx.notify()
    });
    ui.update(|w, cx| w.render_frame(cx));
    let bounds = ui.debug_bounds("plugin-select-3").unwrap();
    assert_eq!(bounds.size.height, px(24.));
    click_at(ui, bounds.center());
    assert!(ui.debug_bounds(OPTION).is_some());
}

#[test]
fn open_list_follows_trigger_and_keeps_it_clickable_near_window_edge() {
    let mut app = TestAppContext::single();
    let (probe, ui, at) = probe(&mut app);
    click_at(ui, at);
    let original = ui.debug_bounds(OPTION).unwrap();
    let anchor = ui.debug_bounds("plugin-select-3").unwrap();
    assert!(original.top() > anchor.bottom());
    // Reposition an already open list. Another press should dismiss it,
    // not pick the option that happens to land under the trigger.
    probe.update(ui, |p, cx| {
        p.bottom = true;
        cx.notify()
    });
    for _ in 0..3 {
        ui.update(|w, cx| w.render_frame(cx));
    }
    let trigger = ui.debug_bounds("plugin-select-3").unwrap();
    let end = ui.debug_bounds(OPTION).unwrap();
    assert!(trigger.top() > anchor.bottom());
    assert!(
        end.bottom() <= trigger.top(),
        "menu end {end:?} trigger {trigger:?}"
    );
    click_at(ui, trigger.center());
    assert!(ui.debug_bounds(OPTION).is_none());
    ui.read(|cx| assert!(probe.read(cx).changed.borrow().is_empty()));
}

#[test]
fn opening_a_long_list_reveals_the_current_value_and_allows_navigation() {
    let mut app = TestAppContext::single();
    let (probe, ui, _) = probe(&mut app);
    probe.update(ui, |p, cx| {
        p.long = true;
        cx.notify()
    });
    ui.simulate_resize(size(px(480.), px(250.)));
    ui.update(|w, cx| w.render_frame(cx));
    let trigger = ui.debug_bounds("plugin-select-40").unwrap();
    click_at(ui, trigger.center());
    let visible = |ui: &mut VisualTestContext, index: &'static str| {
        ui.update(|w, cx| w.render_frame(cx));
        let row = ui.debug_bounds(index).unwrap();
        assert!(
            row.top() >= trigger.bottom() && row.bottom() <= px(250.),
            "row {index} at {row:?}, trigger {trigger:?}"
        );
    };
    visible(ui, "example:menu-option-36");
    ui.simulate_keystrokes("home");
    visible(ui, "example:menu-option-1");
    ui.simulate_keystrokes("end");
    visible(ui, "example:menu-option-38");
    ui.simulate_keystrokes("enter");
    ui.read(|cx| {
        assert_eq!(
            *probe.read(cx).changed.borrow(),
            vec![json!({"type":"change","value":"38"})]
        )
    });
}
