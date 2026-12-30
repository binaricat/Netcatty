//! ZLE forces an automatic wrap by writing a space, then CR + EL 0 erases
//! the provisional cell. xterm drops isWrapped at that point. Keep only
//! the boundary for an already verified shell draft, never for copy/search.
use super::{Flags, Handler, LineClearMode, State};
use alacritty_terminal::{grid::Dimensions, index::Line};

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Space,
    Returned,
}

#[derive(Default)]
pub(super) struct Draft {
    origin: i64,
    // completion_line accepts at most 64 boundaries. No typed text retained.
    breaks: u64,
    stage: Stage,
}

impl State {
    pub(in crate::engine) fn begin_completion(&mut self, line: Line) {
        self.draft = Some(Draft {
            origin: self.search_top + i64::from(line.0),
            ..Default::default()
        });
    }

    pub(in crate::engine) fn reset_completion(&mut self) {
        self.draft = None;
    }

    pub(in crate::engine) fn completion_continues(&self, start: i32, row: i32) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            draft.origin == self.search_top + i64::from(start)
                && (0..64).contains(&(row - start))
                && draft.breaks & (1u64 << (row - start)) != 0
        })
    }

    pub(super) fn completion_space(&mut self, wrapped: bool) {
        if let Some(draft) = &mut self.draft {
            draft.stage = if wrapped { Stage::Space } else { Stage::Idle };
        }
    }

    pub(super) fn completion_return(&mut self) {
        if let Some(draft) = &mut self.draft {
            draft.stage = match draft.stage {
                Stage::Space => Stage::Returned,
                _ => Stage::Idle,
            };
        }
    }
}

impl Handler<'_> {
    pub(super) fn completion_erase(&mut self, mode: &LineClearMode) {
        let Some(draft) = &mut self.state.draft else {
            return;
        };
        let returned = matches!(std::mem::take(&mut draft.stage), Stage::Returned);
        let grid = self.term.grid();
        let cursor = grid.cursor.point;
        if !matches!(mode, LineClearMode::All)
            && !(matches!(mode, LineClearMode::Right) && cursor.column.0 == 0)
        {
            return;
        }
        let previous = cursor.line - 1usize;
        let boundary = self.state.search_top + i64::from(previous.0) - draft.origin;
        if !(0..64).contains(&boundary) {
            return;
        }
        let bit = 1u64 << boundary;
        draft.breaks &= !bit;
        if returned
            && matches!(mode, LineClearMode::Right)
            && previous >= grid.topmost_line()
            && grid[previous][grid.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
        {
            draft.breaks |= bit;
        }
    }
}

#[cfg(test)]
#[path = "completion_tests.rs"]
mod tests;
