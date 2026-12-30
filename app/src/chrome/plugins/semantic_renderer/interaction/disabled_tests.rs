//! A disabled control loses its editor, callbacks and native focus. Only
//! its position in the active page remains available for sequential Tab.
use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

struct Panel {
    root: FocusHandle,
    handles: Vec<WeakFocusHandle>,
    disabled: bool,
    remove_last: bool,
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let order = Order::default();
        let mut tree = SemanticView::new("panel".into());
        let mut el = div().size_full().id("panel").track_focus(&self.root);
        self.handles.clear();
        // First in document order, but middle in keyboard order.
        for (i, index) in [2, 1, 0].into_iter().enumerate() {
            if self.remove_last && i == 2 {
                continue;
            }
            let id = format!("button-{i}");
            let disabled = i == 0 && self.disabled;
            let item = json!({"id":id,"kind":"Button","props":{"title":id,
                "disabled":disabled,"layout":{"tabIndex":index}},"events":["click"]});
            let batch = json!({"kind":"host-ui.v2.update","instanceId":"panel","sequence":i+1,
                "ops":[{"op":"insert","parentId":"~","index":i,"node":item}]});
            tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
                .unwrap();
            el = el.child(order.bind(
                div().size(px(20.)),
                tree.node(&id).unwrap(),
                &SharedString::from(id),
                || Rc::new(|_, _| None),
                w,
                cx,
            ));
            if !disabled {
                self.handles
                    .push(order.stops.borrow().last().unwrap().focus.downgrade());
            }
        }
        order.set_root(self.root.clone());
        order.attach(el, "panel", w, cx)
    }
}

#[test]
fn disabled_control_releases_focus_but_tab_continues_in_both_directions() {
    let mut app = TestAppContext::single();
    let (panel, ui) = app.add_window_view(|_, cx| Panel {
        root: cx.focus_handle(),
        handles: Vec::new(),
        disabled: false,
        remove_last: false,
    });
    ui.update(|w, _| w.activate_window());
    for (key, destination) in [("shift-tab", 1), ("tab", 2)] {
        let redraw = |ui: &mut VisualTestContext, disabled| {
            ui.update(|w, cx| {
                panel.update(cx, |s, cx| {
                    s.disabled = disabled;
                    cx.notify();
                });
                w.render_frame(cx);
            });
            ui.run_until_parked();
        };
        redraw(ui, false);
        let handles = ui.read(|cx| panel.read(cx).handles.clone());
        ui.update(|w, cx| w.focus(&handles[0].upgrade().unwrap(), cx));
        redraw(ui, true);
        redraw(ui, true);
        assert!(handles[0].upgrade().is_none());
        ui.update(|w, cx| assert!(panel.read(cx).root.is_focused(w)));
        ui.simulate_keystrokes(key);
        ui.update(|w, _| assert!(handles[destination].upgrade().unwrap().is_focused(w)));
    }
}

#[test]
fn removing_a_focused_inline_action_restores_only_its_own_page() {
    let mut app = TestAppContext::single();
    let (panel, ui) = app.add_window_view(|_, cx| Panel {
        root: cx.focus_handle(),
        handles: Vec::new(),
        disabled: false,
        remove_last: false,
    });
    ui.update(|w, _| w.activate_window());
    for focused in [0, 2] {
        let redraw = |ui: &mut VisualTestContext, remove| {
            ui.update(|w, cx| {
                panel.update(cx, |s, cx| {
                    s.remove_last = remove;
                    cx.notify();
                });
                w.render_frame(cx);
            });
            ui.run_until_parked();
        };
        redraw(ui, false);
        let handles = ui.read(|cx| panel.read(cx).handles.clone());
        ui.update(|w, cx| w.focus(&handles[focused].upgrade().unwrap(), cx));
        redraw(ui, true);
        redraw(ui, true);
        assert!(handles[2].upgrade().is_none());
        ui.update(|w, cx| {
            assert_eq!(panel.read(cx).root.is_focused(w), focused == 2);
            assert_eq!(handles[0].upgrade().unwrap().is_focused(w), focused == 0);
        });
    }
}
