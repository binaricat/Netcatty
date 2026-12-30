//! Positioned plain buttons can overlap. A transparent corner must not hide
//! the control underneath. Keep ordinary buttons and expanded hit targets
//! on their existing rectangular path.
use super::*;

#[derive(Clone)]
pub(in super::super) struct Rounded {
    radius: Pixels,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

pub(in super::super) fn radius(node: &Node) -> Option<Pixels> {
    let p = node.props.as_ref();
    let l = &p["layout"];
    if node.kind != "Button"
        || p["variant"] != "plain"
        || l["occlude"] != true
        || l["absolute"] != true
        || hit_slop(node) != Point::default()
    {
        return None;
    }
    let r = number(l, "radiusPx", 0.);
    (r > 0.).then(|| px(r))
}

pub(super) fn contains(bounds: Bounds<Pixels>, radius: Pixels, point: Point<Pixels>) -> bool {
    if !bounds.contains(&point) {
        return false;
    }
    let r = radius
        .min(bounds.size.width / 2.)
        .min(bounds.size.height / 2.);
    let offset = point - bounds.center();
    let dx = (offset.x.abs() - bounds.size.width / 2. + r).max(px(0.));
    let dy = (offset.y.abs() - bounds.size.height / 2. + r).max(px(0.));
    dx.as_f32().hypot(dy.as_f32()) <= r.as_f32()
}

impl Rounded {
    pub(in super::super) fn new(node: &Node) -> Option<Self> {
        radius(node).map(|radius| Self {
            radius,
            bounds: Default::default(),
        })
    }
    pub(in super::super) fn hit(&self, point: Point<Pixels>) -> bool {
        contains(self.bounds.get(), self.radius, point)
    }
    pub(in super::super) fn shield(&self, bounds: Bounds<Pixels>, w: &mut Window) {
        self.bounds.set(bounds);
        // GPUI's opaque hit regions are rectangles. Inscribe a bounded set
        // of overlapping rectangles in the rounded face, before its own
        // listeners. Never mask through a transparent corner.
        let r = self
            .radius
            .min(bounds.size.width / 2.)
            .min(bounds.size.height / 2.)
            .as_f32();
        if r <= 0. {
            return;
        }
        let n = (r.ceil() as usize).clamp(2, 16);
        for i in 0..=n {
            let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_2 / n as f32).sin_cos();
            let x = px(r * (1. - s));
            let y = px(r * (1. - c));
            let rect = Bounds::new(
                bounds.origin + point(x, y),
                size(bounds.size.width - x * 2., bounds.size.height - y * 2.),
            );
            if rect.size.width > px(0.) && rect.size.height > px(0.) {
                w.insert_hitbox(rect, HitboxBehavior::BlockMouse);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{prelude::v1::test, time::Instant};

    #[test]
    fn a_pill_keeps_the_straight_edges_and_excludes_all_four_transparent_corners() {
        // Include a fractional translated origin and an excessive radius.
        let origin = point(px(38.25), px(60.5));
        let bounds = Bounds::new(origin, size(px(80.), px(30.)));
        let inside = |x, y| contains(bounds, px(999.), origin + point(px(x), px(y)));
        for (x, y) in [
            (2., 2.),
            (78., 2.),
            (2., 28.),
            (78., 28.),
            (-1., 15.),
            (40., 31.),
        ] {
            assert!(!inside(x, y));
        }
        for (x, y) in [
            (1., 15.),
            (79., 15.),
            (40., 1.),
            (40., 29.),
            (7., 7.),
            (73., 23.),
        ] {
            assert!(inside(x, y));
        }
    }

    #[test]
    fn transparent_corners_are_opted_in_only_by_explicit_positioned_occluders() {
        let face = |patch: Value| {
            let mut layout =
                json!({"width":40,"height":40,"radiusPx":20,"occlude":true,"absolute":true});
            layout
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            let mut tree = SemanticView::new("corner".into());
            let frame = json!({"kind":"host-ui.v2.update","instanceId":"corner","sequence":1,
                "ops":[{"op":"insert","parentId":"~","index":0,"node":{
                    "id":"face","kind":"Button","props":{"variant":"plain","layout":layout},
                    "events":["click"]}}]});
            tree.apply(&serde_json::to_vec(&frame).unwrap(), Instant::now(), 0)
                .unwrap();
            radius(tree.node("face").unwrap())
        };
        assert_eq!(face(json!({})), Some(px(20.)));
        for patch in [
            json!({"absolute":false}),
            json!({"occlude":false}),
            json!({"radiusPx":0}),
            json!({"hitSlopX":4}),
            json!({"hitSlopY":2}),
        ] {
            assert_eq!(face(patch), None);
        }
    }
}
