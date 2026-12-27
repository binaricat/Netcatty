//! Capture the last painted positions only on reorder, including partially
//! completed transitions. Virtualized cards without a previous frame stay put.
use gpui_kit::*;
use std::{cell::RefCell, collections::HashMap, hash::Hash, rc::Rc, time::Instant};

#[derive(Debug, Clone)]
pub(super) struct GridMotion<K>(Rc<RefCell<State<K>>>);

#[derive(Debug)]
struct State<K> {
    visible: HashMap<K, Point<Pixels>>,
    previous: HashMap<K, Point<Pixels>>,
    deltas: HashMap<K, Point<Pixels>>,
    started: Option<Instant>,
}

impl<K> Default for GridMotion<K> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(State {
            visible: HashMap::new(),
            previous: HashMap::new(),
            deltas: HashMap::new(),
            started: None,
        })))
    }
}

impl<K: Clone + Eq + Hash + 'static> GridMotion<K> {
    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn painted(&self, key: &K) -> Point<Pixels> {
        self.0.borrow().visible[key]
    }

    pub(super) fn prepare(&self, cx: &App) {
        let mut state = self.0.borrow_mut();
        if !cx.reduce_motion() {
            state.deltas.clear();
            state.previous = std::mem::take(&mut state.visible);
            state.started = Some(cx.background_executor().now());
        }
    }
    pub(super) fn frame(&self, grid: bool, cx: &App) {
        let mut state = self.0.borrow_mut();
        state.visible.clear();
        if !grid
            || cx.reduce_motion()
            || state.started.is_some_and(|t| {
                cx.background_executor().now().duration_since(t).as_millis() >= 180
            })
        {
            state.previous.clear();
            state.deltas.clear();
            state.started = None;
        }
    }
    pub(super) fn slide(&self, entry: K, el: impl IntoElement) -> AnyElement {
        Slide {
            motion: self.clone(),
            entry,
            child: el.into_any_element(),
        }
        .into_any_element()
    }
}

// Match CSS cubic-bezier(0.2, 0, 0, 1) by inverting its time coordinate.
pub(super) fn remaining(time: f32) -> f32 {
    if time <= 0. {
        return 1.;
    }
    if time >= 1. {
        return 0.;
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let t = (lo + hi) * 0.5;
        if 0.6 * t * (1. - t) * (1. - t) + t * t * t < time {
            lo = t;
        } else {
            hi = t;
        }
    }
    1. - lo * lo * (3. - 2. * lo)
}

struct Slide<K> {
    motion: GridMotion<K>,
    entry: K,
    child: AnyElement,
}

impl<K: Clone + Eq + Hash + 'static> Element for Slide<K> {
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
        (self.child.request_layout(w, cx), ())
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
        let mut state = self.motion.0.borrow_mut();
        let mut offset = Point::default();
        // Freeze the translation on the first layout after a reorder. Scrolling
        // during a slide must move every card by the full scroll distance.
        if let Some(previous) = state.previous.remove(&self.entry) {
            let delta = previous - bounds.origin;
            if delta.x.abs() >= px(1.) || delta.y.abs() >= px(1.) {
                state.deltas.insert(self.entry.clone(), delta);
            }
        }
        if let (Some(start), Some(delta)) = (state.started, state.deltas.get(&self.entry).copied())
        {
            let time = cx
                .background_executor()
                .now()
                .duration_since(start)
                .as_secs_f32()
                / 0.18;
            if time < 1. {
                offset = delta * remaining(time);
                w.request_animation_frame();
            }
        }
        state
            .visible
            .insert(self.entry.clone(), bounds.origin + offset);
        drop(state);
        w.with_element_offset(offset, |w| self.child.prepaint(w, cx));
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
        self.child.paint(w, cx);
    }
}

#[::core::prelude::v1::test]
fn motion_matches_css_time_curve() {
    assert_eq!(remaining(0.), 1.);
    assert!((remaining(0.2) - 0.5).abs() < 0.001);
    assert!(remaining(0.5) < 0.15);
    assert_eq!(remaining(1.), 0.);
}
