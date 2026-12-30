//! Pointer selection for read-only log grids. Never interpret terminal mouse
//! modes or forward events from a saved transcript to a session.
use super::{SelectionType, Side, TerminalEngine};

impl TerminalEngine {
    pub fn start_log_selection(
        &self,
        col: usize,
        row: usize,
        right: bool,
        clicks: usize,
        modifiers: gpui_kit::Modifiers,
    ) {
        let (edge, side) = self.pointer_selection_edge(col, row, right);
        if modifiers.shift && self.extend_selection(edge, row, side) {
            return;
        }
        match clicks {
            2 => self.start_selection(SelectionType::Semantic, col, row, Side::Left),
            3 => self.start_selection(SelectionType::Lines, col, row, Side::Left),
            _ => {
                let kind = if modifiers.alt {
                    SelectionType::Block
                } else {
                    SelectionType::Simple
                };
                self.start_selection(kind, edge, row, side);
            }
        }
    }

    pub fn drag_log_selection(&self, col: usize, row: usize, right: bool) {
        let (edge, side) = self.pointer_selection_edge(col, row, right);
        self.update_selection(edge, row, side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_replay_selects_visible_words_lines_and_drag_even_in_mouse_mode() {
        let engine = TerminalEngine::new(40, 5, 40);
        engine.feed_bytes(b"\x1b[?1000h\x1b[31malpha\x1b[m transcript");
        engine.start_log_selection(0, 0, false, 1, Default::default());
        engine.drag_log_selection(5, 0, false);
        assert_eq!(engine.copy_selection(false).as_deref(), Some("alpha"));
        engine.start_log_selection(9, 0, false, 2, Default::default());
        assert_eq!(engine.copy_selection(false).as_deref(), Some("transcript"));
        engine.start_log_selection(9, 0, false, 3, Default::default());
        assert_eq!(
            engine.copy_selection(false).as_deref(),
            Some("alpha transcript")
        );
    }

    #[test]
    fn log_replay_selection_extends_across_wrapped_wide_characters_and_scrollback() {
        let engine = TerminalEngine::new(8, 3, 40);
        engine.feed_bytes("abcdef界z\r\nnext\r\nlast".as_bytes());
        engine.scroll_display(1);
        engine.start_log_selection(0, 0, false, 1, Default::default());
        engine.drag_log_selection(6, 0, true);
        assert_eq!(engine.copy_selection(false).as_deref(), Some("abcdef界"));
        engine.start_log_selection(
            1,
            1,
            false,
            1,
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(engine.copy_selection(false).as_deref(), Some("abcdef界z"));
    }
}
