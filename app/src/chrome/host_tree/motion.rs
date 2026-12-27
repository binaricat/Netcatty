//! The sidebar shell, overlaid work surfaces, and top tab gutter share a transition.
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(220);

#[derive(Default)]
pub(crate) struct SidebarMotion {
    visible_surface: bool,
    target: f32,
    start_fraction: f32,
    started: Option<Instant>,
}

impl SidebarMotion {
    fn fraction(&self, now: Instant) -> f32 {
        let Some(start) = self.started else { return self.target };
        // CSS transitions shorten a reversal in proportion to the distance left.
        let distance = (self.target - self.start_fraction).abs();
        if distance < f32::EPSILON { return self.target; }
        let time = now.saturating_duration_since(start).as_secs_f32()
            / (DURATION.as_secs_f32() * distance);
        if time >= 1. { return self.target; }
        let eased = gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.2, 1.)(time);
        self.start_fraction + (self.target - self.start_fraction) * eased
    }

    pub(crate) fn sample(&mut self, now: Instant, surface: bool, open: bool, dragging: bool) -> (f32, bool) {
        let target = if surface && open { 1. } else { 0. };
        if !surface || !self.visible_surface || dragging {
            self.target = target;
            self.started = None;
        } else if target != self.target {
            self.start_fraction = self.fraction(now);
            self.target = target;
            self.started = Some(now);
        }
        self.visible_surface = surface;
        let fraction = self.fraction(now);
        if fraction == target { self.started = None; }
        (fraction, self.started.is_some())
    }
}
