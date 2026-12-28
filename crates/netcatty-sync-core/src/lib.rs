//! Sync scheduling and WebDAV history rules.
pub mod history;

use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tick {
    Inspect,
    Edits,
}

#[derive(Default)]
pub struct Schedule {
    checked: bool,
    running: bool,
    failures: u8,
    retry_at: Option<Instant>,
    last_check: Option<Instant>,
    visible_check: bool,
    changed_at: Option<Instant>,
    edits_paused: bool,
    stamp: Option<SystemTime>,
    observed: bool,
    kept_empty: bool,
    pub recovery_pending: bool,
    pub webdav_review_required: bool,
}

impl Schedule {
    pub fn due(
        &mut self,
        now: Instant,
        stamp: Option<SystemTime>,
        auto: bool,
        minutes: u64,
    ) -> Option<Tick> {
        let visible_check = std::mem::take(&mut self.visible_check);
        if !self.observed {
            self.observed = true;
            self.stamp = stamp;
        }
        if self.stamp != stamp {
            if self.kept_empty {
                self.kept_empty = false;
                self.checked = false;
            }
            self.stamp = stamp;
            self.changed_at = Some(now);
        }
        // Disabling auto-sync cancels the timer but does not acknowledge edits.
        // Start a fresh debounce on resume, even after a long pause.
        if self.edits_paused && auto && self.changed_at.is_some() {
            self.changed_at = Some(now);
        }
        self.edits_paused = !auto;
        if self.running
            || self.kept_empty
            || self.recovery_pending
            || self.failures > 4
            || self.retry_at.is_some_and(|at| now < at)
        {
            return None;
        }
        let interval = Duration::from_millis(
            netcatty_domain::sync::get_runtime_remote_check_interval_ms(minutes),
        );
        let action = if !self.checked {
            Tick::Inspect
        } else if !auto {
            return None;
        } else if visible_check {
            Tick::Inspect
        } else if self
            .changed_at
            .is_some_and(|at| now.duration_since(at) >= Duration::from_secs(3))
        {
            Tick::Edits
        } else if self
            .last_check
            .is_none_or(|at| now.duration_since(at) >= interval)
        {
            Tick::Inspect
        } else {
            return None;
        };
        self.running = true;
        Some(action)
    }

    pub fn on_window_visible(&mut self) {
        if self.is_ready() && !self.running && self.retry_at.is_none() && !self.webdav_review_required {
            self.visible_check = true;
        }
    }

    pub fn is_ready(&self) -> bool {
        self.checked && !self.recovery_pending && !self.kept_empty
    }

    pub fn keep_empty(&mut self) {
        self.recovery_pending = false;
        self.kept_empty = true;
    }

    pub fn manual_success(&mut self, now: Instant) {
        self.visible_check = false;
        self.checked = true;
        self.webdav_review_required = false;
        self.failures = 0;
        self.retry_at = None;
        self.kept_empty = false;
        self.recovery_pending = false;
        self.last_check = Some(now);
    }

    /// A read-only remote inspection does not acknowledge local edits. If
    /// another write arrived while checking, debounce from that newer stamp.
    pub fn inspected(
        &mut self,
        now: Instant,
        stamp: Option<SystemTime>,
        observed_stamp: Option<SystemTime>,
    ) {
        let pending = self.changed_at;
        self.completed(now, true, stamp, observed_stamp);
        if stamp == observed_stamp {
            self.changed_at = pending;
        }
    }

    /// A local comparison must not postpone the next remote inspection.
    pub fn edits_unchanged(
        &mut self,
        now: Instant,
        stamp: Option<SystemTime>,
        observed_stamp: Option<SystemTime>,
    ) {
        let last_check = self.last_check;
        self.completed(now, true, stamp, observed_stamp);
        self.last_check = last_check;
    }

    /// A user stop is neither a failure nor an acknowledgement of edits.
    /// Keep the last comparison and pending edits; avoid immediately resuming.
    pub fn stopped(&mut self, now: Instant) {
        self.running = false;
        self.visible_check = false;
        self.retry_at = Some(now + Duration::from_secs(30));
    }

