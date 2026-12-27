//! Enforce the limit before the native editor records the transaction. A
//! rejected keystroke must leave both Undo and Redo untouched. Preedit may
//! exceed the limit until the IME commits (insertText or unmarkText).
use super::{fitting_prefix, InputBaseState, InputModeKind};
use gpui_kit::*;
use std::ops::Range;

pub(crate) fn install_filter<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    limit: Option<usize>,
    window: &mut Window,
    cx: &App,
) {
    let Some(limit) = limit else { return };
    let state = input.read(cx);
    let focus = Focusable::focus_handle(state, cx);
    if !focus.is_focused(window) || !state.is_editable() {
        return;
    }
    // GPUI uses the last handler painted for the focused control. Keep
    // native selection and caret geometry, including after a resize.
    let bounds = state.text_bounds().unwrap_or_else(|| state.input_bounds());
    let inner = ElementInputHandler::new(bounds, input.clone());
    window.handle_input(&focus, Limited { inner, limit }, cx);
}

// Losing focus can be the final platform notification. Finish the same
// transaction as an explicit unmark, including UTF-16 limits and undo.
pub(crate) fn finish_composition<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    limit: Option<usize>,
    w: &mut Window,
    cx: &mut App,
) {
    let state = input.read(cx);
    if !state.is_editable() || !state.is_composing() {
        return;
    }
    if let Some(limit) = limit {
        let inner = ElementInputHandler::new(state.input_bounds(), input.clone());
        Limited { inner, limit }.unmark_text(w, cx);
    } else {
        input.update(cx, |s, cx| s.unmark_text(w, cx));
    }
    // GPUI switches fields within a single NSView. AppKit therefore does
    // not see a first-responder change when we commit on blur. Finish the
    // old platform composition before the new field receives a key.
    #[cfg(target_os = "macos")]
    discard_marked_text(w);
}

#[cfg(target_os = "macos")]
fn discard_marked_text(w: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: The handle borrows the live GPUI view on the UI thread.
    // Use only this window's input context, never the global current one.
    let view: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    if view.window().is_some_and(|window| window.isKeyWindow()) {
        if let Some(context) = view.inputContext() {
            context.discardMarkedText();
        }
    }
}

struct Limited<H> {
    inner: H,
    limit: usize,
}

impl<H: InputHandler> Limited<H> {
    fn available(&mut self, range: &Range<usize>, w: &mut Window, cx: &mut App) -> usize {
        let len = self.inner.text_length_utf16(w, cx).unwrap_or_default();
        let removed = range.end.min(len).saturating_sub(range.start);
        self.limit.saturating_sub(len - removed)
    }
}

impl<H: InputHandler> InputHandler for Limited<H> {
    fn replace_text_in_range(
        &mut self,
        replacement: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut App,
    ) {
        let marked = self.inner.marked_text_range(w, cx);
        let range = replacement
            .clone()
            .or_else(|| marked.clone())
            .or_else(|| {
                self.inner
                    .selected_text_range(false, w, cx)
                    .map(|s| s.range)
            })
            .unwrap_or_default();
        let accepted = fitting_prefix(text, self.available(&range, w, cx));
        if !text.is_empty() && accepted.is_empty() && marked.is_none() {
            return;
        }
        self.inner
            .replace_text_in_range(replacement, accepted, w, cx);
    }

    fn unmark_text(&mut self, w: &mut Window, cx: &mut App) {
        if let Some(range) = self.inner.marked_text_range(w, cx) {
            let available = self.available(&range, w, cx);
            if range.len() > available {
                if let Some(text) = self.inner.text_for_range(range.clone(), &mut None, w, cx) {
                    self.inner.replace_text_in_range(
                        Some(range),
                        fitting_prefix(&text, available),
                        w,
                        cx,
                    );
                    return;
                }
            }
        }
        self.inner.unmark_text(w, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .replace_and_mark_text_in_range(range, text, selection, w, cx);
    }

    fn marked_text_range(&mut self, w: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.inner.marked_text_range(w, cx)
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        self.inner.selected_text_range(ignore_disabled, w, cx)
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.inner.text_for_range(range, adjusted, w, cx)
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.inner.bounds_for_range(range, w, cx)
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        self.inner.selection_bounds_for_range(range, w, cx)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        self.inner.character_index_for_point(point, w, cx)
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, w: &mut Window, cx: &mut App) {
        self.inner.set_selected_text_range(range, w, cx);
    }

    fn text_length_utf16(&mut self, w: &mut Window, cx: &mut App) -> Option<usize> {
        self.inner.text_length_utf16(w, cx)
    }

    fn element_bounds(&mut self, w: &mut Window, cx: &mut App) -> Option<Bounds<Pixels>> {
        self.inner.element_bounds(w, cx)
    }

    fn accepts_text_input(&mut self, w: &mut Window, cx: &mut App) -> bool {
        self.inner.accepts_text_input(w, cx)
    }

    fn text_input_editable_range(&mut self, w: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.inner.text_input_editable_range(w, cx)
    }

    fn prefers_ime_for_printable_keys(&mut self, w: &mut Window, cx: &mut App) -> bool {
        self.inner.prefers_ime_for_printable_keys(w, cx)
    }

    fn text_input_configuration(&mut self, w: &mut Window, cx: &mut App) -> TextInputConfiguration {
        self.inner.text_input_configuration(w, cx)
    }
}

#[cfg(test)]
#[path = "filter_tests.rs"]
mod tests;
