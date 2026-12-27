//! The user-facing Clear action moves the current input line to the top of a
//! normal screen. These emulator operations are local and never enter the PTY
//! input stream, session logs, recordings, or a partially parsed output chunk.
use super::*;
use vte::ansi::{ClearMode, Handler};

impl TerminalEngine {
    pub fn clear_viewport(&self, wipe_scrollback: bool) -> bool {
        let mut inner = self.inner.lock();
        let cursor = inner.term.grid().cursor.point;
        if inner.term.mode().contains(TermMode::ALT_SCREEN)
            || (cursor.line.0 == 0 && inner.term.grid().history_size() == 0)
        {
            return false;
        }
        inner.screen_switch.archive_markers = Default::default();
        // CSI S follows the active DECSTBM region. Its top determines whether
        // lines leaving the region become scrollback or are simply discarded.
        let region = inner.screen_switch.scroll_region.clone()
            .unwrap_or(0..inner.term.grid().screen_lines() as i32);
        let scroll = cursor.line.0;
        let pushed = if region.start == 0 { scroll } else { 0 };
        let old_top = inner.total_scrolled_lines;
        let visible_stamps = inner.line_timestamps.split_off(old_top);
        for _ in 0..scroll {
            inner.term.scroll_up(1);
        }
        inner.term.goto(1, 0);
        let erased_from = inner.term.grid().cursor.point.line.0;
        inner.term.clear_screen(ClearMode::Below);
        if wipe_scrollback {
            inner.term.clear_screen(ClearMode::Saved);
            inner.term.grid_mut().truncate();
        }
        inner.term.goto(0, cursor.column.0);
        inner.term.scroll_display(Scroll::Bottom);
        inner.reading_remainder = 0;
        inner.pending_output_scroll = false;
        inner.word_drag = None;

        let top = old_top + i64::from(pushed);
        inner.total_scrolled_lines = top;
        let oldest = -(inner.term.grid().history_size() as i32);
        let moved_row = |row: i32| {
            let dest = if row < 0 {
                row - pushed
            } else if region.contains(&row) {
                let dest = row - scroll;
                if region.start > 0 && dest < region.start {
                    return None;
                }
                dest
            } else {
                row
            };
            (oldest..erased_from).contains(&dest).then_some(dest)
        };
        for (line, stamp) in visible_stamps {
            if let Some(row) = moved_row((line - old_top) as i32) {
                inner.line_timestamps.insert(top + i64::from(row), stamp);
            }
        }
        if wipe_scrollback {
            inner.line_timestamps.retain_from(top);
        } else {
            inner.line_timestamps.prune_before(top + i64::from(oldest));
        }
        inner.images.reclaim_erased();
        self.grid_layout_revision.fetch_add(1, Ordering::Release);
        self.dirty.store(true, Ordering::Release);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_preserves_the_cursor_row_timestamp_and_only_retained_history() {
        for wipe in [true, false] {
            let engine = TerminalEngine::new(30, 5, 2);
            engine.feed_bytes(&b"archived\r\n".repeat(12));
            engine.feed_bytes(b"\x1b[Hfirst\x1b[K\r\nsecond\x1b[K\r\nprompt> text\x1b[K\x1b7\r\nbelow\x1b[K\x1b8");
            let (history_before, prompt_stamp, original_column) = {
                let mut inner = engine.inner.lock();
                let top = inner.total_scrolled_lines;
                let row = inner.term.grid().cursor.point;
                assert_eq!(row.line, Line(2));
                assert_eq!(extract_line_trimmed(inner.term.grid(), row.line.0), "prompt> text");
                inner.line_timestamps.clear();
                for line in -1..5 {
                    inner.line_timestamps.insert(top + line, 100 + line);
                }
                (inner.term.grid().history_size(), inner.line_timestamps[&(top + i64::from(row.line.0))], row.column)
            };
            assert!(history_before > 0);
            assert!(engine.clear_viewport(wipe));
            let inner = engine.inner.lock();
            let grid = inner.term.grid();
            assert_eq!(grid.cursor.point, Point::new(Line(0), original_column));
            assert_eq!(extract_line_trimmed(grid, 0), "prompt> text");
            assert_eq!(extract_line_trimmed(grid, 1), "");
            assert_eq!(inner.line_timestamps.get(inner.total_scrolled_lines), Some(prompt_stamp));
            assert!(inner.line_timestamps.keys().all(|line| *line <= inner.total_scrolled_lines));
            if wipe {
                assert_eq!(grid.history_size(), 0);
                assert_eq!(inner.line_timestamps.len(), 1);
            } else {
                assert_eq!(grid.history_size(), 2);
                assert_eq!(extract_line_trimmed(grid, -1), "second");
                assert!(inner.line_timestamps.contains_key(&(inner.total_scrolled_lines-1)));
            }
        }
    }

    #[test]
    fn user_clear_does_not_complete_or_cancel_a_partial_application_escape() {
        let engine = TerminalEngine::new(40, 5, 100);
        engine.feed_bytes(b"earlier\r\nP> \x1b[3");
        assert!(engine.clear_viewport(true));
        engine.feed_bytes(b"1mNEXT");
        let inner = engine.inner.lock();
        let grid = inner.term.grid();
        assert_eq!(extract_line_trimmed(grid, 0), "P> NEXT");
        assert_eq!(grid[Line(0)][Column(3)].fg,
            vte::ansi::Color::Named(vte::ansi::NamedColor::Red));
    }
}

#[cfg(test)]
#[path = "clear_viewport_tests.rs"]
mod capacity_tests;
