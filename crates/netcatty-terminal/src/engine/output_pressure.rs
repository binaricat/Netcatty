//! Terminal output pressure detection and side-work shedding (`04d3-063`).
//!
//! 1:1 port of Electron `components/terminal/runtime/terminalOutputPressure.ts`:
//! - Detects bulk output floods (`>= 16 KiB` in 100ms rolling window), unbroken long lines
//!   (`>= 64 KiB` without `\n`/`\r`), and saturated-scrollback bulk writes.
//! - Sheds expensive keyword-highlight scanning (`should_degrade_keyword_highlight`),
//!   secondary side-work (`should_degrade_side_work`), and per-line timestamp stamping
//!   (`should_skip_line_timestamps`) under flood pressure with hysteresis recovery
//!   (`480ms` quiet window, doubled when scrollback is saturated).

use std::collections::VecDeque;

/// Byte threshold for long-line pressure (`TERMINAL_LONG_LINE_PRESSURE_BYTES = 65536`).
pub const TERMINAL_LONG_LINE_PRESSURE_BYTES: usize = 64 * 1024;
/// Rolling window for high-rate small-chunk bulk detection (`100ms`).
pub const LARGE_OUTPUT_RATE_WINDOW_MS: u64 = 100;
/// Rate threshold over the rolling window to arm bulk output pressure (`16 KiB`).
pub const LARGE_OUTPUT_RATE_BYTES: usize = 16 * 1024;
/// Stricter flood rate threshold for skipping line-timestamp stamping (`64 KiB`).
pub const TIMESTAMP_SKIP_RATE_BYTES: usize = 64 * 1024;
/// Minimum non-newline chunk size to arm bulk mode when scrollback is saturated (`64 B`).
pub const SATURATED_SCROLLBACK_BULK_MIN_BYTES: usize = 64;
/// Base hysteresis quiet window before bulk output pressure clears (`480ms`).
pub const LARGE_OUTPUT_QUIET_MS: u64 = 480;

/// Active output pressure mode (`TerminalOutputPressureMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalOutputPressureMode {
    Normal,
    LargeOutput,
    LongLine,
    Background,
}

/// Immutable snapshot of current terminal output pressure (`TerminalOutputPressureSnapshot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalOutputPressureSnapshot {
    pub mode: TerminalOutputPressureMode,
    pub background: bool,
    pub large_output: bool,
    pub long_line: bool,
    /// True when the active buffer is near its scrollback capacity (trim-on-write).
    pub scrollback_saturated: bool,
    pub consecutive_unbroken_bytes: usize,
}

#[derive(Debug, Clone, Copy)]
struct OutputRateSample {
    at_ms: u64,
    bytes: usize,
}

/// Per-engine mutable output pressure tracker (`04d3-063`).
#[derive(Debug, Clone, Default)]
pub struct TerminalOutputPressureState {
    background: bool,
    large_output: bool,
    large_output_until_ms: u64,
    timestamp_flood_until_ms: u64,
    long_line: bool,
    consecutive_unbroken_bytes: usize,
    recent_samples: VecDeque<OutputRateSample>,
    recent_sample_bytes: usize,
}

/// True when the active terminal buffer is within one viewport (at least 8 rows)
/// of its configured scrollback capacity (`isTerminalScrollbackSaturated`).
pub fn is_terminal_scrollback_saturated(
    rows: usize,
    scrollback: usize,
    total_lines: usize,
) -> bool {
    if scrollback == 0 || total_lines == 0 {
        return false;
    }
    let rows = rows.max(1);
    let max_lines = rows.saturating_add(scrollback);
    let slack = rows.max(8);
    total_lines >= max_lines.saturating_sub(slack)
}

fn resolve_large_output_quiet_ms(scrollback_saturated: bool) -> u64 {
    if scrollback_saturated {
        LARGE_OUTPUT_QUIET_MS.saturating_mul(2)
    } else {
        LARGE_OUTPUT_QUIET_MS
    }
}

