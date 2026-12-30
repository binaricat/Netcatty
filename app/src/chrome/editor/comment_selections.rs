//! GPUI exposes only the active range. Track selections created by the editor
//! and restore the cursors after GPUI replays a compound comment edit.
use super::*;
use netcatty_editor_core::scope_edits::{rebase, Edit};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

type Span = Range<usize>;

#[derive(Default)]
pub(super) struct Selections {
    active: Vec<Span>,
    history: VecDeque<Snapshot>,
}
struct Snapshot {
    from: u64,
    to: u64,
    before: Vec<Span>,
    after: Vec<Span>,
}
fn fingerprint(text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    hash.finish()
}

impl Selections {
    pub(super) fn mouse_down(&mut self, editor: &EditorState, event: &MouseDownEvent) {
        if event.button == MouseButton::Left && event.modifiers == Modifiers::alt() {
            if let Some(gpui_kit::base::input::InputHitArea::Text { offset, .. }) =
                editor.hit_test(event.position).map(|h| h.area)
            {
                let active = editor.selected_range();
                if !self
                    .current(active.clone())
                    .iter()
                    .any(|r| r.start <= offset && offset <= r.end)
                {
                    self.add(active, offset..offset);
                }
                return;
            }
        }
        self.clear();
    }

    pub(super) fn clear(&mut self) {
        self.active.clear()
    }
    pub(super) fn set(&mut self, ranges: Vec<Span>) {
        self.active = ranges
    }
    pub(super) fn add(&mut self, previous: Span, next: Span) {
        if previous == next {
            return;
        }
        if self.active.first() != Some(&previous) {
            self.active = vec![previous]
        }
        if !self.active.contains(&next) {
            self.active.push(next);
        }
    }
    pub(super) fn matches(&self, active: &Span, ranges: &[Span]) -> bool {
        if self.active.first() == Some(active) {
            self.active == ranges
        } else {
            ranges == std::slice::from_ref(active)
        }
    }
    pub(super) fn current(&self, active: Span) -> Vec<Span> {
        if self.active.first() == Some(&active) {
            self.active.clone()
        } else {
            vec![active]
        }
    }
    pub(super) fn record(&mut self, old: &str, new: &str, before: Vec<Span>, after: Vec<Span>) {
        self.active = after.clone();
        if self.history.len() == 64 {
            self.history.pop_front();
        }
        self.history.push_back(Snapshot {
            from: fingerprint(old),
            to: fingerprint(new),
            before,
            after,
        });
    }
    pub(super) fn changed(&mut self, old: &str, new: &str, active: Span, edits: &[Edit]) {
        if self.active.is_empty() {
            return;
        }
        // GPUI collapses each selection to the end of its inserted text. The
        // actual edit batch also covers punctuation, newlines and backspace,
        // which cannot be reconstructed from a shared completion prefix.
        if active.is_empty() && edits.len() > 1 && edits.len() == self.active.len() {
            let mut order: Vec<_> = (0..self.active.len()).collect();
            order.sort_unstable_by_key(|&i| self.active[i].start);
            let matches = order.iter().zip(edits.iter().rev()).all(|(&i, edit)| {
                let range = &self.active[i];
                (range.start == edit.start && range.end == edit.old_end)
                    || (range.is_empty() && edit.new_end == edit.start
                        && (range.start == edit.start || range.start == edit.old_end))
            });
            if matches {
                let mut ranges: Vec<_> = edits.iter().rev().map(|e| e.start..e.old_end).collect();
                if rebase(&mut ranges, edits, old.len(), new.len())
                    && ranges.iter().all(|r| new.is_char_boundary(r.end))
                    && ranges.windows(2).all(|pair| pair[0].end < pair[1].end)
                    && order.iter().zip(&ranges).any(|(&i, r)| i == 0 && r.end == active.end)
                {
                    for (i, range) in order.into_iter().zip(ranges) {
                        self.active[i] = range.end..range.end;
                    }
                    return;
                }
            }
        }
        if self.active.first() != Some(&active) {
            self.active = netcatty_editor_core::word_suggestions::mirrored_typing(
                old,
                new,
                &self.active,
                &active,
            )
            .unwrap_or_default();
        }
    }
}

pub(super) fn restore(state: &mut EditorState, ranges: &[Span], cx: &mut Context<EditorState>) {
    if let Some((first, more)) = ranges.split_first() {
        state.set_selected_range(first.clone(), cx);
        for range in more {
            state.add_selection(range.clone(), cx);
        }
    }
}

pub(super) fn observe_history(key: &str, undo: bool, w: &mut Window, cx: &mut App) {
    let Some(tab) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
    else {
        return;
    };
    if tab.selections.borrow().history.is_empty() || !tab.entity.focus_handle(cx).is_focused(w) {
        return;
    }
    let selections = tab.selections.clone();
    let entity = tab.entity.clone();
    let from = fingerprint(&entity.read(cx).value());
    w.defer(cx, move |_, cx| {
        let value = entity.read(cx).value();
        let to = fingerprint(&value);
        if from == to {
            return;
        }
        let found = selections.borrow().history.iter().rev().find_map(|entry| {
            if undo && entry.to == from && entry.from == to {
                Some(entry.before.clone())
            } else if !undo && entry.from == from && entry.to == to {
                Some(entry.after.clone())
            } else {
                None
            }
        });
        if let Some(ranges) = found {
            if ranges.iter().all(|r| value.get(r.clone()).is_some()) {
                entity.update(cx, |state, cx| restore(state, &ranges, cx));
                selections.borrow_mut().set(ranges);
            }
        }
    })
}

/// Add the logical row above or below each known cursor. GPUI 0.12 exposes
/// only the primary selection; controlling these additions keeps the other
/// ranges available to comment commands. Wrapped rows keep native handling.
pub(super) fn vertical(key: &str, down: bool, w: &mut Window, cx: &mut App) {
    let Some(tab) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
    else {
        return;
    };
    if !tab.entity.focus_handle(cx).is_focused(w) {
        return;
    }
    let selections = tab.selections.clone();
    if tab.last_word_wrap {
        selections.borrow_mut().clear();
        return;
    }
    let entity = tab.entity.clone();
    cx.stop_propagation();
    w.prevent_default();
    entity.update(cx, |s, cx| {
        let mut ranges = selections.borrow().current(s.selected_range());
        let n = ranges.len();
        for i in 0..n {
            let mut pos = s.text().offset_to_position(ranges[i].end);
            if down {
                if pos.line as usize + 1 >= s.text().lines_len() {
                    continue;
                }
                pos.line += 1;
            } else if pos.line > 0 {
                pos.line -= 1;
            } else {
                continue;
            }
            let at = s.text().position_to_offset(&pos);
            if ranges.iter().any(|r| r.start <= at && at <= r.end) {
                continue;
            }
            ranges.push(at..at);
            s.add_selection(at..at, cx);
        }
        selections.borrow_mut().set(ranges);
    });
}
