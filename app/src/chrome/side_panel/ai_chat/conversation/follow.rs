//! Follow a moving end of transcript without restarting the animation per token.
use super::{point, px, Instant, Pixels, ScrollHandle};

#[derive(Default)]
pub(super) struct BottomFollow {
    pub(super) locked: bool,
    pub(super) selecting: bool,
    moving_down: bool,
    last_frame: Option<Instant>,
    velocity: f32,
}

impl BottomFollow {
    pub(super) fn pause(&mut self) {
        self.locked = false;
        self.moving_down = false;
        self.stop_motion();
    }

    fn stop_motion(&mut self) {
        self.velocity = 0.;
        self.last_frame = None;
    }

    pub(super) fn wheel(&mut self, dy: Pixels, limit: Pixels) {
        if dy > px(0.) && limit > px(0.) {
            self.pause();
        }
        self.moving_down = dy < px(0.);
    }

    pub(super) fn advance(
        &mut self,
        scroll: &ScrollHandle,
        now: Instant,
        reduced: bool,
        pinned: bool,
    ) -> bool {
        let limit = scroll.max_offset().y;
        let offset = scroll.offset();
        let remaining = (limit + offset.y).as_f32();
        let Some(gap) = self.next_gap(remaining, now, reduced, pinned) else {
            return false;
        };
        scroll.set_offset(point(offset.x, px(gap) - limit));
        gap > 0.
    }

    fn next_gap(
        &mut self,
        distance: f32,
        now: Instant,
        reduced: bool,
        pinned: bool,
    ) -> Option<f32> {
        // A shorter layout alone must not pull a reader back into follow mode.
        if std::mem::take(&mut self.moving_down) && !pinned && distance <= 70. {
            self.locked = true;
        }
        if pinned || self.selecting || !self.locked || distance <= 0. {
            self.stop_motion();
            return None;
        }
        if reduced || distance <= 0.5 {
            self.stop_motion();
            return Some(0.);
        }

        // Exact critically damped step in seconds. Keep velocity on line wraps,
        // start on the first frame and bound catch-up after a long stall.
        const RATE: f32 = 30.;
        let dt = self.last_frame.replace(now).map_or(1. / 120., |last| {
            now.saturating_duration_since(last).as_secs_f32().min(0.04)
        });
        let decay = (-RATE * dt).exp();
        let change = (RATE * distance - self.velocity) * dt;
        let gap = ((distance + change) * decay).min(distance);
        if gap <= 0.5 {
            self.stop_motion();
            return Some(0.);
        }
        self.velocity = (self.velocity + RATE * change) * decay;
        Some(gap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn line_moves_immediately_and_settles_at_both_refresh_rates() {
        let now = Instant::now();
        let mut samples = Vec::new();
        for hz in [60, 120] {
            let mut follow = BottomFollow {
                locked: true,
                ..Default::default()
            };
            let mut gap = 21.;
            let mut frame = 0;
            while gap > 0. {
                let time = now + Duration::from_secs_f64(frame as f64 / hz as f64);
                let next = follow.next_gap(gap, time, false, false).unwrap();
                assert!(next >= 0. && next < gap);
                gap = next;
                if frame * 10 == hz {
                    samples.push(gap);
                }
                assert!(frame * 4 < hz, "still following after 250ms at {hz} Hz");
                frame += 1;
            }
            println!(
                "{hz}Hz line settled after {:.1}ms",
                1000. * (frame - 1) as f32 / hz as f32
            );
            assert_eq!(follow.next_gap(0., now, false, false), None);
            assert!(follow.last_frame.is_none());
        }
        assert_eq!(samples.len(), 2);
        assert!((samples[0] - samples[1]).abs() < 0.01);
    }

    #[test]
    fn moving_target_stays_monotonic_and_does_not_steal_scroll() {
        let mut follow = BottomFollow {
            locked: true,
            ..Default::default()
        };
        let mut now = Instant::now();
        let mut gap = 0.;
        for frame in 0..100 {
            if frame % 4 == 0 {
                gap += 21.;
            }
            now += Duration::from_millis(if frame % 3 == 0 { 8 } else { 16 });
            let next = follow.next_gap(gap, now, false, false).unwrap();
            assert!(next >= 0. && next < gap && next < 50.);
            gap = next;
        }
        now += Duration::from_secs(1);
        assert!(follow.next_gap(gap + 400., now, false, false).unwrap() > 200.);
        follow.wheel(px(10.), px(300.));
        for distance in [85., 44., 66.] {
            assert!(follow.next_gap(distance, now, false, false).is_none());
        }
        follow.wheel(px(-10.), px(300.));
        assert!(follow.next_gap(56., now, false, false).is_some());
        follow.selecting = true;
        assert!(follow.next_gap(80., now, false, false).is_none());
        follow.selecting = false;
        assert!(follow.next_gap(80., now, false, true).is_none());
        assert_eq!(follow.next_gap(80., now, true, false), Some(0.));
    }
}
