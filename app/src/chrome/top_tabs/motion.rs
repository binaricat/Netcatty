//! Per-window tab identities and the collapsing space before the first work tab.
use super::{ROOT_TAB_COMPACT_ANIM_MS, UTILITY_BUTTON_SIZE};
use gpui_kit::base::animation::cubic_bezier;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

const DURATION: Duration = Duration::from_millis(ROOT_TAB_COMPACT_ANIM_MS);

fn progress(now: Instant, start: Instant) -> f32 {
    (now.saturating_duration_since(start).as_secs_f32() / DURATION.as_secs_f32()).min(1.)
}

#[derive(Default)]
pub(super) struct StripMotion {
    live: HashSet<String>,
    entering: HashSet<String>,
    added: Option<Instant>,
    target: bool,
    start: Option<Instant>,
    from: (f32, f32),
    last_gutter: f32,
    exit_gutter: f32,
}

#[derive(Clone, Copy)]
pub(super) struct ChromeFrame {
    pub width: f32,
    pub opacity: f32,
    pub gutter: f32,
    pub running: bool,
    pub entry: f32,
}

impl StripMotion {
    pub fn entering(&self, id: &str) -> bool {
        self.entering.contains(id)
    }

    fn slot(&self, now: Instant) -> (f32, f32) {
        let target = if self.target { 1. } else { 0. };
        let Some(start) = self.start else {
            return (target, target);
        };
        let t = progress(now, start);
        let width = cubic_bezier(0.4, 0., 0.2, 1.)(t);
        let opacity = cubic_bezier(0.25, 0.1, 0.25, 1.)(t);
        (
            self.from.0 + (target - self.from.0) * width,
            self.from.1 + (target - self.from.1) * opacity,
        )
    }

    pub fn sample(
        &mut self,
        now: Instant,
        order: &[String],
        visible: bool,
        gutter: f32,
        reduced: bool,
    ) -> ChromeFrame {
        // Like useTopTabLifecycleAnimations, each batch supersedes the last.
        // Reordering and activating an existing tab must not replay the animation.
        if order.iter().any(|id| !self.live.contains(id)) {
            self.entering.clear();
            self.entering
                .extend(order.iter().filter(|id| !self.live.contains(*id)).cloned());
            self.added = Some(now);
            self.live.clear();
            self.live.extend(order.iter().cloned());
        } else if self.live.len() != order.len() {
            self.live.clear();
            self.live.extend(order.iter().cloned());
            self.entering.retain(|id| self.live.contains(id));
        }
        if reduced
            || self.entering.is_empty()
            || self
                .added
                .is_some_and(|start| now.saturating_duration_since(start) >= DURATION)
        {
            self.entering.clear();
            self.added = None;
        }
        if self.target != visible {
            self.from = self.slot(now);
            self.start = Some(now);
            self.target = visible;
            self.exit_gutter = self.last_gutter;
        }
        if reduced
            || order.is_empty()
            || self
                .start
                .is_some_and(|start| now.saturating_duration_since(start) >= DURATION)
        {
            self.start = None;
        }
        let (width, opacity) = self.slot(now);
        self.last_gutter = if visible {
            gutter
        } else if let Some(start) = self.start {
            self.exit_gutter * (1. - cubic_bezier(0.4, 0., 0.2, 1.)(progress(now, start)))
        } else {
            0.
        };
        ChromeFrame {
            width: width * UTILITY_BUTTON_SIZE,
            opacity,
            gutter: self.last_gutter,
            running: self.start.is_some() || self.added.is_some(),
            entry: self.added.map_or(1., |start| {
                cubic_bezier(0.4, 0., 0.2, 1.)(progress(now, start))
            }),
        }
    }
}
