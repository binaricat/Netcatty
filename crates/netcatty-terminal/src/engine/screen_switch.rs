//! Intercept the emulator's actual screen switch. During a synchronized frame
//! this runs only when VTE commits its buffer, even if a CSI straddled writes.
mod cell_edits;
mod completion;
mod grapheme;
mod saved_cursor;
mod splices;
use self::splices::Splice;
use super::{history_preview::SavedRows, TermEventProxy};
use alacritty_terminal::{
    grid::{Cursor, Dimensions, Scroll},
    selection::Selection,
    term::{
        cell::{Cell, Flags},
        Term, TermMode,
    },
};
use cursor_icon::CursorIcon;
use std::sync::Arc;
use unicode_width::UnicodeWidthChar;
use vte::ansi::{self, Handler as _, *};

// Alacritty's default cell stores the same ASCII space as a printed space.
// Keep the VT print provenance on the cell so scrolling, insertion and erasure
// move or reset it with the glyph. Fail on an upstream flag allocation.
pub(super) const PRINTED_SPACE: Flags = Flags::from_bits_retain(1 << 15);
const _: () = assert!(Flags::all().bits() & PRINTED_SPACE.bits() == 0);

// GridCell::is_empty does not consult application flags when reflowing a row.
// The ANSI parser never sets the cursor palette slot as an SGR foreground.
// Use it internally for a printed default-colored space until building a frame.
pub(super) const SPACE_DEFAULT_FG: Color = Color::Named(NamedColor::Cursor);

#[derive(Default)]
pub(super) struct State {
    pub(super) image_reports: bool,
    pub(super) grid_erased: bool,
    pub(super) history_trimmed: bool,
    pub(super) primary_advance: i64,
    pub(super) pixel_mouse: bool,
    reverse_wrap: bool,
    // Alacritty has no DECSET 9. Use its click-tracking mode for local
    // selection policy and distinguish X10 when querying or sending events.
    pub(super) x10_mouse: bool,
    pub(super) archive_markers: super::archive_links::Markers,
    // None outside Windows local ConPTY. Increment the epoch to invalidate
    // releases left over from a previous application or connection.
    pub(super) win32: Option<bool>,
    pub(super) win32_epoch: u64,
    pub(super) preserve_scrollback_on_clear: bool,
    pub(super) synchronized_update: bool,
    pub(super) primary: Option<Arc<SavedRows>>,
    pub(super) scroll_region: Option<std::ops::Range<i32>>,
    pub(super) generation: u64,
    pub(super) search_top: i64,
    draft: Option<completion::Draft>,
    pub(super) search_markers: super::search_markers::RowMarkers,
    // DEC 47 / 1047 do not overwrite a previously saved primary cursor.
    original_saved: Option<Cursor<Cell>>,
    saved: [Option<saved_cursor::Saved>; 2],
    reflow: Option<saved_cursor::Reflow>,
    pub(super) protected_final_wide: bool,
    preceding_print: bool,
}
impl State {
    // Count actual full-screen advances, including implicit wraps when the
    // history buffer is already full. Its length no longer changes then.
    fn scroll_markers(&mut self, term: &mut Term<TermEventProxy>) -> Option<(usize, Option<Selection>)> {
        let region = self.scroll_region.as_ref();
        self.archive_markers.scroll(term, region);
        let grid = term.grid();
        let rows = grid.screen_lines() as i32;
        // With a nonzero top margin xterm shifts cells in place, without
        // emitting marker events. A zero top margin inserts above the footer.
        let end = region.map_or(rows, |r| r.end);
        if grid.cursor.point.line.0 + 1 != end {
            return None;
        }
        if region.is_some_and(|r| r.start > 0) {
            // In-place shifts leave xterm's mouse selection on the same
            // coordinates, even though the characters under it have changed.
            return Some((grid.display_offset(), term.selection.take()));
        }
        if end < rows {
            self.search_markers.shift(self.search_top, rows, end..rows + 1, 1);
        }
        self.search_top = self.search_top.saturating_add(1);
        if !term.mode().contains(TermMode::ALT_SCREEN) {
            self.primary_advance += 1;
        }
        None
    }

    pub(super) fn set_win32(&mut self, enabled: Option<bool>) {
        if self.win32 != enabled {
            self.win32 = enabled;
            self.win32_epoch = self.win32_epoch.wrapping_add(1);
        }
    }
    pub(super) fn reset_saved_cursors(&mut self) {
        self.saved = [None; 2];
        self.reflow = None;
    }

    pub(super) fn clear(&mut self) {
        self.reset_completion();
        self.generation = self.generation.wrapping_add(1);
        self.primary = None;
        self.original_saved = None;
    }
}

