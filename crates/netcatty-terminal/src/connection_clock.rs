//! Per-attempt display deadlines for the SSH connection dialog.
use crate::TerminalConnectionStage as Stage;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct ConnectionClock {
    hop_limits: Vec<(u64, u64)>,
    phase: Option<(usize, bool)>,
    deadline: Option<Instant>,
    unlock_at: Option<Instant>,
}
impl ConnectionClock {
    pub fn restart(&mut self) {
        self.phase = None;
        self.deadline = None;
        self.unlock_at = None;
    }

    pub fn configure(&mut self, limits: Vec<(u64, u64)>) {
        self.hop_limits = limits;
        self.restart();
    }
    pub fn observe(
        &mut self,
        now: Instant,
        hop: u32,
        stage: Option<Stage>,
        running: bool,
        waiting: bool,
        percent: u8,
    ) {
        if running && !waiting && percent > 50 {
            self.unlock_at
                .get_or_insert(now + Duration::from_millis(320));
        } else {
            self.unlock_at = None;
        }
        let phase = if running && !waiting {
            let forwarding = stage == Some(Stage::Forwarding);
            let index = hop.max(1) as usize - 1 + usize::from(forwarding);
            let auth = matches!(
                stage,
                Some(
                    Stage::TcpConnected
                        | Stage::Authenticating
                        | Stage::AuthAttempt
                        | Stage::Authenticated
                        | Stage::Shell
                )
            );
            Some((index, auth))
        } else {
            None
        };
        if phase != self.phase {
            self.phase = phase;
            self.deadline = phase.map(|(index, auth)| {
                let secs = self
                    .hop_limits
                    .get(index)
                    .or(self.hop_limits.last())
                    .map_or(120, |(tcp, ready)| if auth { *ready } else { *tcp });
                now + Duration::from_secs(secs.clamp(1, 3600))
            });
        }
    }
    pub fn remaining(&self, now: Instant) -> Option<u32> {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(now).as_secs_f64().ceil() as u32)
    }
    pub fn second_unlocked(&self, now: Instant) -> bool {
        self.unlock_at.is_some_and(|at| now >= at)
    }
    pub fn next_tick(&self, now: Instant) -> Option<Duration> {
        let tick = self
            .deadline
            .and_then(|at| at.checked_duration_since(now))
            .filter(|d| !d.is_zero())
            .map(|d| {
                if d.subsec_nanos() == 0 {
                    Duration::from_secs(1)
                } else {
                    Duration::from_nanos(d.subsec_nanos() as u64)
                }
            });
        let unlock = self
            .unlock_at
            .and_then(|at| at.checked_duration_since(now))
            .filter(|d| !d.is_zero());
        tick.into_iter().chain(unlock).min()
    }
}

/// Local to a mounted terminal dialog. Transport events and logs always keep their actual values.
#[derive(Default)]
pub(crate) struct DisplayProgress {
    previous_base: Option<u8>,
    pub value: f32,
    tick: Option<Instant>,
    unlock: Option<Instant>,
}

impl DisplayProgress {
    pub fn update(&mut self, now: Instant, base: u8, animate: bool) {
        const INTERVAL: Duration = Duration::from_millis(200);
        if self.previous_base.is_some_and(|old| base < old) {
            *self = Self::default();
        }
        self.previous_base = Some(base);
        self.value = self.value.max(f32::from(base));
        if !animate {
            self.tick = None;
            self.unlock = None;
            return;
        }

        let limit = f32::from(crate::CONNECTION_PROGRESS_CAP);
        let mut next = self.tick.unwrap_or(now + INTERVAL);
        while next <= now && self.value < limit {
            self.value = crate::engine::advance_connection_display(self.value);
            if self.value > 50. {
                self.unlock.get_or_insert(next + Duration::from_millis(320));
            }
            next += INTERVAL;
        }
        self.tick = (self.value < limit).then_some(next);
        if self.value > 50. {
            self.unlock.get_or_insert(now + Duration::from_millis(320));
        }
    }

    pub fn second_unlocked(&self, now: Instant) -> bool {
        self.unlock.is_some_and(|at| at <= now)
    }

    pub fn next_refresh(&self, now: Instant) -> Option<Instant> {
        self.tick.into_iter().chain(self.unlock.filter(|at| *at > now)).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dialog_progress_ticks_only_while_waiting_and_restarts_from_actual_events() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut progress = DisplayProgress::default();
        progress.update(now, 5, true);
        assert_eq!(progress.next_refresh(now), Some(at(200)));
        progress.update(at(199), 5, true);
        assert_eq!(progress.value, 5.);
        progress.update(at(200), 5, true);
        assert_eq!(progress.value, 18.5);
        progress.update(at(400), 5, true);
        assert!((progress.value - 29.975).abs() < 0.0001);
        progress.update(at(500), 65, true);
        assert_eq!(progress.value, 65.);
        assert!(!progress.second_unlocked(at(819)));
        assert!(progress.second_unlocked(at(820)));
        progress.update(at(500), 65, false);
        assert_eq!(progress.next_refresh(at(500)), None);
        progress.update(at(10_000), 65, false);
        assert_eq!(progress.value, 65.);
        progress.update(at(10_000), 65, true);
        progress.update(at(60_000), 65, true);
        assert_eq!(progress.value, 95.);
        assert_eq!(progress.next_refresh(at(60_000)), None);
        progress.update(at(60_100), 5, true);
        assert_eq!(progress.value, 5.);
        assert!(!progress.second_unlocked(at(60_100)));
    }

    #[test]
    fn hop_clocks_and_second_segment_follow_real_stages_and_input() {
        let now = Instant::now();
        let mut clock = ConnectionClock::default();
        clock.configure(vec![(2, 5), (3, 7)]);
        clock.observe(now, 1, Some(Stage::Connecting), true, false, 10);
        assert_eq!(clock.remaining(now + Duration::from_secs(1)), Some(1));
        let auth = now + Duration::from_secs(1);
        clock.observe(auth, 1, Some(Stage::TcpConnected), true, false, 65);
        assert_eq!(clock.remaining(auth), Some(5));
        assert!(!clock.second_unlocked(auth + Duration::from_millis(319)));
        assert!(clock.second_unlocked(auth + Duration::from_millis(320)));
        clock.observe(auth, 1, Some(Stage::AuthAttempt), true, true, 75);
        assert_eq!(clock.remaining(auth), None);
        assert!(!clock.second_unlocked(auth + Duration::from_secs(5)));
        clock.observe(auth, 1, Some(Stage::Forwarding), true, false, 75);
        assert_eq!(clock.remaining(auth), Some(3));
        clock.observe(auth, 2, Some(Stage::Connecting), true, false, 80);
        assert_eq!(clock.remaining(auth + Duration::from_secs(1)), Some(2));
        clock.observe(auth, 2, Some(Stage::Authenticating), true, false, 85);
        assert_eq!(clock.remaining(auth), Some(7));
        clock.observe(auth, 2, Some(Stage::Connected), false, false, 100);
        assert_eq!(clock.next_tick(auth), None);
    }
}
