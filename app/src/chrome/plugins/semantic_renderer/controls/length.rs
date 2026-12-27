//! HTML text fields count UTF-16 units. The native caret is a byte offset
//! immediately after the committed insertion. Never discard its suffix.
use super::*;
use gpui_kit::base::input::Rope;
use std::cell::RefCell;
mod filter;
pub(super) use filter::install_filter;

fn fitting_prefix(text: &str, mut space: usize) -> &str {
    for (byte, ch) in text.char_indices() {
        let Some(left) = space.checked_sub(ch.len_utf16()) else {
            return &text[..byte];
        };
        space = left;
    }
    text
}

#[derive(Default)]
pub(super) struct Edits {
    pub(super) edit: controlled_edit::ControlledEdit,
    pub pending: Cell<u64>,
    limit: Cell<Option<usize>>,
    // A rope snapshot shares its unmodified chunks with the native editor.
    // Keep just the last accepted value, never a second undo stack.
    committed: RefCell<Option<Rope>>,
}

impl Edits {
    pub fn sync(&self, limit: Option<usize>, text: &Rope, reset: bool) {
        self.limit.set(limit);
        let mut saved = self.committed.borrow_mut();
        if reset || saved.is_none() {
            *saved = Some(text.clone());
        }
    }

    pub fn finish_composition<M: InputModeKind>(
        &self,
        input: &Entity<InputBaseState<M>>,
        w: &mut Window,
        cx: &mut App,
    ) {
        filter::finish_composition(input, self.limit.get(), w, cx);
    }

    pub fn changed(&self, value: &str) -> bool {
        self.committed
            .borrow()
            .as_ref()
            .is_some_and(|prior| prior != value)
    }

    pub fn commit<M: InputModeKind>(
        &self,
        input: &Entity<InputBaseState<M>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<SharedString> {
        let state = input.read(cx);
        let mut saved = self.committed.borrow_mut();
        // Undo and redo can replay each preedit separately. Their queued
        // notifications all see the same final text, so publish only once.
        if saved.as_ref() == Some(state.text()) {
            return None;
        }
        let value = state.value();
        let over = self.limit.get().filter(|max| value.len() > *max);
        let clipped = over.and_then(|max| {
            let previous = saved.as_ref()?.to_string();
            let (text, caret) = clip(&previous, &value, state.cursor(), max)?;
            Some((previous, text, caret))
        });
        let Some((previous, clipped, caret)) = clipped else {
            *saved = Some(state.text().clone());
            return Some(value);
        };
        let changed = previous != clipped;
        let clipped = SharedString::from(clipped);
        input.update(cx, |s, cx| {
            // Remove the invalid edit from history. Undo of a partial paste
            // must restore the last accepted text, never the oversized draft.
            s.set_value(previous, window, cx);
            if changed {
                s.replace_all(clipped.clone(), window, cx);
            }
            s.set_selected_range(caret..caret, cx);
        });
        *saved = Some(input.read(cx).text().clone());
        changed.then_some(clipped)
    }
}

fn clip(previous: &str, value: &str, cursor: usize, max: usize) -> Option<(String, usize)> {
    if value.len() <= max {
        return None;
    }
    let (before, suffix) = value.split_at(cursor);
    let mut available = max.saturating_sub(suffix.encode_utf16().count());
    for (index, ch) in before.char_indices() {
        if let Some(left) = available.checked_sub(ch.len_utf16()) {
            available = left;
            continue;
        }
        // A controlled value may already be longer than the new limit.
        // Preserve the original text on either side of the edit in that case.
        let mut end = index;
        if previous.encode_utf16().count() > max {
            let original = previous.strip_suffix(suffix).unwrap_or_default();
            let common: usize = original
                .chars()
                .zip(before.chars())
                .take_while(|(a, b)| a == b)
                .map(|(c, _)| c.len_utf8())
                .sum();
            end = end.max(common);
            if end == cursor {
                return None;
            }
        }
        let mut clipped = before[..end].to_owned();
        clipped.push_str(suffix);
        return Some((clipped, end));
    }
    None
}

fn remaining<M: InputModeKind>(state: &InputBaseState<M>, max: usize) -> usize {
    let selected = state.selected_range();
    let value = state.value();
    let kept = value[..selected.start].encode_utf16().count()
        + value[selected.end..].encode_utf16().count();
    max.saturating_sub(kept)
}

// Capture only a user paste directed at the active editable control. The
// plugin sees the resulting value, never the clipboard or its other formats.
// Apply the limit before recording undo so a rejected paste leaves no trace.
pub(super) fn capture_edit_actions<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    limit: Option<usize>,
    w: &mut Window,
    cx: &App,
) {
    use gpui_kit::component::input::{Enter, Paste};
    let focused = Focusable::focus_handle(input.read(cx), cx);
    if !focused.is_focused(w) || !input.read(cx).is_editable() {
        return;
    }
    // The component inserts newlines via an action, bypassing platform
    // text input. Allow submit shortcuts and IME confirmation unchanged.
    if let Some(max) = limit.filter(|_| !input.read(cx).is_single_line()) {
        let weak = input.downgrade();
        let focus = focused.clone();
        w.on_action(
            std::any::TypeId::of::<Enter>(),
            move |action, phase, w, cx| {
                if !phase.capture()
                    || !focus.is_focused(w)
                    || !action.downcast_ref::<Enter>().is_some_and(|e| !e.secondary)
                {
                    return;
                }
                let Some(input) = weak.upgrade() else { return };
                let state = input.read(cx);
                if state.is_editable() && !state.is_composing() && remaining(state, max) == 0 {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            },
        );
    }
    let weak = input.downgrade();
    w.on_action(std::any::TypeId::of::<Paste>(), move |_, phase, w, cx| {
        if !phase.capture() || !focused.is_focused(w) {
            return;
        }
        let Some(input) = weak.upgrade() else {
            return;
        };
        let state = input.read(cx);
        if !state.is_editable() || state.is_composing() {
            return;
        }
        let Some(mut text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if text.contains('\r') {
            text = text.replace("\r\n", "\n").replace('\r', "\n");
        }
        let state = input.read(cx);
        if state.is_single_line() && text.contains('\n') {
            text = text.replace('\n', " ");
        }
        if let Some(limit) = limit {
            text.truncate(fitting_prefix(&text, remaining(state, limit)).len());
        }
        w.prevent_default();
        cx.stop_propagation();
        if !text.is_empty() {
            input.update(cx, |s, cx| s.replace(text, w, cx));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::clip;

    #[test]
    fn committed_edits_keep_the_suffix_and_never_split_a_surrogate_pair() {
        for (previous, value, cursor, max, expected, caret) in [
            ("", "x", 1, 0, "", 0),
            ("abc", "a😀zbc", 6, 4, "abc", 1),
            ("abc", "a😀zbc", 6, 5, "a😀bc", 5),
            ("abc", "ae\u{301}bc", 4, 4, "aebc", 2),
            ("abcdef", "aPASTEef", 6, 6, "aPASef", 4),
            ("abcdef", "abczdef", 4, 2, "abcdef", 3),
        ] {
            assert_eq!(
                clip(previous, value, cursor, max),
                Some((expected.into(), caret))
            );
        }
        assert_eq!(clip("abcdef", "abcef", 3, 2), None);
        assert_eq!(clip("a", "a🌱", 5, 3), None);
    }
}
