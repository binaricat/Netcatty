use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

struct Layers {
    depth: usize,
    replace: bool,
    outside: FocusHandle,
    controls: Vec<WeakFocusHandle>,
    tree: SemanticView,
}

impl Render for Layers {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let order = Order::default();
        let mut page = div().id("page").size_full();
        let mut scopes = Vec::new();
        for id in ["opener", "drawer", "modal"]
            .into_iter()
            .take(self.depth + 1)
        {
            if self.replace && id == "drawer" {
                continue;
            }
            let node = self.tree.node(id).unwrap();
            scopes.push(order.enter(node));
            page = page.child(order.bind(
                div().size(px(32.)),
                node,
                &SharedString::from(id),
                || Rc::new(|_, _| None),
                w,
                cx,
            ));
        }
        drop(scopes);
        self.controls = order
            .stops
            .borrow()
            .iter()
            .map(|s| s.focus.downgrade())
            .collect();
        div()
            .track_focus(&self.outside)
            .size_full()
            .child(order.attach(page, "layers", w, cx))
    }
}

#[test]
fn nested_dialogs_restore_only_in_their_surface_and_drop_focus_handles() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let mut tree = SemanticView::new("layers".into());
    let nodes = ["opener", "drawer", "modal"]
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            json!({"op":"insert","parentId":"~","index":i,"node":{"id":id,"kind":"Box",
            "props":{"layout":{"tabIndex":0,"dialog":i>0,"modal":i==2}}}})
        })
        .collect::<Vec<_>>();
    let batch = json!({"kind":"host-ui.v2.update","instanceId":"layers","sequence":1,"ops":nodes});
    tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
        .unwrap();
    let (view, ui) = app.add_window_view(|_, cx| Layers {
        depth: 0,
        replace: false,
        outside: cx.focus_handle(),
        controls: vec![],
        tree,
    });
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let display = |ui: &mut VisualTestContext, depth: usize| {
        ui.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.depth = depth;
                cx.notify();
            })
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.read(|cx| view.read(cx).controls.last().unwrap().clone())
    };
    let assert_focus = |ui: &mut VisualTestContext, expected: &WeakFocusHandle| {
        ui.update(|w, cx| {
            assert_eq!(
                w.focused(cx).map(|f| f.downgrade()).as_ref(),
                Some(expected)
            )
        });
    };
    let opener = display(ui, 0);
    ui.update(|w, cx| w.focus(&opener.upgrade().unwrap(), cx));
    let drawer = display(ui, 1);
    assert_focus(ui, &drawer);
    ui.simulate_keystrokes("tab");
    assert_focus(ui, &opener);
    ui.simulate_keystrokes("tab");
    assert_focus(ui, &drawer);
    let modal = display(ui, 2);
    ui.simulate_keystrokes("tab");
    assert_focus(ui, &modal);
    display(ui, 1);
    assert_focus(ui, &drawer);
    assert!(modal.upgrade().is_none());
    let modal = display(ui, 2);
    display(ui, 0);
    assert_focus(ui, &opener);
    assert!(modal.upgrade().is_none() && drawer.upgrade().is_none());

    let drawer = display(ui, 1);
    ui.update(|_, cx| view.update(cx, |s, _| s.replace = true));
    let replacement = display(ui, 2);
    assert!(drawer.upgrade().is_none());
    assert_focus(ui, &replacement);
    display(ui, 0);
    assert_focus(ui, &opener);
    assert!(replacement.upgrade().is_none());
    ui.update(|_, cx| view.update(cx, |s, _| s.replace = false));

    display(ui, 1);
    let outside = ui.read(|cx| view.read(cx).outside.downgrade());
    ui.update(|w, cx| w.focus(&outside.upgrade().unwrap(), cx));
    for depth in [0, 1, 2, 0] {
        display(ui, depth);
        assert_focus(ui, &outside);
    }
}
