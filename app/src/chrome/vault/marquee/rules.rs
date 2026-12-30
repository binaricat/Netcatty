//! Vault marquee rules in content coordinates, independent of the viewport.
use std::collections::HashSet;

pub fn exceeds_threshold(dx: f32, dy: f32) -> bool {
    dx.abs() >= 4.0 || dy.abs() >= 4.0
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn intersects(self, other: Self) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

pub fn selection(
    baseline: &HashSet<String>,
    hits: HashSet<String>,
    shift: bool,
    toggle: bool,
) -> HashSet<String> {
    if toggle {
        baseline.symmetric_difference(&hits).cloned().collect()
    } else if shift {
        baseline.union(&hits).cloned().collect()
    } else {
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_uses_either_axis_in_both_directions() {
        assert!(!exceeds_threshold(3.99, -3.99));
        for delta in [-4.0, 4.0] {
            assert!(exceeds_threshold(delta, 0.0));
            assert!(exceeds_threshold(0.0, delta));
        }
    }

    #[test]
    fn partial_overlap_hits_but_touching_edges_do_not() {
        let rect = |left, top, right, bottom| Rect {
            left,
            top,
            right,
            bottom,
        };
        let area = rect(0., 0., 40., 30.);
        assert!(area.intersects(rect(10., 5., 20., 15.)));
        assert!(area.intersects(rect(39.5, 29., 50., 60.)));
        // A horizontal drag through a card still selects it.
        assert!(area.intersects(rect(-2., 10., 20., 10.)));
        for edge in [
            rect(-10., 1., 0., 2.),
            rect(40., 1., 50., 2.),
            rect(1., -10., 2., 0.),
            rect(1., 30., 2., 40.),
        ] {
            assert!(!area.intersects(edge));
        }
    }

    #[test]
    fn toggle_overrides_shift_and_always_uses_drag_start() {
        let ids = |s: &str| {
            s.split_whitespace()
                .map(str::to_owned)
                .collect::<HashSet<_>>()
        };
        let baseline = ids("a b");
        assert_eq!(selection(&baseline, ids("b c"), false, false), ids("b c"));
        assert_eq!(selection(&baseline, ids("b c"), true, false), ids("a b c"));
        for shift in [false, true] {
            assert_eq!(selection(&baseline, ids("b c"), shift, true), ids("a c"));
        }
        assert_eq!(selection(&baseline, ids(""), false, true), ids("a b"));
        assert!(selection(&baseline, ids(""), false, false).is_empty());
    }
}
