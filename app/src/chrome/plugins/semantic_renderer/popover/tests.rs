use super::*;
use std::prelude::v1::test;

#[test]
fn anchored_and_pointer_menus_stay_inside_the_view() {
    let view = Bounds::new(point(px(210.), px(50.)), size(px(600.), px(400.)));
    let win = size(px(1200.), px(800.));
    let trigger = Bounds::new(point(px(712.), px(95.)), size(px(80.), px(32.)));
    let menu = place(&json!({"width":220}), view, win, Some(trigger), None).unwrap();
    assert_eq!(menu.pos, point(px(586.), px(131.)));
    assert_eq!(menu.width, 220.);
    assert_eq!(menu.height, 315.);
    let cursor = place(
        &json!({"anchorX":4,"anchorY":390,"maxHeight":210}),
        view,
        win,
        None,
        None,
    )
    .unwrap();
    assert_eq!(cursor.pos, point(px(214.), px(436.)));
    assert!(matches!(cursor.corner, Anchor::BottomLeft));
    assert_eq!(cursor.height, 210.);
    assert!(place(&json!({}), view, win, None, None).is_none());
}

use gpui_kit::test::TestWindowExt;
use std::time::Instant;

#[test]
fn short_menus_fit_below_the_anchor_and_cursor_menus_do_not_need_a_visible_trigger() {
    let view = Bounds::new(point(px(20.), px(30.)), size(px(580.), px(450.)));
    let win = size(px(800.), px(600.));
    let mut trigger = Bounds::new(point(px(50.), px(300.)), size(px(30.), px(24.)));
    let menu = place(&json!({}), view, win, Some(trigger), Some(100.)).unwrap();
    assert!(matches!(menu.corner, Anchor::TopLeft));
    assert_eq!(menu.pos.y, px(328.));
    let tall = place(&json!({}), view, win, Some(trigger), Some(300.)).unwrap();
    assert!(matches!(tall.corner, Anchor::BottomLeft));
    assert_eq!(tall.pos.y, px(296.));
    trigger.size.height = px(0.);
    assert!(place(&json!({}), view, win, Some(trigger), None).is_none());
    let at = place(
        &json!({"anchorX":15,"anchorY":20}),
        view,
        win,
        Some(trigger),
        None,
    )
    .unwrap();
    assert_eq!(at.pos, point(px(35.), px(52.)));
}

struct Portal {
    tree: SemanticView,
    geometry: Rc<Geometry>,
    root: FocusHandle,
    outside: FocusHandle,
    dismissals: Rc<Cell<u64>>,
    open: bool,
    dialog: bool,
    handler: std::rc::Weak<()>,
}

impl Render for Portal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = Surface {
            id: "portal",
            scope: "portal",
            mount: &std::rc::Weak::new(),
            tree: &self.tree,
            t: &UiTokens::light_snow(),
            geometry: self.geometry.clone(),
            checkbox_count: Default::default(),
            selectable_count: Default::default(),
            used: Default::default(),
            boxes: Default::default(),
            pointer: Default::default(),
            order: Default::default(),
        };
        let mut root = div().size_full().id("surface").track_focus(&self.root);
        if self.open {
            let count = self.dismissals.clone();
            let guard = Rc::new(());
            self.handler = Rc::downgrade(&guard);
            // Place the source inside a short, centered toolbar. The portal
            // must keep its own width and natural height outside this row.
            let panel = surface.popover(
                div(),
                self.tree.node("menu").unwrap(),
                "test-portal".into(),
                false,
                Rc::new(move |e, _| {
                    let _guard = &guard;
                    assert_eq!(e["type"], "dismiss");
                    count.set(count.get() + 1);
                    Some(count.get())
                }),
                |_, _| {
                    vec![div()
                        .h(px(41.))
                        .debug_selector(|| "menu-content".into())
                        .into_any_element()]
                },
                window,
                cx,
            );
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(69.))
                    .h(px(22.))
                    .child(panel),
            );
        }
        if self.dialog {
            root = root.child(netcatty_ui::overlay::NcDialog::new(
                "host-dialog",
                "Confirmation",
                &UiTokens::light_snow(),
            ));
        }
        surface.order.attach(root, "portal", window, cx).child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size(px(40.))
                .track_focus(&self.outside),
        )
    }
}

