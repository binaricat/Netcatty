//! Relative translation is a post-layout operation. The child keeps its own
//! layout slot and receives the same offset for paint, measurement and input.
use super::*;

pub(super) fn translate(
    el: AnyElement,
    tx: f32,
    ty: f32,
    after: Option<reveal::AfterLayout>,
) -> AnyElement {
    if (after.is_none() && tx == 0. && ty == 0.) || !tx.is_finite() || !ty.is_finite() {
        return el;
    }
    Translated {
        el,
        tx,
        ty,
        after,
        shield: None,
        offset: Point::default(),
    }
    .into_any_element()
}

pub(super) fn offset(el: AnyElement, offset: Point<Pixels>) -> AnyElement {
    Translated {
        el,
        tx: 0.,
        ty: 0.,
        after: None,
        shield: None,
        offset,
    }
    .into_any_element()
}

pub(super) fn shield(el: AnyElement, shape: pointer::Rounded) -> AnyElement {
    Translated {
        el,
        tx: 0.,
        ty: 0.,
        after: None,
        shield: Some(shape),
        offset: Point::default(),
    }
    .into_any_element()
}

struct Translated {
    shield: Option<pointer::Rounded>,
    offset: Point<Pixels>,
    el: AnyElement,
    tx: f32,
    ty: f32,
    after: Option<reveal::AfterLayout>,
}

impl Element for Translated {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.el.request_layout(w, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let delta = self.offset + point(bounds.size.width * self.tx, bounds.size.height * self.ty);
        if let Some(shape) = &self.shield {
            shape.shield(bounds, w);
        }
        w.with_element_offset(delta, |w| self.el.prepaint(w, cx));
        if let Some(after) = self.after.take() {
            after(Bounds::new(bounds.origin + delta, bounds.size), w);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.el.paint(w, cx);
    }
}

struct Polygon {
    points: Vec<Point<Pixels>>,
    color: Rgba,
}

impl Polygon {
    fn parse(value: &Value) -> Option<Self> {
        let coords = value["points"].as_array()?;
        if !(6..=16).contains(&coords.len()) || coords.len() % 2 != 0 {
            return None;
        }
        let color = rgba(u32::try_from(value["colorRgba"].as_u64()?).ok()?);
        let coord = |v: &Value| {
            let n = v.as_f64()?;
            (n.abs() <= 65536.).then(|| px(n as f32))
        };
        let mut points = Vec::with_capacity(coords.len() / 2);
        for pair in coords.chunks_exact(2) {
            points.push(point(coord(&pair[0])?, coord(&pair[1])?));
        }
        Some(Self { points, color })
    }

