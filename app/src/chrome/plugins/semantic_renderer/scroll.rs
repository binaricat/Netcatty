//! Scrollbar space belongs to the pane. A plugin sees only its own final offset.
use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode};

// Match the scrollbar's hit target to the space reserved for it. Only the
// painted thumb is inset. Narrow tracks must still have a visible thumb.
fn thumb_geometry(p: &Value, width: f32) -> (Pixels, Pixels, Pixels) {
    let inset = number(p, "scrollbarThumbInset", 1.).clamp(0., (width - 1.).max(0.) / 2.);
    let size = width - 2. * inset;
    let radius = number(p, "scrollbarThumbRadius", size / 2.).clamp(0., size / 2.);
    (px(size), px(inset), px(radius))
}

// ScrollHandle reports the inner clip, excluding the reserved strips.
// Both the track bounds and the content size must include the same strips
// so dragging to the end still reaches the last pixel of the content.
#[derive(Clone)]
struct GutterHandle {
    inner: ScrollHandle,
    reserved: Size<Pixels>,
}

impl ScrollbarHandle for GutterHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        let mut bounds = self.inner.bounds();
        bounds.size = bounds.size + self.reserved;
        bounds
    }

    fn content_size(&self) -> Size<Pixels> {
        self.inner.content_size() + self.reserved
    }

    fn offset(&self) -> Point<Pixels> {
        self.inner.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.inner.set_offset(offset);
    }
}

#[derive(Default)]
struct ScrollState {
    handle: ScrollHandle,
    last: Cell<Point<Pixels>>,
    wheel_origin: Cell<Point<Pixels>>,
    applied_request: Cell<u64>,
    gutters: Cell<(bool, bool)>,
}

