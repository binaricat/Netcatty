use gpui_kit::*;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub struct ActiveTabScroll(Rc<RefCell<ScrollState>>);

#[derive(Default)]
struct ScrollState {
    motion: super::motion::StripMotion,
    active: String,
    animation: Option<(Instant, f32, f32)>,
}

impl ActiveTabScroll {
    pub(super) fn motion(&self) -> std::cell::RefMut<'_, super::motion::StripMotion> {
        std::cell::RefMut::map(self.0.borrow_mut(), |state| &mut state.motion)
    }

    pub fn request_follow(&self) {
        self.0.borrow_mut().active.clear();
    }

    pub(super) fn follow(
        &self,
        active: &str,
        index: Option<usize>,
        scroll: &ScrollHandle,
        window: &mut Window,
        reduced_motion: bool,
    ) {
        let mut state = self.0.borrow_mut();
        if state.active != active {
            state.active = active.to_owned();
            state.animation = None;
            let Some(mut tab) = index.and_then(|i| scroll.bounds_for_item(i)) else {
                return;
            };
            tab.origin += scroll.offset();
            let viewport = scroll.bounds();
            let width: f32 = viewport.size.width.into();
            let max: f32 = scroll.max_offset().x.into();
            if max <= 0. || width <= 0. {
                return;
            }
            let edge = px((width * 0.22).clamp(72., 160.));
            if tab.left() >= viewport.left() + edge && tab.right() <= viewport.right() - edge {
                return;
            }
            let current = -f32::from(scroll.offset().x);
            let center: f32 = (tab.center().x - viewport.center().x).into();
            let target = (current + center).clamp(0., max);
            if (target - current).abs() < 1. {
                return;
            }
            state.animation = Some((Instant::now(), current, target));
        }
        if let Some((start, from, to)) = state.animation {
            let t = if reduced_motion {
                1.
            } else {
                (start.elapsed().as_secs_f32() / Duration::from_millis(240).as_secs_f32()).min(1.)
            };
            let x = from + (to - from) * (1. - (1. - t).powi(3));
            scroll.set_offset(point(px(-x), scroll.offset().y));
            if t >= 1. {
                state.animation = None;
            } else {
                window.request_animation_frame();
            }
        }
    }
}
