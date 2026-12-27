//! Width transition of each of the two tracks in TerminalConnectionDialog.
use gpui_kit::*;
use std::time::{Duration, Instant};

struct Width {
    from: f32,
    target: f32,
    since: Instant,
}
impl Width {
    fn sample(&self, now: Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.since);
        let duration = Duration::from_millis(300);
        if self.from == self.target || elapsed >= duration {
            return (self.target, false);
        }
        let ease = gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.2, 1.);
        let result = self.from
            + (self.target - self.from) * ease(elapsed.as_secs_f32() / duration.as_secs_f32());
        (result, true)
    }
    fn retarget(&mut self, target: f32, now: Instant) {
        if target != self.target {
            self.from = self.sample(now).0;
            self.target = target;
            self.since = now;
        }
    }
}
#[derive(IntoElement)]
pub(super) struct Track {
    pub id: &'static str,
    pub target: f32,
    pub color: Hsla,
}
impl RenderOnce for Track {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let width = window.use_keyed_state(self.id, cx, |_, _| Width {
            target: self.target,
            from: self.target,
            since: now,
        });
        let (value, moving) = width.update(cx, |s, _| {
            s.retarget(self.target, now);
            s.sample(now)
        });
        if moving {
            window.request_animation_frame();
        }
        let id = self.id;
        div()
            .debug_selector(move || id.to_owned())
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(relative(value))
            .rounded_full()
            .bg(self.color)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn width_changes_from_its_current_position_and_settles_at_300ms() {
        let now = Instant::now();
        let mut width = Width {
            target: 0.,
            from: 0.,
            since: now,
        };
        width.retarget(1., now);
        let mid = now + Duration::from_millis(150);
        let (value, moving) = width.sample(mid);
        assert!(value > 0. && value < 1. && moving);
        width.retarget(0.4, mid);
        assert_eq!(width.sample(mid).0, value);
        assert_eq!(width.sample(mid + Duration::from_millis(300)), (0.4, false));
    }
}