    fn path(&self, origin: Point<Pixels>, clip: Bounds<Pixels>) -> Option<gpui_kit::Path> {
        let first = origin + self.points[0];
        let mut min = first;
        let mut max = first;
        for p in &self.points[1..] {
            let point = origin + *p;
            min = min.min(&point);
            max = max.max(&point);
        }
        if !Bounds::from_corners(min, max).intersects(&clip) {
            return None;
        }
        let mut path = PathBuilder::fill();
        path.move_to(first);
        for p in &self.points[1..] {
            path.line_to(origin + *p);
        }
        path.close();
        path.build().ok()
    }
}

// Validated strokes carry no handlers and never take part in flex sizing.
fn paint_outlines(el: Div, layout: &Value) -> Div {
    let Some(strokes) = layout["outlines"].as_array() else {
        return el;
    };
    let rings: Vec<_> = strokes
        .iter()
        .take(2)
        .filter_map(|stroke| {
            let width = px(stroke["width"].as_f64()? as f32);
            let extent = width + px(stroke["offset"].as_f64()? as f32);
            let radius = px(stroke["radiusPx"].as_f64()? as f32);
            let color = rgba(u32::try_from(stroke["colorRgba"].as_u64()?).ok()?);
            Some((extent, width, radius, color))
        })
        .collect();
    el.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                for &(extent, width, radius, color) in &rings {
                    let rect = bounds.dilate(extent);
                    let half = rect.size.width.min(rect.size.height) * 0.5;
                    if half > px(0.) && rect.intersects(&w.content_mask().bounds) {
                        w.paint_quad(
                            gpui_kit::outline(rect, color, gpui_kit::BorderStyle::Solid)
                                .border_widths(width.min(half))
                                .corner_radii(radius.min(half)),
                        );
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}

pub(super) fn paint(el: Div, layout: &Value) -> Div {
    let el = paint_outlines(super::drawing::paint(el, layout), layout);
    let Some(shape) = Polygon::parse(&layout["polygon"]) else {
        return el;
    };
    // A rotated shape can extend beyond the element itself. Respect ancestor
    // clipping and GPUI's display scale without adding an extra hitbox.
    el.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                if let Some(path) = shape.path(bounds.origin, w.content_mask().bounds) {
                    w.paint_path(path, shape.color);
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::prelude::v1::test;

    struct Probe(Rc<Cell<usize>>);

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.0.clone();
            let shape = json!({"polygon":{"points":[-10,0,8,15,12,0],"colorRgba":0xabcdef80u32}});
            let el = paint(div().w(px(80.)).h(px(40.)), &shape)
                .id("translated")
                .debug_selector(|| "translated".into())
                .bg(rgb(0x3178ad))
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                .child(div().size(px(8.)).debug_selector(|| "inner".into()));
            div()
                .flex()
                .flex_row()
                .pl(px(100.))
                .pt(px(60.))
                .child(translate(el.into_any_element(), -0.5, -0.5, None))
                .child(div().size(px(10.)).debug_selector(|| "next".into()))
        }
    }

    #[test]
    fn translated_subtree_paints_and_clicks_together_without_reflow() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let clicks = Rc::new(Cell::new(0));
        let (_, ui) = app.add_window_view(|_, _| Probe(clicks.clone()));
        ui.update(|w, cx| w.render_frame(cx));
        let rect = ui.debug_bounds("translated").unwrap();
        assert_eq!(
            rect,
            Bounds::new(point(px(60.), px(40.)), size(px(80.), px(40.)))
        );
        assert_eq!(ui.debug_bounds("inner").unwrap().origin, rect.origin);
        assert_eq!(ui.debug_bounds("next").unwrap().left(), px(180.));
        ui.update(|w, _| {
            assert!(w
                .painted_quads()
                .iter()
                .any(|q| q.bounds == rect.scale(w.scale_factor())))
        });
        ui.simulate_click(point(px(70.), px(50.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
        ui.simulate_click(point(px(160.), px(90.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
    }

    #[test]
    fn diagonal_strip_and_triangle_keep_subpixels_and_clip_to_ancestors() {
        let origin = point(px(40.), px(20.));
        let clip = Bounds::new(point(px(35.), px(10.)), size(px(80.), px(60.)));
        for (points, corners) in [
            (
                json!([0, 0, 60, 80, 59.2, 80.6, -0.8, 0.6]),
                [39.2, 20., 100., 100.6],
            ),
            (json!([-15, 10, 7.5, -6, 7.5, 20]), [25., 14., 47.5, 40.]),
        ] {
            let shape =
                Polygon::parse(&json!({"points":points,"colorRgba":0x4488cc80u32})).unwrap();
            assert!(shape.path(point(px(700.), px(900.)), clip).is_none());
            let path = shape.path(origin, clip).unwrap();
            let painted =
                PaintedPath::new(path, 2., ContentMask { bounds: clip }, shape.color.into());
            let mut paints = Vec::new();
            painted.append_to(&mut paints, &mut Vec::new(), &mut Vec::new());
            assert!(painted.tile_count() > 0);
            let p = paints[0];
            assert_eq!(p.content_mask.bounds, clip.scale(2.));
            assert_eq!(p.color.as_solid(), Some(Hsla::from(shape.color)));
            for (actual, expected) in [
                p.bounds.left(),
                p.bounds.top(),
                p.bounds.right(),
                p.bounds.bottom(),
            ]
            .into_iter()
            .zip(corners)
            {
                assert!(
                    (actual.0 - expected * 2.).abs() < 0.001,
                    "{actual:?} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn malformed_or_excessive_polygons_are_not_painted() {
        for points in [
            json!([0, 1, 2, 3]),
            json!([0, 1, 2, 3, 4, 5, 6]),
            json!([0, 1, null, 3, 4, 5]),
            json!([0, 1, 2, 3, 4, 65537]),
            json!(vec![0; 18]),
        ] {
            assert!(Polygon::parse(&json!({"points":points,"colorRgba":0})).is_none());
        }
        assert!(
            Polygon::parse(&json!({"points":[0,1,2,3,4,5],"colorRgba":4294967296u64})).is_none()
        );
    }
}