pub(super) fn area(
    el: Div,
    key: SharedString,
    p: &Value,
    send: Option<SendEvent>,
    wheel: Option<(Rc<Geometry>, SendEvent)>,
    children: Vec<AnyElement>,
    destination: Option<reveal::Target>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let width = number(p, "scrollbarWidth", 0.);
    let axis = string(p, "axis");
    let mut area = div()
        .id("viewport")
        .debug_selector(|| "plugin-scroll".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .children(children);
    let state = window.use_keyed_state(SharedString::from(format!("{key}:scroll")), cx, |_, _| {
        ScrollState::default()
    });
    let owner = state.downgrade();
    let x = axis == "x" || axis == "both";
    let y = axis != "x";
    let requested = p["scrollTo"]["request"].as_u64().map(|id| {
        let left = px(number(&p["scrollTo"], "left", 0.));
        let top = px(number(&p["scrollTo"], "top", 0.));
        (id, left, top)
    });
    window.defer(cx, move |window, cx| {
        let Some(handle) = owner.upgrade() else {
            return;
        };
        let state = handle.read(cx);
        let limit = state.handle.max_offset();
        if width > 0. {
            let gutters = (x && limit.x > px(0.), y && limit.y > px(0.));
            if state.gutters.replace(gutters) != gutters {
                window.refresh();
                // Apply against the final viewport, including both gutters.
                if requested.is_some() {
                    return;
                }
            }
        }
        if let Some((id, left, top)) = requested {
            if state.applied_request.replace(id) != id {
                let target = point(
                    if x { -left.min(limit.x) } else { px(0.) },
                    if y { -top.min(limit.y) } else { px(0.) },
                );
                if state.handle.offset() != target {
                    state.handle.set_offset(target);
                    window.refresh();
                }
            }
        }
        let offset = state.handle.offset();
        state.wheel_origin.set(offset);
        let changed = state.last.replace(offset) != offset;
        if let Some(send) = send.filter(|_| changed) {
            send(
                json!({
                    "type": "scroll",
                    "scrollLeft": -offset.x.as_f32(),
                    "scrollTop": -offset.y.as_f32()
                }),
                cx,
            );
        }
    });
    // The native viewport applies the wheel first. Hand it to the parent
    // only at a boundary, where neither axis could consume any movement.
    // Clamp before the next event, which can arrive before another layout.
    let owner = state.downgrade();
    let mut outer = el.on_scroll(move |event, _, cx| {
        let Some(owner) = owner.upgrade() else { return };
        let state = owner.read(cx);
        let raw = state.handle.offset();
        let limit = state.handle.max_offset();
        // GPUI remaps perpendicular input on single-axis viewports. Ignore
        // that fallback without locking mixed trackpad gestures to one axis.
        let delta = event.delta.pixel_delta(px(1.));
        let offset = if (!x && delta.y == px(0.)) || (!y && delta.x == px(0.)) {
            state.wheel_origin.get()
        } else {
            point(raw.x.clamp(-limit.x, px(0.)), raw.y.clamp(-limit.y, px(0.)))
        };
        if raw != offset {
            state.handle.set_offset(offset);
        }
        if state.wheel_origin.replace(offset) != offset {
            cx.stop_propagation();
        }
    });
    // Bubble listeners run in reverse order. Deliver an explicit wheel
    // subscription on this same element before stopping ancestor scrolling.
    if let Some((geometry, send)) = wheel {
        outer = measurement::wheel(outer, geometry, send);
    }
    // The surrounding box already carries the author's minimum (including
    // percentages). Only default to zero for an unconstrained scroller.
    let mut outer = outer
        .id(key)
        .flex()
        .flex_col()
        .when(p["layout"]["minHeight"].is_null(), |d| d.min_h_0());
    if accessibility::named(&p["layout"]) {
        outer = accessibility::describe(outer, &p["layout"], Role::Group);
    }
    let state = state.read(cx);
    let (horizontal, vertical) = state.gutters.get();
    area = area
        .track_scroll(&state.handle)
        .when(vertical, |d| d.mr(px(width)))
        .when(horizontal, |d| d.mb(px(width)));
    area = match axis {
        "x" => area.overflow_x_scroll(),
        "both" => {
            // The smaller component still matters at the other axis's edge.
            area.style().allow_concurrent_scroll = Some(true);
            area.overflow_scroll()
        }
        _ => area.overflow_y_scroll(),
    };
    let outer = outer
        .child(area)
        .when(width > 0. && (horizontal || vertical), |d| {
            let color = |key: &str| p[key].as_u64().map(|v| Hsla::from(rgba(v as u32)));
            let track = color("scrollbarTrackRgba").unwrap_or_else(Hsla::transparent_black);
            let thumb = color("scrollbarThumbRgba");
            let hover = color("scrollbarThumbHoverRgba").or(thumb);
            // Single-axis views and older packages supply a shared length.
            // A two-axis view can constrain either handle independently.
            let minimum = |key: &str| {
                p[key]
                    .as_f64()
                    .or_else(|| p["scrollbarThumbMinLength"].as_f64())
                    .map(|n| px(n as f32))
            };
            let (size, inset, radius) = thumb_geometry(p, width);
            // Each thumb uses the unobscured length of its own axis.
            // Extend the handle only across its track. The shared corner
            // belongs to neither scrollbar and must not jump the content.
            let handle = |reserved| GutterHandle {
                inner: state.handle.clone(),
                reserved,
            };
            let style = |bar: Scrollbar, min: Option<Pixels>| {
                bar
                    // An explicit resting thumb color describes a visible
                    // track even before hover. Unstyled bars follow the app.
                    .mode(if thumb.is_some() {
                        ScrollbarMode::Always
                    } else {
                        ScrollbarMode::Hover
                    })
                    .styles(move |styles| {
                        styles
                            .track(|s| {
                                s.width(px(width))
                                    .bg(track)
                                    .border_color(Hsla::transparent_black())
                            })
                            .thumb(|s| {
                                s.width(size)
                                    .inset(inset)
                                    .radius(radius)
                                    .when_some(min, |s, min| s.min_length(min))
                                    .when_some(thumb, |s, ink| s.bg(ink))
                            })
                            .thumb_hover(|s| s.when_some(hover, |s, ink| s.bg(ink)))
                            .thumb_active(|s| s.when_some(hover, |s, ink| s.bg(ink)))
                    })
            };
            let mut pane = d;
            if vertical {
                let v = handle(gpui_kit::size(px(width), px(0.)));
                pane = pane.child(style(
                    Scrollbar::vertical(&v),
                    minimum("scrollbarThumbMinHeight"),
                ));
            }
            if horizontal {
                let h = handle(gpui_kit::size(px(0.), px(width)));
                pane = pane.child(style(
                    Scrollbar::horizontal(&h),
                    minimum("scrollbarThumbMinWidth"),
                ));
            }
            if horizontal && vertical {
                let corner = color("scrollbarCornerRgba").unwrap_or(track);
                pane = pane.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .size(px(width))
                        .bg(corner),
                );
            }
            pane
        });
    let after = destination.map(|target| reveal::viewport(target, state.handle.clone(), x, y));
    geometry::translate(accessibility::finish(outer), 0., 0., after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::prelude::v1::test;

    #[test]
    fn scrollbar_paint_stays_inside_the_gutter() {
        let shape = json!({"scrollbarThumbInset":1, "scrollbarThumbRadius":24});
        assert_eq!(thumb_geometry(&shape, 6.), (px(4.), px(1.), px(2.)));
        let square = json!({"scrollbarThumbInset":0, "scrollbarThumbRadius":0});
        assert_eq!(thumb_geometry(&square, 8.), (px(8.), px(0.), px(0.)));
        let narrow = json!({"scrollbarThumbInset":12});
        assert_eq!(thumb_geometry(&narrow, 4.), (px(1.), px(1.5), px(0.5)));
    }

    struct Pane(bool);

    impl Render for Pane {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let item = div()
                .w_full()
                .h(px(if self.0 { 300. } else { 96. }))
                .flex_shrink_0()
                .debug_selector(|| "item".into())
                .into_any_element();
            div().size_full().child(area(
                div().relative().w(px(200.)).h(px(100.)),
                "list".into(),
                &json!({"axis":"both", "scrollbarWidth":6, "scrollbarThumbMinLength":28,
                         "scrollbarTrackRgba":0, "scrollbarThumbRgba":0x55555540u32,
                         "scrollbarThumbHoverRgba":0x55555580u32}),
                None,
                None,
                vec![item],
                None,
                w,
                cx,
            ))
        }
    }

    struct Toolbar;

    impl Render for Toolbar {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut strip = |id: &'static str, min: Value| {
                let props = json!({"axis":"x","layout":{"minHeight":min}});
                let el = div().min_h_0().debug_selector(move || id.into());
                area(
                    layout::layout(el, &props, &UiTokens::light_snow()),
                    SharedString::from(id),
                    &props,
                    None,
                    None,
                    vec![div()
                        .w(px(360.))
                        .h(px(28.))
                        .flex_shrink_0()
                        .into_any_element()],
                    None,
                    w,
                    cx,
                )
            };
            div()
                .flex()
                .flex_col()
                .w(px(200.))
                .h(px(120.))
                .child(strip("toolbar", json!(42)))
                .child(strip("ruler", json!("40%")))
        }
    }

    #[test]
    fn horizontal_scroller_preserves_pixel_and_relative_minimum_heights() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (_page, ui) = app.add_window_view(|_, _| Toolbar);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("toolbar").unwrap().size.height, px(42.));
        assert_eq!(ui.debug_bounds("ruler").unwrap().size.height, px(48.));
    }

    struct WidePane(bool);
    impl Render for WidePane {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let row = div()
                .w(px(500.))
                .h(px(if self.0 { 300. } else { 50. }))
                .flex_shrink_0()
                .debug_selector(|| "wide-row".into())
                .into_any_element();
            div().size_full().child(area(
                div().relative().w(px(200.)).h(px(100.)),
                "wide".into(),
                &json!({"axis":"both", "scrollbarWidth":15,
                        "scrollbarThumbMinWidth":if self.0 { 110 } else { 0 }, "scrollbarThumbMinHeight":44,
                        "scrollbarCornerRgba":0xffaa11ffu32,
                        "scrollbarThumbRgba":0x555555ffu32}),
                None,
                None,
                vec![row],
                None,
                w,
                cx,
            ))
        }
    }

    #[test]
    fn horizontal_track_includes_the_corner_when_vertical_bar_is_absent() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (_page, ui) = app.add_window_view(|_, _| WidePane(false));
        for _ in 0..4 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        let clip = ui.debug_bounds("plugin-scroll").unwrap();
        assert_eq!(clip.size, gpui_kit::size(px(200.), px(85.)));
        let end = point(clip.right() - px(2.), clip.bottom() + px(7.));
        let m = Modifiers::default();
        // A 200px viewport over a 500px row gives an 80px thumb. A
        // spurious 15px corner would shorten that to 74px, so clicking
        // here would jump the track rather than grabbing the thumb.
        let grab = point(clip.left() + px(77.), end.y);
        ui.simulate_mouse_move(grab, None, m);
        ui.simulate_mouse_down(grab, MouseButton::Left, m);
        ui.simulate_mouse_up(grab, MouseButton::Left, m);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("wide-row").unwrap().left(), clip.left());
        ui.simulate_mouse_move(end, None, m);
        ui.simulate_mouse_down(end, MouseButton::Left, m);
        ui.simulate_mouse_up(end, MouseButton::Left, m);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("wide-row").unwrap().right(), clip.right());
    }

    #[test]
    fn two_scroll_tracks_end_before_the_inactive_corner() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (_page, ui) = app.add_window_view(|_, _| WidePane(true));
        let settle = |ui: &mut VisualTestContext| {
            for _ in 0..4 {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            }
        };
        settle(ui);
        let clip = ui.debug_bounds("plugin-scroll").unwrap();
        assert_eq!(clip.size, gpui_kit::size(px(185.), px(85.)));
        let corner = point(clip.right() + px(7.), clip.bottom() + px(7.));
        let click = |ui: &mut VisualTestContext, pos| {
            let m = Modifiers::default();
            ui.simulate_mouse_move(pos, None, m);
            ui.simulate_mouse_down(pos, MouseButton::Left, m);
            ui.simulate_mouse_up(pos, MouseButton::Left, m);
            settle(ui);
            ui.debug_bounds("wide-row").unwrap()
        };
        // With no minimum the two handles are ~68 and ~24 pixels.
        // Clicking inside the extended portion should grab, not jump.
        assert_eq!(
            click(ui, point(clip.left() + px(98.), corner.y)).origin,
            clip.origin
        );
        assert_eq!(
            click(ui, point(corner.x, clip.top() + px(38.))).origin,
            clip.origin
        );
        assert_eq!(click(ui, corner).origin, clip.origin);
        let vertical = click(ui, point(corner.x, clip.bottom() - px(1.)));
        assert_eq!(vertical.left(), clip.left());
        assert_eq!(vertical.bottom(), clip.bottom());
        let both = click(ui, point(clip.right() - px(1.), corner.y));
        assert_eq!(both.right(), clip.right());
        assert_eq!(both.bottom(), clip.bottom());
    }

    #[test]
    fn dragging_in_the_reserved_strip_reaches_the_last_row() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (_page, ui) = app.add_window_view(|_, _| Pane(true));
        let settle = |ui: &mut VisualTestContext| {
            for _ in 0..4 {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            }
        };
        settle(ui);
        let clip = ui.debug_bounds("plugin-scroll").unwrap();
        let x = clip.right() + px(3.);
        let start = point(x, clip.top() + px(10.));
        let end = point(x, clip.bottom() - px(1.));
        let m = Modifiers::default();
        ui.simulate_mouse_move(start, None, m);
        ui.simulate_mouse_down(start, MouseButton::Left, m);
        ui.simulate_mouse_move(end, MouseButton::Left, m);
        ui.simulate_mouse_up(end, MouseButton::Left, m);
        settle(ui);
        assert_eq!(ui.debug_bounds("item").unwrap().bottom(), clip.bottom());
    }

    #[test]
    fn plugin_scrollbar_gutter_only_occupies_space_during_overflow() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (page, ui) = app.add_window_view(|_, _| Pane(false));
        for overflow in [false, true, false, true, false] {
            ui.update(|_, cx| {
                page.update(cx, |p, cx| {
                    p.0 = overflow;
                    cx.notify();
                })
            });
            for _ in 0..4 {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            }
            let item = ui.debug_bounds("item").unwrap();
            assert_eq!(item.size.width, px(if overflow { 194. } else { 200. }));
            assert_eq!(
                ui.debug_bounds("plugin-scroll").unwrap().size.height,
                px(100.)
            );
        }
    }
}

#[cfg(test)]
mod wheel_tests;