fn measure_unbroken_runs(data: &[u8], initial_run_bytes: usize) -> (usize, usize) {
    let mut max_run_bytes = 0usize;
    let mut run_start = 0usize;
    let mut carried_run_bytes = initial_run_bytes;

    for (idx, &b) in data.iter().enumerate() {
        if b == b'\n' || b == b'\r' {
            let appended = idx - run_start;
            if appended > 0 {
                let run_bytes = carried_run_bytes.saturating_add(appended);
                if run_bytes > max_run_bytes {
                    max_run_bytes = run_bytes;
                }
            }
            carried_run_bytes = 0;
            run_start = idx + 1;
        }
    }

    let trailing_appended = data.len() - run_start;
    let trailing_run_bytes = carried_run_bytes.saturating_add(trailing_appended);
    if trailing_appended > 0 && trailing_run_bytes > max_run_bytes {
        max_run_bytes = trailing_run_bytes;
    }
    (max_run_bytes, trailing_run_bytes)
}

impl TerminalOutputPressureState {
    pub fn new() -> Self {
        Self::default()
    }

    fn prune_recent_samples(&mut self, now_ms: u64) {
        let cutoff = now_ms.saturating_sub(LARGE_OUTPUT_RATE_WINDOW_MS);
        while let Some(front) = self.recent_samples.front() {
            if front.at_ms < cutoff {
                self.recent_sample_bytes = self.recent_sample_bytes.saturating_sub(front.bytes);
                self.recent_samples.pop_front();
            } else {
                break;
            }
        }
    }

    fn note_recent_output_rate(&mut self, now_ms: u64, bytes: usize) -> usize {
        self.recent_samples.push_back(OutputRateSample {
            at_ms: now_ms,
            bytes,
        });
        self.recent_sample_bytes = self.recent_sample_bytes.saturating_add(bytes);
        self.prune_recent_samples(now_ms);
        self.recent_sample_bytes
    }

    /// Observe an inbound output chunk at monotonic timestamp `now_ms`
    /// (`noteTerminalOutputPressureData`).
    pub fn note_data_at(&mut self, data: &[u8], now_ms: u64, scrollback_saturated: bool) {
        if data.is_empty() {
            return;
        }
        let quiet_ms = resolve_large_output_quiet_ms(scrollback_saturated);
        let recent_bytes = self.note_recent_output_rate(now_ms, data.len());
        let has_line_break = data.iter().any(|&b| b == b'\n' || b == b'\r');
        let saturated_bulk_chunk = scrollback_saturated
            && (has_line_break || data.len() >= SATURATED_SCROLLBACK_BULK_MIN_BYTES);

        let true_flood = data.len() >= TERMINAL_LONG_LINE_PRESSURE_BYTES
            || recent_bytes >= TIMESTAMP_SKIP_RATE_BYTES;

        if data.len() >= TERMINAL_LONG_LINE_PRESSURE_BYTES
            || recent_bytes >= LARGE_OUTPUT_RATE_BYTES
            || saturated_bulk_chunk
        {
            self.large_output = true;
            self.large_output_until_ms = now_ms.saturating_add(quiet_ms);
        } else if now_ms >= self.large_output_until_ms {
            self.large_output = false;
        }

        if true_flood {
            self.timestamp_flood_until_ms = now_ms.saturating_add(quiet_ms);
        }

        let (max_run_bytes, trailing_run_bytes) =
            measure_unbroken_runs(data, self.consecutive_unbroken_bytes);
        self.consecutive_unbroken_bytes = trailing_run_bytes;
        self.long_line = max_run_bytes >= TERMINAL_LONG_LINE_PRESSURE_BYTES;
        if self.long_line {
            self.timestamp_flood_until_ms = self
                .timestamp_flood_until_ms
                .max(now_ms.saturating_add(quiet_ms));
        }
    }

    pub fn set_visibility(&mut self, visible: bool) {
        self.background = !visible;
    }

    pub fn is_background(&self) -> bool {
        self.background
    }

    /// Explicitly toggle large-output pressure (`setTerminalOutputPressureLargeOutput`).
    pub fn set_large_output_at(
        &mut self,
        large_output: bool,
        now_ms: u64,
        scrollback_saturated: bool,
    ) {
        self.large_output = large_output;
        if large_output {
            let quiet_ms = resolve_large_output_quiet_ms(scrollback_saturated);
            let until = now_ms.saturating_add(quiet_ms);
            self.large_output_until_ms = until;
            self.timestamp_flood_until_ms = until;
        } else {
            self.large_output_until_ms = 0;
            self.timestamp_flood_until_ms = 0;
        }
    }

