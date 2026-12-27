//! Exercise the original thresholds form in both viewport widths. Track
//! weak references only, so the test cannot keep a closed form alive.
use super::super::context_menu::{press, send};
use super::*;
use gpui_kit::{
    component::input::InputState, point, test::TestQueryExt, Focusable, KeyDownEvent, KeyUpEvent,
    Keystroke, MouseButton, ScrollDelta, ScrollEvent, Subscription, WeakEntity, WeakFocusHandle,
};
use std::{cell::RefCell, rc::Rc};

/// In the narrow English layout the final tab begins outside the viewport.
/// Use a native wheel and pointer so a semantic click cannot hide an
/// inaccessible tab. Other combinations should allow a direct click.
pub(super) fn open_tab(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    zh: bool,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let viewport = app
        .update_window(window, |_, w, _| {
            w.activate_window();
            w.viewport_size()
        })
        .unwrap();
    let bounds = |app: &mut HeadlessAppContext, label: &str| {
        app.update_window(window, |_, w, _| w.find_by_label(label).bounds())
            .unwrap()
    };
    if !zh && viewport.width == px(760.) {
        let anchor = "Services & Containers";
        let initial = bounds(app, anchor);
        send(
            app,
            window,
            ScrollEvent {
                position: initial.center(),
                delta: ScrollDelta::Pixels(point(px(-760.), px(0.))),
                ..Default::default()
            },
        );
        frame(app, window);
        snapshot(app, "alert-tab-scrolled");
        let after = bounds(app, anchor);
        assert!(
            after.left() < initial.left(),
            "tab bar did not scroll: {initial:?} -> {after:?}"
        );
        eprintln!("alert-tab scrolled {initial:?} -> {after:?}");
    }
    let tab = bounds(
        app,
        if zh {
            "告警与阈值"
        } else {
            "Alerts & Rules"
        },
    );
    assert!(
        tab.left() >= px(0.) && tab.right() <= viewport.width,
        "tab outside viewport: {tab:?}"
    );
    eprintln!("alert-tab click {tab:?}");
    let pos = tab.center();
    press(app, window, MouseButton::Left, pos.x.into(), pos.y.into());
}

#[derive(Default)]
pub(super) struct Tracker {
    watch: Option<Subscription>,
    fields: Rc<RefCell<Vec<WeakEntity<InputState>>>>,
    handles: Vec<WeakFocusHandle>,
}

impl Tracker {
    pub(super) fn observe(&mut self, app: &mut HeadlessAppContext) {
        let fields = self.fields.clone();
        self.watch = Some(app.update(|cx| {
            cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
        }));
    }

    pub(super) fn traverse(
        &mut self,
        app: &mut HeadlessAppContext,
        window: AnyWindowHandle,
        snapshot: impl Fn(&mut HeadlessAppContext, &str),
    ) {
        drop(self.watch.take());
        let mut inputs = app.update(|cx| {
            self.fields
                .borrow()
                .iter()
                .filter_map(|weak| weak.upgrade())
                .filter(|input| input.read(cx).value().parse::<f64>().is_ok())
                .collect::<Vec<_>>()
        });
        app.update_window(window, |_, w, cx| {
            w.activate_window();
            inputs.sort_by_key(|input| {
                let center = input.read(cx).input_bounds().center();
                (
                    f32::from(center.y).round() as i32,
                    f32::from(center.x).round() as i32,
                )
            });
            for input in &inputs {
                let state = input.read(cx);
                self.handles
                    .push(Focusable::focus_handle(state, cx).downgrade());
            }
        })
        .unwrap();
        assert_eq!(inputs.len(), 19, "all numeric alert thresholds");
        let start = app
            .update_window(window, |_, w, cx| {
                // The wide layout fits more columns. Only the narrow case
                // must begin with an off-screen last field. Every step below
                // still checks visibility, focus, hit-testing and release.
                if w.viewport_size().width == px(760.) {
                    let bottom = inputs.last().unwrap().read(cx).input_bounds();
                    assert!(
                        bottom.top() > w.viewport_size().height,
                        "narrow fixture must require scrolling"
                    );
                }
                inputs[0].read(cx).input_bounds().center()
            })
            .unwrap();
        press(
            app,
            window,
            MouseButton::Left,
            start.x.into(),
            start.y.into(),
        );
        let end = inputs.len() - 1;
        for (i, index) in (0..=end).chain((0..end).rev()).enumerate() {
            if i > 0 {
                let keystroke =
                    Keystroke::parse(if i <= end { "tab" } else { "shift-tab" }).unwrap();
                send(
                    app,
                    window,
                    KeyDownEvent {
                        keystroke: keystroke.clone(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                );
                send(app, window, KeyUpEvent { keystroke });
            }
            frame(app, window);
            let center = app
                .update_window(window, |_, w, cx| {
                    let input = inputs[index].read(cx);
                    let r = input.input_bounds();
                    let focused = Focusable::focus_handle(input, cx).is_focused(w);
                    assert!(focused, "lost focus at {index}");
                    assert!(r.size.width > px(0.) && r.size.height > px(0.));
                    assert!(
                        r.left() >= px(0.)
                            && r.top() >= px(0.)
                            && r.right() <= w.viewport_size().width
                            && r.bottom() <= w.viewport_size().height,
                        "focus outside window at {index}: {r:?}"
                    );
                    let state = json!({
                        "index":index, "value":input.value().to_string(),
                        "top":f32::from(r.top()), "bottom":f32::from(r.bottom())
                    });
                    eprintln!("alert-focus {state}");
                    r.center()
                })
                .unwrap();
            if i == end || i == 2 * end {
                snapshot(
                    app,
                    if i == end {
                        "alert-last"
                    } else {
                        "alert-first"
                    },
                );
                // A real click at the newly focused caret row also proves
                // the input did not remain underneath another pane.
                press(
                    app,
                    window,
                    MouseButton::Left,
                    center.x.into(),
                    center.y.into(),
                );
                app.update_window(window, |_, w, cx| {
                    assert!(Focusable::focus_handle(inputs[index].read(cx), cx).is_focused(w));
                })
                .unwrap();
            }
        }
    }

    pub(super) fn check_release(&mut self, app: &mut HeadlessAppContext, window: AnyWindowHandle) {
        frame(app, window);
        assert_eq!(self.handles.len(), 19);
        assert!(
            self.fields
                .borrow()
                .iter()
                .all(|input| input.upgrade().is_none()),
            "retained alert field"
        );
        assert!(
            self.handles.iter().all(|h| h.upgrade().is_none()),
            "retained alert focus"
        );
        eprintln!("released 19 alert fields and focus handles");
    }
}

fn frame(app: &mut HeadlessAppContext, window: AnyWindowHandle) {
    for _ in 0..4 {
        app.run_until_parked();
        app.update_window(window, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        })
        .unwrap();
    }
}
