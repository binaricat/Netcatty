//! Read the live input immediately before changing windows. Moving the cursor,
//! folding and scrolling alone never emit a text-change notification.
use super::*;

impl CodeEditorState {
    pub(crate) fn capture_transfer_view(&mut self, action: &EditorAction, cx: &App) {
        let Some(global) = cx.try_global::<CodeEditorRuntimeGlobal>() else {
            return;
        };
        let (key, content, view) = match action {
            EditorAction::PopOutModal | EditorAction::PromoteModalToTab => {
                let Some(modal) = self.modal.as_mut() else {
                    return;
                };
                (
                    format!("modal-{}", modal.instance_id),
                    &modal.content,
                    &mut modal.view_state,
                )
            }
            EditorAction::PopOutTab(id)
            | EditorAction::PopOutTabFromMenu(id)
            | EditorAction::DockDetachedTab(id) => {
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == *id) else {
                    return;
                };
                (id.clone(), &tab.content, &mut tab.view_state)
            }
            _ => return,
        };
        let Some(binding) = global.tabs.get(&key) else {
            return;
        };
        let input = binding.entity.read(cx);
        if binding.last_content != *content || input.value().as_ref() != content.as_str() {
            return;
        }
        let pos = input.cursor_position();
        let range = input.selected_range();
        let ranges = binding.selections.borrow().current(range.clone());
        *view = Some(EditorViewState {
            cursor_line: pos.line as usize + 1,
            cursor_col: pos.character as usize + 1,
            scroll_x: input.scroll_offset().x.into(),
            scroll_y: input.scroll_y_f64(),
            selection_start: range.start,
            selection_end: range.end,
            selection_reversed: input.is_selection_reversed(),
            extra_selections: ranges.into_iter().skip(1).collect(),
            folded_lines: input
                .display_map()
                .folded_ranges()
                .iter()
                .map(|r| (r.start_line, r.end_line))
                .collect(),
        });
    }
}

pub(super) fn restore(
    view: EditorViewState,
    input: &mut EditorState,
    selections: &RefCell<comment_selections::Selections>,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let pos = Position::new(
        view.cursor_line.saturating_sub(1) as u32,
        view.cursor_col.saturating_sub(1) as u32,
    );
    input.set_cursor_position(pos, window, cx);
    if view.selection_end > view.selection_start || !view.extra_selections.is_empty() {
        input.set_selected_range_with_direction(
            view.selection_start..view.selection_end,
            view.selection_reversed,
            cx,
        );
        let mut ranges = vec![input.selected_range()];
        for range in view.extra_selections {
            input.add_selection(range.clone(), cx);
            ranges.push(range);
        }
        selections.borrow_mut().set(ranges);
    }
    if !view.folded_lines.is_empty() {
        // For large files the first parse is asynchronous. Preserve collapsed
        // ranges until the highlighter provides the full candidate list.
        if input.fold_candidates().is_empty() {
            let ranges = view
                .folded_lines
                .iter()
                .map(|&(a, b)| gpui_kit::base::input::FoldRange::new(a, b))
                .collect();
            input.apply_highlighter_fold_candidates(ranges, cx);
        }
        for (start, _) in view.folded_lines {
            input.set_folded(start, true, cx);
        }
    }
    if view.scroll_x != 0. || view.scroll_y != 0. {
        input.set_scroll_offset(point(px(view.scroll_x), px(view.scroll_y as f32)), cx);
        input.set_scroll_y_f64(-view.scroll_y.abs(), cx);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
impl CodeEditorState {
    pub(crate) fn transfer_input(&self, key: &str, cx: &App) -> Entity<EditorState> {
        cx.global::<CodeEditorRuntimeGlobal>().tabs[key].entity.clone()
    }
}