pub(super) struct Handler<'a> {
    pub term: &'a mut Term<TermEventProxy>,
    pub keyboard: &'a mut super::keyboard_negotiation::Negotiation,
    pub state: &'a mut State,
    pub event_proxy: &'a TermEventProxy,
}

impl Handler<'_> {
    // CUU/CUD stop at the margin in the direction of travel unless
    // already beyond it. xterm then applies DECOM through _setCursor,
    // including for horizontal relative moves. VPR bypasses this limit.
    fn relative_cursor(&mut self, dx: i32, dy: i32, cr: bool) {
        self.state.interrupt_print();
        self.state.completion_space(false);
        let point = self.term.grid().cursor.point;
        let row = point.line.0;
        let mut target = row + dy;
        if let Some(region) = &self.state.scroll_region {
            if dy < 0 && row >= region.start {
                target = target.max(region.start);
            } else if dy > 0 && row < region.end {
                target = target.min(region.end - 1);
            }
        }
        let col = if cr { 0 } else { point.column.0.saturating_add_signed(dx as isize) };
        self.term.goto(target, col);
    }

    // xterm stores isWrapped on the continuation row. Alacritty stores it
    // on the last cell of the previous row, which can be in scrollback.
    fn unlink_continuation(&mut self, row: alacritty_terminal::index::Line) {
        let grid = self.term.grid_mut();
        if row > grid.topmost_line() {
            let last = grid.last_column();
            grid[row - 1usize][last].flags.remove(Flags::WRAPLINE | Flags::LEADING_WIDE_CHAR_SPACER);
        }
    }

    fn erase_history(&mut self) {
        // xterm trims the history portion of a drag, not the visible tail.
        // Keep its endpoints until the final grid position is known.
        let selection = self.term.selection.take();
        self.term.clear_screen(ClearMode::Saved);
        self.term.grid_mut().truncate();
        self.term.selection = selection;
        self.state.history_trimmed = true;
    }

    fn preserve_before_erase(&mut self) {
        use alacritty_terminal::index::Line;
        // Both native scrollOnEraseInDisplay and Netcatty's fallback for
        // ED 0 at home widen the scroll region and move content into history.
        let grid = self.term.grid();
        let rows = grid.screen_lines() as i32;
        let Some(last) = (0..rows).rev().find(|&line| {
            super::selection_text::written_columns(&grid[Line(line)][..]) != 0
        }) else {
            return;
        };
        let count = last + 1;
        let screen = Line(0)..Line(rows);
        self.term.selection = self.term.selection.take()
            .and_then(|s| s.rotate(self.term, &screen, count));
        self.term.grid_mut().scroll_up(&screen, count as usize);
        self.state.search_top = self.state.search_top.saturating_add(i64::from(count));
        self.state.primary_advance += i64::from(count);
        self.state.history_trimmed = true;
    }

    // Alacritty 0.26 Grid::scroll_up increments a scrolled-back viewport
    // even for a nonzero origin, where no history is created. Preserve the
    // reader's position before a subsequent VT command or snapshot can
    // address a line outside the actual history.
    fn restore_local_scroll(&mut self, saved: Option<(usize, Option<Selection>)>) {
        if let Some((previous, selection)) = saved {
            self.term.selection = selection;
            let grid = self.term.grid_mut();
            let current = grid.display_offset();
            if previous != current {
                grid.scroll_display(Scroll::Delta(previous as i32 - current as i32));
            }
        }
    }
}