#[test]
fn outside_press_escape_and_hidden_anchor_close_once_without_a_worker_reply() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let mut tree = SemanticView::new("portal".into());
    let frame = json!({"kind":"host-ui.v2.update","instanceId":"portal","sequence":1,
        "ops":[{"op":"insert","parentId":"~","index":0,"node":{"id":"menu","kind":"Popover",
        "props":{"open":true,"anchor":"menu-trigger"},"events":["close"]}}]});
    tree.apply(&serde_json::to_vec(&frame).unwrap(), Instant::now(), 0)
        .unwrap();
    let count = Rc::new(Cell::new(0));
    let geometry = Rc::new(Geometry::default());
    geometry
        .bounds
        .set(Bounds::new(point(px(0.), px(0.)), size(px(500.), px(400.))));
    let mut trigger = Bounds::new(point(px(55.), px(120.)), size(px(48.), px(24.)));
    let set_trigger = |bounds| {
        geometry
            .anchors
            .borrow_mut()
            .insert("menu-trigger".to_string(), bounds);
    };
    set_trigger(trigger);
    let (view, ui) = app.add_window_view(|_, cx| Portal {
        tree,
        geometry: geometry.clone(),
        root: cx.focus_handle(),
        outside: cx.focus_handle(),
        dismissals: count.clone(),
        open: true,
        dialog: false,
        handler: Default::default(),
    });
    ui.update(|w, _| w.activate_window());
    let display = |ui: &mut VisualTestContext, open: bool| {
        ui.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.open = open;
                cx.notify();
            })
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    let click = |ui: &mut VisualTestContext, at: Point<Pixels>, button| {
        ui.simulate_mouse_move(at, None, Modifiers::default());
        ui.simulate_mouse_down(at, button, Modifiers::default());
        ui.simulate_mouse_up(at, button, Modifiers::default());
    };
    display(ui, true);
    let first = ui.debug_bounds("plugin-popover").unwrap();
    assert_eq!(
        first.origin,
        point(trigger.left(), trigger.bottom() + px(4.))
    );
    assert_eq!(first.size, size(px(220.), px(43.)));
    assert_eq!(
        ui.debug_bounds("menu-content").unwrap(),
        first.inset(px(1.))
    );
    click(ui, trigger.center(), MouseButton::Left);
    click(ui, first.center(), MouseButton::Left);
    assert_eq!(count.get(), 0);
    trigger.origin.y = px(250.);
    set_trigger(trigger);
    display(ui, true);
    let moved = ui.debug_bounds("plugin-popover").unwrap();
    assert_eq!(moved.top(), trigger.bottom() + px(4.));
    let guard = ui.read(|cx| view.read(cx).handler.clone());
    click(ui, point(px(20.), px(20.)), MouseButton::Left);
    display(ui, true);
    assert!(ui.debug_bounds("plugin-popover").is_none());
    assert_eq!(count.get(), 1);
    assert!(guard.upgrade().is_none());
    ui.update(|w, cx| assert!(view.read(cx).outside.is_focused(w)));
    click(ui, point(px(20.), px(20.)), MouseButton::Right);
    ui.simulate_keystrokes("escape");
    assert_eq!(count.get(), 1);
    display(ui, false);
    display(ui, true);
    assert!(ui.debug_bounds("plugin-popover").is_some());
    ui.update(|w, cx| {
        let focus = view.read(cx).root.clone();
        w.focus(&focus, cx);
    });
    ui.simulate_keystrokes("escape escape");
    display(ui, true);
    assert!(ui.debug_bounds("plugin-popover").is_none());
    assert_eq!(count.get(), 2);
    display(ui, false);
    display(ui, true);
    trigger.size.width = px(0.);
    set_trigger(trigger);
    display(ui, true);
    display(ui, true);
    assert!(ui.debug_bounds("plugin-popover").is_none());
    assert_eq!(count.get(), 3);
    display(ui, false);
    trigger.size.width = px(48.);
    set_trigger(trigger);
    display(ui, true);
    assert!(ui.debug_bounds("plugin-popover").is_some());
    for show in [true, false] {
        ui.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.dialog = show;
                cx.notify();
            })
        });
        display(ui, true);
        display(ui, true);
        ui.update(|w, cx| assert_eq!(netcatty_ui::overlay::has_window_dialog(w, cx), show));
        assert!(ui.debug_bounds("plugin-popover").is_none());
        assert_eq!(count.get(), 4);
    }
    display(ui, false);
    display(ui, true);
    assert!(ui.debug_bounds("plugin-popover").is_some());
    assert_eq!(count.get(), 4);
}
