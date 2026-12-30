//! Cursor Undo is independent of text undo. Never replay ranges from an older
//! document revision, including after a reload or a find/replace edit.
use super::*;
use std::{collections::VecDeque, ops::Range};

struct Locations {
    ranges: Vec<Range<usize>>,
    reversed: bool,
    scroll: Point<Pixels>,
}

#[derive(Default)]
pub(in crate::chrome::editor) struct CursorHistory {
    current: Option<Locations>,
    previous: VecDeque<Locations>,
}

impl CursorHistory {
    pub(in crate::chrome::editor) fn observe(
        entity: &Entity<EditorState>,
        document: String,
        window: &mut Window,
        cx: &mut App,
    ) -> Subscription {
        window.observe(entity, cx, move |state, _, cx| {
            let Some(binding) = cx
                .try_global::<CodeEditorRuntimeGlobal>()
                .and_then(|global| global.tabs.get(&document))
                .filter(|binding| binding.entity == state)
            else {
                return;
            };
            binding
                .cursor_history
                .borrow_mut()
                .record(state.read(cx), &binding.selections.borrow());
        })
    }

    pub(in crate::chrome::editor) fn record(
        &mut self,
        state: &EditorState,
        selections: &comment_selections::Selections,
    ) {
        let active = state.selected_range();
        let reversed = !active.is_empty() && state.is_selection_reversed();
        let scroll = state.scroll_offset();
        if let Some(current) = self.current.as_mut() {
            if current.reversed == reversed && selections.matches(&active, &current.ranges) {
                current.scroll = scroll;
                return;
            }
        }
        let next = Locations {
            ranges: selections.current(active),
            reversed,
            scroll,
        };
        if let Some(last) = self.current.replace(next) {
            if self.previous.len() == 50 {
                self.previous.pop_front();
            }
            self.previous.push_back(last);
        }
    }

    pub(super) fn undo(document: &str, window: &mut Window, cx: &mut App) -> bool {
        let Some(binding) = cx
            .try_global::<CodeEditorRuntimeGlobal>()
            .and_then(|global| global.tabs.get(document))
        else {
            return false;
        };
        let entity = binding.entity.clone();
        if !entity.focus_handle(cx).is_focused(window) {
            return false;
        }
        let selections = binding.selections.clone();
        let mut history = binding.cursor_history.borrow_mut();
        let Some(last) = history.previous.pop_back() else {
            return true;
        };
        let ranges = last.ranges.clone();
        let reversed = last.reversed;
        let scroll = last.scroll;
        history.current = Some(last);
        drop(history);
        selections.borrow_mut().set(ranges.clone());
        entity.update(cx, |state, cx| {
            state.dismiss_completion_overlay(cx);
            state.set_selected_range_with_direction(ranges[0].clone(), reversed, cx);
            for range in ranges.into_iter().skip(1) {
                state.add_selection(range, cx);
            }
            state.set_scroll_offset(scroll, cx);
        });
        true
    }
}