// Keep every other operation on the same terminal, including its existing
// colors, clipboard, mouse modes, keyboard flags, and event delivery.
macro_rules! forward {
    ($($name:ident($($arg:ident:$type:ty),*);)*)=>{
        $(fn $name(&mut self,$($arg:$type),*){self.state.interrupt_print();self.state.completion_space(false);ansi::Handler::$name(self.term,$($arg),*);})*
    };
}
impl ansi::Handler for Handler<'_> {
    fn scroll_up(&mut self, lines: usize) {
        self.splice(Splice::Up, lines);
    }
    fn scroll_down(&mut self, lines: usize) {
        self.splice(Splice::Down, lines);
    }
    fn insert_blank_lines(&mut self, lines: usize) {
        self.splice(Splice::Insert, lines);
    }
    fn delete_lines(&mut self, lines: usize) {
        self.splice(Splice::Delete, lines);
    }
    fn reverse_index(&mut self) {
        self.state.interrupt_print();
        if !self.term.mode().contains(TermMode::ALT_SCREEN) {
            self.state.archive_markers = Default::default();
        }
        self.term.grid_mut().cursor.input_needs_wrap = false;
        self.term.reverse_index();
    }
    fn carriage_return(&mut self) {
        self.state.interrupt_print();
        self.state.completion_return();
        self.term.carriage_return();
    }
    fn linefeed(&mut self) {
        self.state.interrupt_print();
        self.state.reset_completion();
        let saved = self.state.scroll_markers(self.term);
        // xterm LF/VT/FF and IND clamp a pending virtual column to the
        // right margin. Otherwise the next glyph advances a second row
        // and can incorrectly scroll another line into history.
        self.term.grid_mut().cursor.input_needs_wrap = false;
        let from = self.term.grid().cursor.point.line;
        if self.keyboard.take_c0_line_feed() {
            // Only C0 LF/VT/FF obey LNM and break a revisited soft wrap.
            self.term.newline();
            let to = self.term.grid().cursor.point.line;
            if to > from {
                self.unlink_continuation(to);
            }
        } else {
            self.term.linefeed();
        }
        self.restore_local_scroll(saved);
    }
    fn newline(&mut self) {
        self.state.interrupt_print();
        self.state.reset_completion();
        let saved = self.state.scroll_markers(self.term);
        self.term.grid_mut().cursor.input_needs_wrap = false;
        self.term.newline();
        self.restore_local_scroll(saved);
    }
    fn move_up(&mut self, rows: usize) {
        self.relative_cursor(0, -(rows as i32), false);
    }
    fn move_down(&mut self, rows: usize) {
        if self.keyboard.take_cursor_down() {
            self.relative_cursor(0, rows as i32, false);
        } else {
            self.state.interrupt_print();
            self.state.completion_space(false);
            self.term.move_down(rows);
        }
    }
    fn move_forward(&mut self, cols: usize) {
        self.relative_cursor(cols as i32, 0, false);
    }
    fn move_backward(&mut self, cols: usize) {
        self.relative_cursor(-(cols as i32), 0, false);
    }
    fn move_up_and_cr(&mut self, rows: usize) {
        self.relative_cursor(0, -(rows as i32), true);
    }
    fn move_down_and_cr(&mut self, rows: usize) {
        self.relative_cursor(0, rows as i32, true);
    }
    forward! {
        set_title(title: Option<String>);
        set_cursor_style(style: Option<CursorStyle>);
        set_cursor_shape(shape: CursorShape);
        goto(line: i32, col: usize);
        goto_line(line: i32);
        goto_col(col: usize);
        device_status(status: usize);
        bell();
        substitute();
        set_horizontal_tabstop();
        clear_tabs(mode: TabulationClearMode);
        set_tabs(interval: u16);
        terminal_attribute(attr: Attr);
        set_mode(mode: Mode);
        unset_mode(mode: Mode);
        report_mode(mode: Mode);
        set_keypad_application_mode();
        unset_keypad_application_mode();
        set_active_charset(index: CharsetIndex);
        configure_charset(index: CharsetIndex, charset: StandardCharset);
        set_color(index: usize, color: Rgb);
        dynamic_color_sequence(prefix: String, index: usize, terminator: &str);
        reset_color(index: usize);
        clipboard_store(clipboard: u8, text: &[u8]);
        clipboard_load(clipboard: u8, terminator: &str);
        decaln();
        push_title();
        pop_title();
        text_area_size_pixels();
        set_hyperlink(link: Option<Hyperlink>);
        set_mouse_cursor_icon(icon: CursorIcon);
        report_keyboard_mode();
        push_keyboard_mode(mode: KeyboardModes);
        pop_keyboard_modes(to_pop: u16);
        set_keyboard_mode(mode: KeyboardModes, behavior: KeyboardModesApplyBehavior);
        set_modify_other_keys(mode: ModifyOtherKeys);
        report_modify_other_keys();
        set_scp(char_path: ScpCharPath, update_mode: ScpUpdateMode);
    }
    // With ImageAddon active the negotiation parser emits these replies
    // in order alongside cell size and XTSMGRAPHICS reports.
    fn identify_terminal(&mut self, intermediate: Option<char>) {
        self.state.interrupt_print();
        if intermediate.is_some() || !self.state.image_reports {
            self.term.identify_terminal(intermediate);
        }
    }

    fn text_area_size_chars(&mut self) {
        self.state.interrupt_print();
        if !self.state.image_reports {
            self.term.text_area_size_chars();
        }
    }

    // xterm ignores HT, CHT and CBT at the virtual column beyond the
    // right margin. Only a subsequent printable glyph can commit the wrap.
    fn put_tab(&mut self, count: u16) {
        if !self.term.grid().cursor.input_needs_wrap {
            self.state.interrupt_print();
            self.state.completion_space(false);
            // Preserve the original tab in raw snapshots. The clipboard
            // and visible-screen export already expand it to cells.
            self.term.put_tab(count);
        }
    }

    fn move_forward_tabs(&mut self, count: u16) {
        if !self.term.grid().cursor.input_needs_wrap {
            self.state.interrupt_print();
            self.state.completion_space(false);
            self.term.move_forward_tabs(count);
        }
    }

    fn move_backward_tabs(&mut self, count: u16) {
        if self.term.grid().cursor.input_needs_wrap {
            return;
        }
        self.state.interrupt_print();
        self.state.completion_space(false);
        for _ in 0..count {
            let col = self.term.grid().cursor.point.column;
            if col.0 == 0 {
                break;
            }
            self.term.move_backward_tabs(1);
            // Alacritty stays put after TBC clears the first tab stop.
            // xterm's prevStop always falls back to the leftmost column.
            if self.term.grid().cursor.point.column == col {
                self.term.carriage_return();
                break;
            }
        }
    }

    fn insert_blank(&mut self, count: usize) {
        self.edit_cells(cell_edits::Edit::Insert, count);
    }

    fn erase_chars(&mut self, count: usize) {
        self.edit_cells(cell_edits::Edit::Erase, count);
    }

    fn delete_chars(&mut self, count: usize) {
        self.edit_cells(cell_edits::Edit::Delete, count);
    }

    fn clear_line(&mut self, mode: LineClearMode) {
        self.state.interrupt_print();
        // xterm keeps selection coordinates through in-place progress redraws.
        // A later copy reads the current cells, never the erased contents.
        let cursor = self.term.grid().cursor.point;
        self.completion_erase(&mode);
        let last = self.term.grid().last_column();
        let outgoing = self.term.grid()[cursor.line][last].flags
            & (Flags::WRAPLINE | Flags::LEADING_WIDE_CHAR_SPACER);
        if matches!(mode, LineClearMode::All)
            || (matches!(mode, LineClearMode::Right) && cursor.column.0 == 0)
        {
            self.unlink_continuation(cursor.line);
        }
        match mode {
            LineClearMode::Right if !self.term.grid().cursor.input_needs_wrap => {
                self.clear_wide_edges(cursor.column.0, last.0 + 1);
            }
            LineClearMode::Left => self.clear_wide_edges(0, cursor.column.0 + 1),
            _ => {}
        }
        let selection = self.term.selection.take();
        self.term.clear_line(mode);
        // EL never changes the next row's isWrapped, even when it erases
        // the last cell of the current row.
        if !outgoing.is_empty() {
            self.term.grid_mut()[cursor.line][last].flags.insert(outgoing);
        }
        self.term.selection = selection;
    }

    fn clear_screen(&mut self, mode: ClearMode) {
        self.state.interrupt_print();
        self.state.reset_completion();
        let preserve = self.state.preserve_scrollback_on_clear;
        if self.state.image_reports && !self.state.synchronized_update {
            self.state.grid_erased = true;
        }
        // ncurses clear often sends ED 2 and ED 3 together. ED 3 alone
        // erases only history and must not cancel an opted-in preservation.
        if matches!(mode, ClearMode::Saved) {
            if !preserve {
                self.erase_history();
            }
            return;
        }
        let cursor = self.term.grid().cursor.point;
        // ED 0 starts at xterm's virtual column *past* the right margin
        // when a printed glyph filled the row. Alacritty stores that cursor
        // on the final cell; erasing there would also erase the glyph.
        if matches!(mode, ClearMode::Below) && self.term.grid().cursor.input_needs_wrap {
            let next = cursor.line + 1usize;
            if next.0 < self.term.grid().screen_lines() as i32 {
                self.unlink_continuation(next);
                self.term.grid_mut().reset_region(next..);
            }
            return;
        }
        let full = matches!(mode, ClearMode::All)
            || (matches!(mode, ClearMode::Below) && cursor.line.0 == 0 && cursor.column.0 == 0);
        if !full || self.term.mode().contains(TermMode::ALT_SCREEN) {
            // Partial ED does not move the underlying rows. The alternate
            // screen's ED 2 also erases in place without pushing history.
            let selection = self.term.selection.take();
            if matches!(mode, ClearMode::Above) {
                self.unlink_continuation(alacritty_terminal::index::Line(0));
            } else if matches!(mode, ClearMode::Below) && cursor.column.0 == 0 {
                self.unlink_continuation(cursor.line);
            }
            match mode {
                ClearMode::Above => self.clear_wide_edges(0, cursor.column.0 + 1),
                ClearMode::Below => self.clear_wide_edges(cursor.column.0, self.term.grid().columns()),
                _ => {}
            }
            if matches!(mode, ClearMode::Above) && cursor.line.0 == 1 {
                // Alacritty only resets preceding rows for cursor.line > 1.
                self.term.grid_mut().reset_region(..cursor.line);
            }
            self.term.clear_screen(mode);
            self.term.selection = selection;
            return;
        }

        self.state.archive_markers = Default::default();
        if preserve && !self.state.synchronized_update {
            self.preserve_before_erase();
        }
        self.unlink_continuation(alacritty_terminal::index::Line(0));
        self.term.grid_mut().reset_region(..);
        if !preserve && !self.state.synchronized_update {
            self.erase_history();
        }
    }

    fn backspace(&mut self) {
        use alacritty_terminal::index::{Column, Line};
        self.state.interrupt_print();
        let grid = self.term.grid_mut();
        if !self.state.reverse_wrap {
            return self.term.backspace();
        }
        // xterm keeps a virtual column past the last cell when DECRWRM is on.
        if grid.cursor.input_needs_wrap {
            grid.cursor.input_needs_wrap = false;
            return;
        }
        if grid.cursor.point.column.0 > 0 {
            return self.term.backspace();
        }
        let row = grid.cursor.point.line.0;
        if row <= 0 || self.state.scroll_region.as_ref().is_some_and(|r| row <= r.start || row >= r.end) {
            return;
        }
        let previous = Line(row - 1);
        let last = Column(grid.columns() - 1);
        let cell = &mut grid[previous][last];
        if !cell.flags.contains(Flags::WRAPLINE) {
            return;
        }
        // A wide character wrapped early leaves an unused margin cell.
        // Keep actual printed spaces and the second half of a wide glyph.
        let skip = cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            || (cell.c == ' ' && !cell.flags.intersects(PRINTED_SPACE | Flags::WIDE_CHAR_SPACER));
        cell.flags.remove(Flags::WRAPLINE | Flags::LEADING_WIDE_CHAR_SPACER);
        grid.cursor.point.line = previous;
        grid.cursor.point.column = Column(last.0.saturating_sub(usize::from(skip)));
    }

    fn input(&mut self, c: char) {
        if c == '\u{ad}' || self.join_emoji(c) {
            return;
        }
        let grid = self.term.grid();
        let cursor = &grid.cursor;
        if !self.term.mode().contains(TermMode::LINE_WRAP)
            && (cursor.input_needs_wrap || self.state.protected_final_wide)
            && cursor.point.column.0 == grid.columns() - 1
            && grid[cursor.point.line][cursor.point.column]
                .flags
                .contains(Flags::WIDE_CHAR_SPACER)
        {
            if let Some(width) = c.width().filter(|w| *w > 0) {
                self.state.protected_final_wide = true;
                self.term.grid_mut().cursor.input_needs_wrap = width != 2;
                return;
            }
        }
        self.state.completion_space(c == ' ' && cursor.input_needs_wrap && self.term.mode().contains(TermMode::LINE_WRAP));
        let wraps = (cursor.input_needs_wrap || cursor.point.column.0 + 1 == grid.columns())
            && self.term.mode().contains(TermMode::LINE_WRAP)
            && c.width().is_some_and(|w| w > 0 && (cursor.input_needs_wrap || w == 2));
        // xterm stores isWrapped on the following row, independent of the
        // previous row's final glyph. Preserve that link on an in-place
        // redraw, but never carry it to a row reached by an actual wrap.
        let outgoing = (!wraps
            && (cursor.point.column.0 + 2 >= grid.columns()
                || self.term.mode().contains(TermMode::INSERT))
            && grid[cursor.point.line][grid.last_column()].flags.contains(Flags::WRAPLINE))
            .then_some((cursor.point.line, grid.last_column()));
        let saved = if wraps {
            self.state.scroll_markers(self.term)
        } else {
            if self.term.mode().contains(TermMode::INSERT) {
                self.prepare_insert_print(c.width().unwrap_or_default());
            }
            None
        };
        if c == ' ' {
            let template = &mut self.term.grid_mut().cursor.template;
            let foreground = template.fg;
            if foreground == Color::Named(NamedColor::Foreground) {
                template.fg = SPACE_DEFAULT_FG;
            }
            template.flags.insert(PRINTED_SPACE);
            self.term.input(c);
            let template = &mut self.term.grid_mut().cursor.template;
            template.flags.remove(PRINTED_SPACE);
            template.fg = foreground;
        } else {
            self.term.input(c);
        }
        if let Some((line, col)) = outgoing {
            self.term.grid_mut()[line][col].flags.insert(Flags::WRAPLINE);
        }
        self.restore_local_scroll(saved);
    }
    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        self.state.interrupt_print();
        let rows = self.term.grid().screen_lines();
        let last = bottom.unwrap_or(rows);
        if top < last {
            self.state.scroll_region = Some(top.saturating_sub(1).min(rows) as i32..last.min(rows) as i32);
        }
        self.term.set_scrolling_region(top, bottom);
    }

    fn report_private_mode(&mut self, mode: PrivateMode) {
        self.state.interrupt_print();
        let (id, status) = match mode {
            PrivateMode::Unknown(45) => (45, if self.state.reverse_wrap { 1 } else { 2 }),
            PrivateMode::Unknown(id @ (47 | 1047)) =>
                (id, if self.term.mode().contains(TermMode::ALT_SCREEN) { 1 } else { 2 }),
            PrivateMode::Unknown(1048) => (1048, 1),
            PrivateMode::Unknown(9) => (9, if self.state.x10_mouse { 1 } else { 2 }),
            PrivateMode::Named(NamedPrivateMode::ReportMouseClicks) if self.state.x10_mouse => (1000, 2),
            PrivateMode::Unknown(1016) => (1016, if self.state.pixel_mouse { 1 } else { 2 }),
            PrivateMode::Unknown(1015) => (1015, 4),
            PrivateMode::Named(NamedPrivateMode::Utf8Mouse) => (1005, 4),
            PrivateMode::Unknown(9001) if self.state.win32.is_some() =>
                (9001, if self.state.win32 == Some(true) { 1 } else { 2 }),
            _ => return self.term.report_private_mode(mode),
        };
        self.event_proxy.push(super::TerminalSideEvent::PtyWrite(format!("\x1b[?{id};{status}$y")));
    }

    fn save_cursor_position(&mut self) {
        self.state.interrupt_print();
        self.state.completion_space(false);
        self.remember_cursor_modes();
        self.term.save_cursor_position();
    }

    fn restore_cursor_position(&mut self) {
        self.restore_saved_cursor();
    }

    fn reset_state(&mut self) {
        self.state.interrupt_print();
        self.state.reset_saved_cursors();
        self.state.reverse_wrap = false;
        self.state.x10_mouse = false;
        self.state.pixel_mouse = false;
        self.state.archive_markers = Default::default();
        self.state.set_win32(self.state.win32.map(|_| false));
        self.state.scroll_region = None;
        self.state.clear();
        self.term.reset_state();
    }
    fn set_private_mode(&mut self, mode: PrivateMode) {
        if mode == PrivateMode::Named(NamedPrivateMode::SyncUpdate) {
            self.state.synchronized_update = true;
        }
        if mode == PrivateMode::Named(NamedPrivateMode::ColumnMode) { self.state.scroll_region = None; }
        self.state.interrupt_print();
        let saves = matches!(
            mode,
            PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor)
        );
        match mode {
            PrivateMode::Unknown(9) => {
                self.state.x10_mouse = true;
                self.term.set_private_mode(PrivateMode::Named(NamedPrivateMode::ReportMouseClicks));
            }
            PrivateMode::Named(NamedPrivateMode::ReportMouseClicks
                | NamedPrivateMode::ReportCellMouseMotion
                | NamedPrivateMode::ReportAllMouseMotion) => {
                self.state.x10_mouse = false;
                self.term.set_private_mode(mode);
            }
            // xterm treats UTF-8 and urxvt as permanently reset.
            PrivateMode::Named(NamedPrivateMode::Utf8Mouse) | PrivateMode::Unknown(1015) => {}
            PrivateMode::Unknown(1016) => {
                self.term.unset_private_mode(PrivateMode::Named(NamedPrivateMode::SgrMouse));
                self.state.pixel_mouse = true;
            }
            PrivateMode::Named(NamedPrivateMode::SgrMouse) => {
                self.state.pixel_mouse = false;
                self.term.set_private_mode(mode);
            }
            PrivateMode::Unknown(9001) if self.state.win32.is_some() => self.state.set_win32(Some(true)),
            PrivateMode::Unknown(45) => self.state.reverse_wrap = true,
            PrivateMode::Unknown(1048) => self.save_cursor_position(),
            PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor)
            | PrivateMode::Unknown(47 | 1047) => {
                if self.term.mode().contains(TermMode::ALT_SCREEN) {
                    if saves {
                        self.save_cursor_position();
                    }
                    return;
                }
                if saves {
                    self.remember_cursor_modes();
                }
                self.state.begin_primary_reflow(self.term.grid());
                self.state.primary = Some(Arc::new(SavedRows::capture(self.term.grid())));
                self.state.generation = self.state.generation.wrapping_add(1);
                self.state.original_saved = (!saves).then(|| self.term.grid().saved_cursor.clone());
                self.term.swap_alt();
                if self.state.saved[1].is_none() {
                    // A reconnect can invalidate an inactive alternate cursor.
                    self.term.grid_mut().saved_cursor = Default::default();
                }
            }
            other => self.term.set_private_mode(other),
        }
    }
    fn unset_private_mode(&mut self, mode: PrivateMode) {
        if mode == PrivateMode::Named(NamedPrivateMode::SyncUpdate) {
            self.state.synchronized_update = false;
        }
        if mode == PrivateMode::Named(NamedPrivateMode::ColumnMode) { self.state.scroll_region = None; }
        self.state.interrupt_print();
        let restores = matches!(
            mode,
            PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor)
        );
        match mode {
            // xterm has one active mouse protocol. Any DECRST in this
            // family releases the current one, even with a different id.
            PrivateMode::Unknown(9) | PrivateMode::Named(NamedPrivateMode::ReportMouseClicks
                | NamedPrivateMode::ReportCellMouseMotion
                | NamedPrivateMode::ReportAllMouseMotion) => {
                self.state.x10_mouse = false;
                let active = if self.term.mode().contains(TermMode::MOUSE_MOTION) {
                    NamedPrivateMode::ReportAllMouseMotion
                } else if self.term.mode().contains(TermMode::MOUSE_DRAG) {
                    NamedPrivateMode::ReportCellMouseMotion
                } else {
                    NamedPrivateMode::ReportMouseClicks
                };
                self.term.unset_private_mode(PrivateMode::Named(active));
            }
            // xterm treats UTF-8 and urxvt as permanently reset.
            PrivateMode::Named(NamedPrivateMode::Utf8Mouse) | PrivateMode::Unknown(1015) => {}
            PrivateMode::Unknown(1016) | PrivateMode::Named(NamedPrivateMode::SgrMouse) => {
                self.state.pixel_mouse = false;
                self.term.unset_private_mode(PrivateMode::Named(NamedPrivateMode::SgrMouse));
            }
            PrivateMode::Unknown(9001) if self.state.win32.is_some() => self.state.set_win32(Some(false)),
            PrivateMode::Unknown(45) => self.state.reverse_wrap = false,
            PrivateMode::Unknown(1048) => self.restore_cursor_position(),
            PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor)
            | PrivateMode::Unknown(47 | 1047) => {
                if self.term.mode().contains(TermMode::ALT_SCREEN) {
                    let position = self.term.grid().cursor.point;
                    self.term.swap_alt();
                    self.state.finish_primary_reflow(self.term.grid_mut(), true);
                    if let Some(mut saved) = self.state.original_saved.take() {
                        saved.point.column.0 =
                            saved.point.column.0.min(self.term.grid().columns() - 1);
                        saved.point.line.0 = saved
                            .point
                            .line
                            .0
                            .clamp(0, self.term.grid().screen_lines() as i32 - 1);
                        self.term.grid_mut().saved_cursor = saved;
                    }
                    if !restores {
                        self.term.grid_mut().cursor.point = position;
                        self.term.grid_mut().cursor.input_needs_wrap = false;
                    }
                    self.state.clear();
                }
                if restores {
                    self.restore_cursor_position();
                }
            }
            other => self.term.unset_private_mode(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::engine::TerminalEngine;
    use alacritty_terminal::term::TermMode;
    #[test]
    fn all_full_screen_sequences_capture_primary_at_frame_commit_and_restore_the_correct_cursor() {
        for number in [47, 1047, 1049] {
            let engine = TerminalEngine::new(20, 3, 120);
            engine.feed_bytes(b"line1\r\nline2\r\nline3\r\nline4\r\n");
            engine.feed_bytes(b"\x1b[?2026h");
            engine.feed_bytes(format!("IN-SAME-FRAME\r\n\x1b[?{number}").as_bytes());
            engine.feed_bytes(b"h\x1b[2;3HA");
            assert!(!engine.mode().contains(TermMode::ALT_SCREEN));
            assert!(engine.saved_history().is_none());
            engine.feed_bytes(b"\x1b[?2026l");
            assert!(engine.mode().contains(TermMode::ALT_SCREEN));
            let history = engine.saved_history().unwrap();
            assert!(
                history.rows.iter().any(|(line, _)| line == "IN-SAME-FRAME"),
                "DEC {number}"
            );
            engine.feed_bytes(format!("\x1b[?{number}l").as_bytes());
            let snap = engine.snapshot(false);
            assert!(!snap.alt_screen);
            let expected = if number == 1049 { (0, 2) } else { (3, 1) };
            assert_eq!((snap.cursor_col, snap.cursor_row), expected, "DEC {number}");
        }
    }
    #[test]
    fn legacy_screen_switches_and_1048_preserve_the_primary_saved_cursor() {
        let engine = TerminalEngine::new(20, 4, 10);
        engine.feed_bytes(b"\x1b[2;3H\x1b[?1048h\x1b[1;1H\x1b[?47h\x1b[3;2H\x1b[?47l");
        let snap = engine.snapshot(false);
        assert_eq!((snap.cursor_col, snap.cursor_row), (1, 2));
        engine.feed_bytes(b"\x1b[?1048l");
        let snap = engine.snapshot(false);
        assert_eq!((snap.cursor_col, snap.cursor_row), (2, 1));
    }
}

