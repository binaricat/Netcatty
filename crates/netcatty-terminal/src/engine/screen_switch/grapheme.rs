//! Keep a wide emoji's modifiers and ZWJ continuation in its lead cell.
//! The grid's existing combining text follows the glyph through reflow,
//! search, painting and clipboard selection, including across PTY chunks.
use super::{Flags, Handler, State, TermMode};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Column;
use unicode_segmentation::UnicodeSegmentation;
use vte::ansi::Handler as _;

impl State {
    pub(super) fn interrupt_print(&mut self) {
        self.protected_final_wide = false;
        self.preceding_print = false;
    }
}

impl Handler<'_> {
    pub(super) fn join_emoji(&mut self, c: char) -> bool {
        let prev = std::mem::replace(&mut self.state.preceding_print, true);
        if c == '\u{fe0f}' || prev && matches!(c, '\u{1f1e6}'..='\u{1f1ff}') {
            return self.widen_cluster(c, prev);
        }
        if !prev {
            return false;
        }
        if !matches!(c, '\u{2300}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}') {
            return false;
        }

        let grid = self.term.grid_mut();
        let point = grid.cursor.point;
        let x = point.column.0 + usize::from(grid.cursor.input_needs_wrap);
        let Some(start) = x.checked_sub(2) else {
            return false;
        };
        let lead = &mut grid[point.line][Column(start)];
        if !lead.flags.contains(Flags::WIDE_CHAR)
            || !matches!(lead.c, '\u{2300}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
        {
            return false;
        }
        let marks = lead.zerowidth().unwrap_or_default();
        if marks.last() != Some(&'\u{200d}') && !matches!(c, '\u{1f3fb}'..='\u{1f3ff}') {
            return false;
        }

        // Bound work on untrusted runs of combining marks. Longer sequences
        // continue through the ordinary VT printer without dropping text.
        if marks.len() > 30 {
            return false;
        }
        let mut buf = [0u8; 128];
        let mut used = 0;
        for ch in std::iter::once(lead.c)
            .chain(marks.iter().copied())
            .chain([c])
        {
            used += ch.encode_utf8(&mut buf[used..]).len();
        }
        let cluster = std::str::from_utf8(&buf[..used]).expect("encoded Unicode scalars");
        if cluster.graphemes(true).nth(1).is_some() {
            return false;
        }
        lead.push_zerowidth(c);
        true
    }

    // xterm's 15-graphemes provider can grow a previously printed cell
    // when VS16 or a second regional indicator arrives in a later write.
    fn widen_cluster(&mut self, c: char, preceding: bool) -> bool {
        let grid = self.term.grid();
        let point = grid.cursor.point;
        let end = point.column.0 + usize::from(grid.cursor.input_needs_wrap);
        // A control sequence breaks the join. An isolated VS16 occupies
        // its own two columns rather than modifying an unrelated glyph.
        let joined = preceding && end != 0;
        let mut start = end - usize::from(joined);
        if joined {
            let prior = &grid[point.line][Column(start)];
            if prior.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::WIDE_CHAR | Flags::LEADING_WIDE_CHAR_SPACER,
            ) {
                return false;
            }
            if c != '\u{fe0f}'
                && (!matches!(prior.c, '\u{1f1e6}'..='\u{1f1ff}')
                    || prior.zerowidth().is_some_and(|marks| !marks.is_empty()))
            {
                return false;
            }
        }
        let cols = grid.columns();
        let wrap = start + 2 > cols;
        if wrap && !self.term.mode().contains(TermMode::LINE_WRAP) {
            // The second cell would overflow. xterm discards the widening
            // character and returns to the physical right margin.
            self.term.grid_mut().cursor.input_needs_wrap = false;
            return true;
        }
        let grid = self.term.grid_mut();
        let mut lead = if joined {
            let mut lead = std::mem::take(&mut grid[point.line][Column(start)]);
            lead.flags.remove(Flags::WRAPLINE);
            lead.push_zerowidth(c);
            lead
        } else {
            let mut lead = grid.cursor.template.clone();
            lead.c = c;
            lead
        };
        lead.flags.insert(Flags::WIDE_CHAR);
        let saved = if wrap {
            if start < cols {
                let mut pad = grid.cursor.template.clone();
                pad.flags.insert(Flags::LEADING_WIDE_CHAR_SPACER);
                grid[point.line][Column(start)] = pad;
            }
            grid[point.line][Column(cols - 1)]
                .flags
                .insert(Flags::WRAPLINE);
            let saved = self.state.scroll_markers(self.term);
            self.term.linefeed();
            start = 0;
            saved
        } else {
            None
        };

        self.clear_wide_edges(start, start + 2);
        let grid = self.term.grid_mut();
        let row = grid.cursor.point.line;
        let mut spacer = grid.cursor.template.clone();
        spacer.flags.insert(
            Flags::WIDE_CHAR_SPACER | (grid[row][Column(start + 1)].flags & Flags::WRAPLINE),
        );
        grid[row][Column(start)] = lead;
        grid[row][Column(start + 1)] = spacer;
        grid.cursor.point.column = Column((start + 2).min(cols - 1));
        grid.cursor.input_needs_wrap = start + 2 == cols;
        self.restore_local_scroll(saved);
        true
    }
}