    /// Compute the current pressure snapshot (`getTerminalOutputPressure`).
    pub fn snapshot_at(
        &self,
        now_ms: u64,
        scrollback_saturated: bool,
    ) -> TerminalOutputPressureSnapshot {
        let large_output = self.large_output && now_ms < self.large_output_until_ms;
        let mode = if self.background {
            TerminalOutputPressureMode::Background
        } else if self.long_line {
            TerminalOutputPressureMode::LongLine
        } else if large_output {
            TerminalOutputPressureMode::LargeOutput
        } else {
            TerminalOutputPressureMode::Normal
        };
        TerminalOutputPressureSnapshot {
            mode,
            background: self.background,
            large_output,
            long_line: self.long_line,
            scrollback_saturated,
            consecutive_unbroken_bytes: self.consecutive_unbroken_bytes,
        }
    }

    /// True when hot-path side work should degrade (`shouldDegradeTerminalSideWork`).
    pub fn should_degrade_side_work_at(
        &self,
        now_ms: u64,
        scrollback_saturated: bool,
    ) -> bool {
        let snap = self.snapshot_at(now_ms, scrollback_saturated);
        snap.large_output || snap.long_line
    }

    /// True when keyword highlight scanning should degrade for a write or render pass
    /// (`shouldDegradeTerminalKeywordHighlight`). Uses only active rolling rate and
    /// long-line status so a stale quiet-window bulk flag does not suppress normal prompts.
    pub fn should_degrade_keyword_highlight(&self, chunk_len: usize) -> bool {
        if self.long_line || chunk_len >= TERMINAL_LONG_LINE_PRESSURE_BYTES {
            return true;
        }
        self.recent_sample_bytes >= LARGE_OUTPUT_RATE_BYTES
    }

    /// Time-aware keyword-highlight degradation check that expires stale rolling samples
    /// at paint/snapshot time without requiring a new write chunk.
    pub fn should_degrade_keyword_highlight_at(&self, chunk_len: usize, now_ms: u64) -> bool {
        if self.long_line || chunk_len >= TERMINAL_LONG_LINE_PRESSURE_BYTES {
            return true;
        }
        let cutoff = now_ms.saturating_sub(LARGE_OUTPUT_RATE_WINDOW_MS);
        let active_bytes: usize = self
            .recent_samples
            .iter()
            .filter(|s| s.at_ms >= cutoff)
            .map(|s| s.bytes)
            .sum();
        active_bytes >= LARGE_OUTPUT_RATE_BYTES
    }