#[cfg(test)]
mod wide_at_margin {
    use crate::engine::TerminalEngine;
    #[test]
    fn disabled_wrap_keeps_the_final_wide_cell_as_xterm_does() {
        for (chunks, expected) in [
            (vec!["abc中X"], "abc中"),
            (vec!["abc中XYZ"], "abc中"),
            (vec!["abc中文X"], "abc中"),
            (vec!["abc中文", "X"], "abc X"),
            (vec!["abc中\x1b[5GZ"], "abc Z"),
            (vec!["abcd中Z"], "abcdZ"),
        ] {
            let engine = TerminalEngine::new(5, 2, 10);
            engine.feed_bytes(b"\x1b[?7l");
            for chunk in &chunks {
                engine.feed_bytes(chunk.as_bytes());
            }
            let mut inner = engine.inner.lock();
            let recorded = inner.keyboard.output_rows().unwrap();
            assert_eq!(recorded.rows[0].0, expected, "capture {chunks:?}");
            assert_eq!(
                super::super::extract_line_trimmed(inner.term.grid(), 0),
                expected,
                "visible {chunks:?}"
            );
        }
    }
}

#[cfg(test)]
mod conpty_tests {
    use super::super::{TerminalEngine, TerminalSideEvent};

    #[test]
    fn win32_mode_local_only_split_query_disable_reset_and_reconnect() {
        let engine = TerminalEngine::new(80, 24, 100);
        let replies = || engine.drain_side_events().into_iter().filter_map(|ev| match ev {
            TerminalSideEvent::PtyWrite(reply) => Some(reply),
            _ => None,
        }).collect::<Vec<_>>();
        engine.feed_bytes(b"\x1b[?9001h\x1b[?9001$p");
        assert_eq!(engine.win32_epoch(),None);
        assert_eq!(replies(), ["\x1b[?9001;0$y"]);
        engine.inner.lock().screen_switch.set_win32(Some(false));
        for byte in b"\x1b[?9001$p\x1b[?1;9001h\x1b[?9001$p" {
            engine.feed_bytes(&[*byte]);
        }
        let epoch=engine.win32_epoch().unwrap();
        assert_eq!(replies(), ["\x1b[?9001;2$y","\x1b[?9001;1$y"]);
        engine.feed_bytes(b"\x1b[?9001l");
        assert_eq!(engine.win32_epoch(),None);
        engine.feed_bytes(b"\x1b[?9001h");
        assert_ne!(engine.win32_epoch().unwrap(),epoch);
        engine.feed_bytes(b"\x1bc");
        assert_eq!(engine.win32_epoch(),None);
        engine.feed_bytes(b"\x1b[?9001h");
        engine.prepare_reconnect();
        assert_eq!(engine.win32_epoch(),None);
        engine.feed_bytes(b"\x1b[?9001h");
        assert!(engine.win32_epoch().is_some());
    }
}

#[cfg(test)]
#[path = "pixel_mouse_tests.rs"]
mod pixel_mouse_tests;

#[cfg(test)]
#[path = "reverse_wrap_tests.rs"]
mod reverse_wrap_tests;

#[cfg(test)]
#[path="erase_selection_tests.rs"]
mod erase_selection_tests;

#[cfg(test)]
mod tab_stop_tests;

#[cfg(test)]
mod vertical_margin_tests;

#[cfg(test)]
mod line_feed_tests;

#[cfg(test)]
mod saved_cursor_tests;

#[cfg(test)]
mod grapheme_tests;