    pub fn completed(
        &mut self,
        now: Instant,
        success: bool,
        stamp: Option<SystemTime>,
        observed_stamp: Option<SystemTime>,
    ) {
        self.running = false;
        if success {
            self.checked = true;
            self.failures = 0;
            self.retry_at = None;
            self.last_check = Some(now);
            self.stamp = stamp;
            self.changed_at = (stamp != observed_stamp).then_some(now);
        } else {
            self.failures = self.failures.saturating_add(1);
            self.retry_at = Some(now + Duration::from_secs(30 << (self.failures - 1).min(3)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stopped_round_keeps_pending_edits_and_does_not_consume_failure_budget() {
        let mut schedule = Schedule::default();
        let now = Instant::now();
        schedule.manual_success(now);
        let old = SystemTime::now();
        assert_eq!(schedule.due(now, Some(old), true, 5), None);
        let edited = old + Duration::from_secs(1);
        assert_eq!(schedule.due(now, Some(edited), true, 5), None);
        assert_eq!(schedule.due(now + Duration::from_secs(3), Some(edited), true, 5), Some(Tick::Edits));
        schedule.stopped(now + Duration::from_secs(3));
        assert_eq!(schedule.due(now + Duration::from_secs(32), Some(edited), true, 5), None);
        assert_eq!(schedule.due(now + Duration::from_secs(33), Some(edited), true, 5), Some(Tick::Edits));
        assert_eq!(schedule.failures, 0);
    }

    #[test]
    fn intermittent_failures_retry_then_wait_for_a_successful_manual_sync() {
        let mut clock = Schedule::default();
        let mut now = Instant::now();
        for seconds in [30, 60, 120, 240] {
            assert_eq!(clock.due(now, None, true, 5), Some(Tick::Inspect));
            assert_eq!(clock.due(now, None, true, 5), None);
            clock.completed(now, false, None, None);
            now += Duration::from_secs(seconds);
            assert_eq!(
                clock.due(now - Duration::from_millis(1), None, true, 5),
                None
            );
        }
        assert_eq!(clock.due(now, None, true, 5), Some(Tick::Inspect));
        clock.completed(now, false, None, None);
        assert_eq!(
            clock.due(now + Duration::from_secs(3600), None, true, 5),
            None
        );
        clock.manual_success(now);
        assert_eq!(
            clock.due(now + Duration::from_secs(3600), None, true, 5),
            Some(Tick::Inspect)
        );
    }
    #[test]
    fn edits_wait_three_seconds_and_unchanged_profiles_obey_the_remote_interval() {
        let mut clock = Schedule::default();
        let now = Instant::now();
        assert_eq!(clock.due(now, None, false, 1), Some(Tick::Inspect));
        clock.completed(now, true, None, None);
        let edit = Some(SystemTime::UNIX_EPOCH);
        assert_eq!(clock.due(now, edit, true, 1), None);
        assert_eq!(clock.due(now + Duration::from_secs(2), edit, true, 1), None);
        assert_eq!(
            clock.due(now + Duration::from_secs(3), edit, true, 1),
            Some(Tick::Edits)
        );
        clock.completed(now, true, edit, edit);
        for (minutes, seconds) in [(0, 30), (1, 30), (5, 150), (15, 300)] {
            assert_eq!(
                clock.due(now + Duration::from_secs(seconds - 1), edit, true, minutes),
                None
            );
            assert_eq!(
                clock.due(now + Duration::from_secs(seconds), edit, true, minutes),
                Some(Tick::Inspect)
            );
            clock.completed(now, true, edit, edit);
        }
    }

    #[test]
    fn concurrent_edits_restart_debounce_at_the_latest_stamp() {
        let mut clock = Schedule::default();
        let now = Instant::now();
        let first = Some(SystemTime::UNIX_EPOCH);
        let second = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1));
        assert_eq!(clock.due(now, None, true, 5), Some(Tick::Inspect));
        clock.completed(now, true, first, None);
        let changed = now + Duration::from_secs(2);
        assert_eq!(clock.due(changed, second, true, 5), None);
        assert_eq!(
            clock.due(changed + Duration::from_millis(2999), second, true, 5),
            None
        );
        assert_eq!(
            clock.due(changed + Duration::from_secs(3), second, true, 5),
            Some(Tick::Edits)
        );
    }

    #[test]
    fn resume_starts_a_new_debounce_and_inspection_does_not_consume_edits() {
        let mut schedule = Schedule::default();
        let now = Instant::now();
        let edit = Some(SystemTime::UNIX_EPOCH);
        schedule.manual_success(now);
        assert_eq!(schedule.due(now, None, true, 5), None);
        assert_eq!(schedule.due(now, edit, true, 5), None);
        assert_eq!(schedule.due(now + Duration::from_secs(2), edit, false, 5), None);
        let resume = now + Duration::from_secs(20);
        assert_eq!(schedule.due(resume, edit, true, 5), None);
        schedule.on_window_visible();
        let visible = resume + Duration::from_secs(1);
        assert_eq!(schedule.due(visible, edit, true, 5), Some(Tick::Inspect));
        schedule.inspected(visible, edit, edit);
        assert_eq!(schedule.due(resume + Duration::from_millis(2999), edit, true, 5), None);
        let due = resume + Duration::from_secs(3);
        assert_eq!(schedule.due(due, edit, true, 5), Some(Tick::Edits));
        schedule.completed(due, true, edit, edit);
        assert_eq!(schedule.due(due + Duration::from_secs(3), edit, true, 5), None);
    }

    #[test]
    fn visibility_only_bypasses_the_interval_once() {
        let mut clock = Schedule::default();
        let now = Instant::now();
        clock.on_window_visible();
        assert!(!clock.visible_check);
        clock.manual_success(now);
        clock.on_window_visible();
        assert_eq!(clock.due(now, None, false, 5), None);
        assert_eq!(clock.due(now, None, true, 5), None);
        clock.webdav_review_required = true;
        clock.on_window_visible();
        assert_eq!(clock.due(now, None, true, 5), None);
        clock.manual_success(now);
        clock.on_window_visible();
        clock.on_window_visible();
        assert_eq!(clock.due(now, None, true, 5), Some(Tick::Inspect));
        clock.on_window_visible();
        clock.completed(now, true, None, None);
        assert_eq!(clock.due(now, None, true, 5), None);
        clock.completed(now, false, None, None);
        clock.on_window_visible();
        assert_eq!(clock.due(now + Duration::from_secs(29), None, true, 5), None);
    }

    #[test]
    fn visibility_cannot_bypass_recovery_or_keep_empty() {
        let mut clock = Schedule::default();
        let now = Instant::now();
        clock.manual_success(now);
        clock.on_window_visible();
        assert_eq!(clock.due(now, None, true, 5), Some(Tick::Inspect));
        clock.completed(now, true, None, None);
        clock.recovery_pending = true;
        clock.on_window_visible();
        let later = now + Duration::from_secs(300);
        assert_eq!(clock.due(later, None, true, 5), None);
        clock.keep_empty();
        clock.on_window_visible();
        assert_eq!(clock.due(later, None, true, 5), None);
        assert_eq!(
            clock.due(later, Some(SystemTime::UNIX_EPOCH), false, 5),
            Some(Tick::Inspect)
        );
    }

    #[test]
    fn reverted_edit_does_not_defer_inspection_or_swallow_a_newer_write() {
        let mut clock = Schedule::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let edit = Some(SystemTime::UNIX_EPOCH);
        assert_eq!(clock.due(at(0), None, true, 1), Some(Tick::Inspect));
        clock.completed(at(0), true, None, None);
        assert_eq!(clock.due(at(25), edit, true, 1), None);
        assert_eq!(clock.due(at(28), edit, true, 1), Some(Tick::Edits));
        clock.edits_unchanged(at(28), edit, edit);
        assert_eq!(clock.due(at(29), edit, true, 1), None);
        assert_eq!(clock.due(at(30), edit, true, 1), Some(Tick::Inspect));
        clock.inspected(at(30), edit, edit);
        assert_eq!(clock.due(at(31), None, true, 1), None);
        clock.on_window_visible();
        assert_eq!(clock.due(at(34), None, true, 1), Some(Tick::Inspect));
        clock.inspected(at(34), None, None);
        assert_eq!(clock.due(at(34), None, true, 1), Some(Tick::Edits));
        clock.edits_unchanged(at(34), edit, None);
        assert_eq!(clock.due(at(36), edit, true, 1), None);
        assert_eq!(clock.due(at(37), edit, true, 1), Some(Tick::Edits));
    }
}