    /// Stricter gate for skipping per-line timestamp markers (`shouldSkipTerminalLineTimestamps`):
    /// full-scrollback normal multi-line output (`docker ps`) keeps timestamps; only true
    /// flood rates (`>= 64 KiB` in 100ms) or long lines suppress stamping.
    pub fn should_skip_line_timestamps_at(&self, now_ms: u64) -> bool {
        self.long_line || now_ms < self.timestamp_flood_until_ms
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_line_pressure_carries_across_chunks_and_clears_on_newline() {
        let mut state = TerminalOutputPressureState::new();
        let half = vec![b'x'; TERMINAL_LONG_LINE_PRESSURE_BYTES - 1];
        state.note_data_at(&half, 100, false);
        let snap = state.snapshot_at(100, false);
        assert!(!snap.long_line);
        assert_eq!(snap.consecutive_unbroken_bytes, TERMINAL_LONG_LINE_PRESSURE_BYTES - 1);

        // One more non-newline byte pushes the unbroken run to 64 KiB -> LongLine.
        state.note_data_at(b"x", 101, false);
        let snap = state.snapshot_at(101, false);
        assert!(snap.long_line);
        assert_eq!(snap.mode, TerminalOutputPressureMode::LongLine);
        assert!(state.should_degrade_side_work_at(101, false));
        assert!(state.should_degrade_keyword_highlight(1));
        assert!(state.should_skip_line_timestamps_at(101));

        // A short normal line after quiet period recovers cleanly.
        state.note_data_at(b"\nok\n", 101 + LARGE_OUTPUT_QUIET_MS + 10, false);
        let recovered = state.snapshot_at(101 + LARGE_OUTPUT_QUIET_MS + 10, false);
        assert!(!recovered.long_line);
        assert_eq!(recovered.mode, TerminalOutputPressureMode::Normal);
        assert!(!state.should_skip_line_timestamps_at(101 + LARGE_OUTPUT_QUIET_MS + 10));
    }

    #[test]
    fn rate_flood_degrades_highlights_and_timestamps_with_hysteresis_recovery() {
        let mut state = TerminalOutputPressureState::new();
        // 16 KiB over 2 chunks in 10ms arms large-output + keyword highlight degradation,
        // but stays below the 64 KiB timestamp flood threshold.
        let chunk_8k = vec![b'a'; 8 * 1024];
        state.note_data_at(&chunk_8k, 1000, false);
        assert!(!state.should_degrade_keyword_highlight(0));
        state.note_data_at(&chunk_8k, 1010, false);
        let snap = state.snapshot_at(1010, false);
        assert_eq!(snap.mode, TerminalOutputPressureMode::LargeOutput);
        assert!(state.should_degrade_side_work_at(1010, false));
        assert!(state.should_degrade_keyword_highlight(0));
        assert!(!state.should_skip_line_timestamps_at(1010));

        // Pushing total rolling bytes to >= 64 KiB arms timestamp shedding too.
        let chunk_48k = "line\n".repeat(10_000); // 50 KB
        state.note_data_at(chunk_48k.as_bytes(), 1020, false);
        assert!(state.should_skip_line_timestamps_at(1020));

        // Still active before quiet window expires.
        assert!(state.should_degrade_side_work_at(1020 + LARGE_OUTPUT_QUIET_MS - 1, false));
        assert!(state.should_skip_line_timestamps_at(1020 + LARGE_OUTPUT_QUIET_MS - 1));

        // Clears once quiet window elapses.
        let after_quiet = 1020 + LARGE_OUTPUT_QUIET_MS + 1;
        assert!(!state.should_degrade_side_work_at(after_quiet, false));
        assert!(!state.should_skip_line_timestamps_at(after_quiet));
        assert!(!state.should_degrade_keyword_highlight_at(0, after_quiet));
        assert_eq!(
            state.snapshot_at(after_quiet, false).mode,
            TerminalOutputPressureMode::Normal
        );
    }

    #[test]
    fn saturated_scrollback_arms_bulk_with_doubled_quiet_window_but_keeps_timestamps() {
        assert!(!is_terminal_scrollback_saturated(24, 0, 24));
        assert!(!is_terminal_scrollback_saturated(24, 1000, 500));
        assert!(is_terminal_scrollback_saturated(24, 1000, 1000));

        let mut state = TerminalOutputPressureState::new();
        // Modest multi-line output (`docker ps`) on a full scrollback arms bulk mode
        // with 2x quiet window, yet preserves line timestamps (`04d3-063`).
        state.note_data_at(b"CONTAINER ID   IMAGE\n123456   nginx\n", 500, true);
        let snap = state.snapshot_at(500, true);
        assert!(snap.large_output);
        assert!(snap.scrollback_saturated);
        assert!(state.should_degrade_side_work_at(500, true));
        assert!(!state.should_skip_line_timestamps_at(500));

        // Still active past 1x quiet window, clears after 2x quiet window.
        assert!(state.should_degrade_side_work_at(500 + LARGE_OUTPUT_QUIET_MS + 10, true));
        assert!(!state.should_degrade_side_work_at(500 + LARGE_OUTPUT_QUIET_MS * 2 + 1, true));
    }

    #[test]
    fn background_visibility_takes_mode_precedence_and_explicit_toggle_works() {
        let mut state = TerminalOutputPressureState::new();
        state.set_visibility(false);
        assert!(state.is_background());
        assert_eq!(
            state.snapshot_at(0, false).mode,
            TerminalOutputPressureMode::Background
        );
        state.set_large_output_at(true, 100, false);
        assert!(state.should_skip_line_timestamps_at(100));
        assert_eq!(
            state.snapshot_at(100, false).mode,
            TerminalOutputPressureMode::Background
        );
        state.set_visibility(true);
        assert_eq!(
            state.snapshot_at(100, false).mode,
            TerminalOutputPressureMode::LargeOutput
        );
        state.set_large_output_at(false, 100, false);
        assert!(!state.should_skip_line_timestamps_at(100));
        assert_eq!(
            state.snapshot_at(100, false).mode,
            TerminalOutputPressureMode::Normal
        );
    }
}
