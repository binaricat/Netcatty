//! xterm releases a synchronized frame one second after it starts buffering
//! screen updates, even when its program never sends the closing sequence.
use std::time::{Duration, Instant};
use vte::ansi::Timeout;

#[derive(Default)]
pub(super) struct FrameDeadline(Option<Instant>);

impl FrameDeadline {
    pub(super) fn open(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn elapsed(&self) -> bool {
        self.0.is_some_and(|deadline| Instant::now() >= deadline)
    }
}

impl Timeout for FrameDeadline {
    fn set_timeout(&mut self, _: Duration) {
        self.0
            .get_or_insert_with(|| Instant::now() + Duration::from_secs(1));
    }

    fn clear_timeout(&mut self) {
        self.0 = None;
    }

    fn pending_timeout(&self) -> bool {
        self.open()
    }
}

#[cfg(test)]
mod tests {
    use super::super::TerminalEngine;

    #[test]
    fn synchronized_frame_deadline_keeps_idle_pump_awake_until_commit() {
        let engine = TerminalEngine::new(40, 5, 20);
        assert!(engine.take_dirty());
        assert!(!engine.dirty.needs_tick(engine.synchronized_output(), false));
        // This frame remains buffered even after the producer goes quiet.
        engine.feed_bytes(b"\x1b[?2026hbuffered");
        assert!(engine.take_dirty());
        assert!(!engine.is_dirty());
        assert!(engine.synchronized_output());
        assert!(engine.dirty.needs_tick(engine.synchronized_output(), false));
        assert!(!engine.screen_snapshot_text(5).contains("buffered"));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(engine.take_dirty());
        assert!(engine.screen_snapshot_text(5).contains("buffered"));
        assert!(!engine.synchronized_output());
        assert!(!engine.dirty.needs_tick(engine.synchronized_output(), false));
    }

    #[test]
    fn synchronized_output_defers_fit_across_frame_reentry() {
        let engine = TerminalEngine::new(40, 5, 20);
        engine.feed_bytes(b"before\r\n\x1b[?2004h");
        assert!(!engine.synchronized_output());
        engine.feed_bytes(b"\x1b[?25:2026h");
        assert!(!engine.synchronized_output());
        engine.feed_bytes(b"\x1b[?25;2026hfirst");
        assert!(engine.synchronized_output());
        assert!(!engine.resize(30, 7));
        engine.feed_bytes(b"\x1b[?2004l");
        assert!(engine.synchronized_output());
        assert!(!engine.screen_snapshot_text(20).contains("first"));
        engine.feed_bytes(b"\x1b[?2026l\x1b[?2026hsecond");
        assert!(engine.synchronized_output());
        let text = engine.screen_snapshot_text(20);
        assert!(text.contains("first") && !text.contains("second"));
        assert!(!engine.resize(25, 5));
        engine.feed_bytes(b"\x1b[?2026l");
        assert!(engine.resize(22, 5));
        assert!(engine.screen_snapshot_text(20).contains("firstsecond"));
    }
}
