use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

struct Labels {
    host: FocusHandle,
    root: FocusHandle,
    clicks: Rc<Cell<u64>>,
    request: u64,
    ack: u64,
    disabled: bool,
    target: Option<WeakFocusHandle>,
}

impl Render for Labels {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut order = Order::default();
        order.acknowledge(self.ack);
        let mut tree = SemanticView::new("labels".into());
        let mut layout = json!({"tabIndex":0});
        if self.request != 0 {
            layout["focusRequest"] = json!(self.request);
        }
        let nodes = [
            json!({"id":"caption","kind":"Stack","props":{},"events":["click"]}),
            json!({"id":"target","kind":"Select","props":{"value":"a","options":[{"label":"A","value":"a"}],"disabled":self.disabled,"layout":layout},"events":["change"]}),
        ];
        let ops = nodes
            .iter()
            .enumerate()
            .map(|(i, node)| json!({"op":"insert","parentId":"~","index":i,"node":node}))
            .collect::<Vec<_>>();
        let batch =
            json!({"kind":"host-ui.v2.update","instanceId":"labels","sequence":1,"ops":ops});
        tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
            .unwrap();
        let mut page = div()
            .id("labels")
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.root);
        for id in ["caption", "target"] {
            let node = tree.node(id).unwrap();
            let _node = order.enter(node);
            let clicks = self.clicks.clone();
            let el = order.bind(
                div().w(px(160.)).h(px(32.)),
                node,
                &SharedString::from(id),
                || {
                    let clicks = clicks.clone();
                    Rc::new(move |_, _| {
                        clicks.set(clicks.get() + 1);
                        Some(clicks.get())
                    })
                },
                w,
                cx,
            );
            page = page.child(el);
        }
        self.target = order.stops.borrow().last().map(|s| s.focus.downgrade());
        div()
            .size_full()
            .child(order.attach(page, "fixture", w, cx))
            .child(div().track_focus(&self.host).size(px(10.)))
    }
}

fn display(view: &Entity<Labels>, ui: &mut VisualTestContext, change: impl FnOnce(&mut Labels)) {
    ui.update(|w, cx| {
        view.update(cx, |s, cx| {
            change(s);
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.run_until_parked();
}

#[test]
fn labels_consume_only_a_matching_click_while_focus_and_target_are_current() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, cx| Labels {
        host: cx.focus_handle(),
        root: cx.focus_handle(),
        clicks: Default::default(),
        request: 0,
        ack: 0,
        disabled: false,
        target: None,
    });
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
        view.read(cx).host.clone().focus(w, cx);
    });
    ui.run_until_parked();
    let host = ui.read(|cx| view.read(cx).host.clone());
    let target = ui.read(|cx| view.read(cx).target.clone().unwrap());
    let caption = point(px(20.), px(16.));
    display(&view, ui, |s| s.request = 42);
    ui.update(|w, _| assert!(host.is_focused(w)));
    ui.simulate_click(caption, Modifiers::default());
    display(&view, ui, |s| assert_eq!(s.clicks.get(), 1));
    display(&view, ui, |s| {
        s.request = 1;
        s.ack = 1;
    });
    ui.update(|w, cx| {
        assert!(target.upgrade().unwrap().is_focused(w));
        host.focus(w, cx);
    });
    display(&view, ui, |_| {});
    ui.update(|w, _| assert!(host.is_focused(w)));

    // A cancelled label cannot be retried later with a property update.
    ui.simulate_click(caption, Modifiers::default());
    display(&view, ui, |s| s.ack = 2);
    display(&view, ui, |s| s.request = 2);
    ui.update(|w, _| assert!(!target.upgrade().unwrap().is_focused(w)));

    // While the worker processed the click, the user moved to the host.
    ui.update(|w, cx| target.upgrade().unwrap().focus(w, cx));
    ui.simulate_click(caption, Modifiers::default());
    ui.update(|w, cx| {
        assert!(!host.is_focused(w), "click must start inside the plugin");
        host.focus(w, cx);
    });
    display(&view, ui, |s| {
        s.request = 3;
        s.ack = 3;
    });
    ui.update(|w, _| assert!(host.is_focused(w)));

    ui.simulate_click(caption, Modifiers::default());
    display(&view, ui, |s| {
        assert_eq!(s.clicks.get(), 4);
        s.disabled = true;
    });
    assert!(target.upgrade().is_none());
    display(&view, ui, |s| {
        s.disabled = false;
        s.request = 4;
        s.ack = 4;
    });
    ui.update(|w, cx| {
        assert!(!view
            .read(cx)
            .target
            .as_ref()
            .unwrap()
            .upgrade()
            .unwrap()
            .is_focused(w))
    });
}
