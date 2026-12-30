use super::*;
use gpui_kit::test::TestWindowExt;
use std::prelude::v1::test;

struct Nested(Option<SendEvent>);

impl Render for Nested {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = div()
            .w(px(360.))
            .h(px(270.))
            .flex_shrink_0()
            .debug_selector(|| "sheet".into())
            .into_any_element();
        let inner = area(
            div()
                .relative()
                .w(px(120.))
                .h(px(90.))
                .flex_shrink_0()
                .debug_selector(|| "inner".into()),
            "inner".into(),
            &json!({"axis":"both"}),
            None,
            self.0
                .clone()
                .map(|send| (Rc::new(Geometry::default()), send)),
            vec![item],
            None,
            w,
            cx,
        );
        let spacer = div().h(px(300.)).flex_shrink_0().into_any_element();
        div().size_full().child(area(
            div().relative().w(px(160.)).h(px(110.)),
            "outer".into(),
            &json!({"axis":"y"}),
            None,
            None,
            vec![inner, spacer],
            None,
            w,
            cx,
        ))
    }
}

#[test]
fn only_chain_to_parent_when_neither_inner_axis_can_move() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (_page, ui) = app.add_window_view(|_, _| Nested(None));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    for (dx, dy, x, y, parent_y) in [
        (0., -30., 0., 30., 0.),
        (-240., 0., 240., 30., 0.),
        (-200., -60., 240., 90., 0.),
        (-200., -160., 240., 180., 0.),
        (-60., -10., 240., 180., 10.),
        (-30., -20., 240., 180., 30.),
        (-30., 0., 240., 180., 30.),
        (200., 30., 40., 150., 30.),
    ] {
        ui.simulate_event(ScrollEvent {
            position: point(px(40.), px(30.)),
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let inner = ui.debug_bounds("inner").unwrap();
        let sheet = ui.debug_bounds("sheet").unwrap();
        assert_eq!(inner.top(), px(-parent_y), "outer after ({dx},{dy})");
        assert_eq!(
            inner.origin - sheet.origin,
            point(px(x), px(y)),
            "inner after ({dx},{dy})"
        );
    }
}

#[test]
fn scroll_area_still_delivers_explicit_wheel_once() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    let (_page, ui) = app.add_window_view(|_, _| {
        Nested(Some(Rc::new(move |event, _| {
            observed.borrow_mut().push(event);
            Some(1)
        })))
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_event(ScrollEvent {
        position: point(px(40.), px(30.)),
        delta: ScrollDelta::Pixels(point(px(-80.), px(-30.))),
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let events = events.borrow();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "wheel");
    assert_eq!(events[0]["deltaX"], 80.);
    assert_eq!(events[0]["deltaY"], 30.);
    assert_eq!(ui.debug_bounds("inner").unwrap().top(), px(0.));
    assert_eq!(
        ui.debug_bounds("sheet").unwrap().origin,
        point(px(-80.), px(-30.))
    );
}
