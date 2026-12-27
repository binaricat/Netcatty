//! GPUI text services for terminal composition and candidate placement.
use super::*;

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let marked = self.ime.marked_text()?;
        if range.start > range.end {
            return None;
        }
        let utf16: Vec<u16> = marked.encode_utf16().collect();
        let start = range.start.min(utf16.len());
        let end = range.end.min(utf16.len());
        String::from_utf16(&utf16[start..end]).ok()
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.ime.selected_range_utf16(),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.ime.marked_range_utf16()
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.ime.unmark();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(committed) = self.ime.commit_text(text) {
            if self.commit_deferred_key(Some(&committed), window, cx) {
                return;
            }
            self.history_preview = None;
            self.observe_manual_password_text(committed.as_bytes(), cx);
            self.note_completion_input(&committed, cx);
            self.session
                .update(cx, |s, cx| s.send_composition_text(&committed, cx));
        } else if !text.is_empty() {
            // A commit containing only filtered IME artifacts still owns the
            // keystroke. Do not send its ASCII fallback on release.
            self.deferred_key = None;
        }
        cx.defer_in(window, |view, _, _| view.ime.finish_input_turn());
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !new_text.is_empty() {
            self.deferred_key = None;
        }
        self.ime.set_marked_text(new_text, new_selected_range);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Anchor the OS IME candidate popup directly at the terminal cursor cell (incl. ALT_SCREEN).
        let session = self.session.read(cx);
        let snap = session.engine.snapshot(false);
        let metrics = *self.metrics.lock();
        if snap.cursor_row >= metrics.rows || metrics.cols == 0 {
            return None;
        }
        let col = snap.cursor_col.min(metrics.cols - 1);
        if let Some(text) = self.ime.marked_text() {
            return Some(metrics.candidate_bounds(
                col,
                snap.cursor_row,
                text,
                &session.resolved_config(cx),
                window,
            ));
        }
        Some(metrics.cell_bounds(col, snap.cursor_row))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}

// Keep the keydown encoding until WM_CHAR (possibly a different IME glyph)
// or keyup. A Process release need not carry the original VK or modifiers.
pub(super) struct DeferredKey {
    stroke: gpui_kit::Keystroke,
    phase: crate::input::kitty::KeyPhase,
    action: EncodedKeyAction,
}

impl TerminalView {
    pub(super) fn defer_punctuation(
        &mut self,
        stroke: &gpui_kit::Keystroke,
        phase: crate::input::kitty::KeyPhase,
        action: &EncodedKeyAction,
        dead: bool,
    ) -> bool {
        let EncodedKeyAction::Win32 { logical, .. } = action else {
            return false;
        };
        let mods = stroke.modifiers;
        if mods.control
            || mods.alt
            || mods.platform
            || !matches!(logical.as_ref(), [c] if c.is_ascii_punctuation())
        {
            return false;
        }
        if dead {
            // Native dead keys only resolve when the next character arrives.
            self.deferred_key = None;
            return true;
        }
        self.deferred_key = Some(Box::new(DeferredKey {
            stroke: stroke.clone(),
            phase,
            action: action.clone(),
        }));
        true
    }

    pub(super) fn flush_previous_key(
        &mut self,
        key: &gpui_kit::Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(previous) = &self.deferred_key else {
            return;
        };
        let mods = key.modifiers;
        if mods.control || mods.alt || mods.platform {
            self.deferred_key = None;
        } else if !matches!(
            key.key.as_str(),
            "Process" | "process" | "Unidentified" | "unidentified" | "Dead" | "Compose" | "shift"
        ) && key.key != previous.stroke.key
        {
            self.commit_deferred_key(None, window, cx);
        }
    }

    pub(super) fn flush_deferred_release(
        &mut self,
        key: &gpui_kit::Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let mods = key.modifiers;
        if self.deferred_key.is_some()
            && !mods.control
            && !mods.alt
            && !mods.platform
            && !matches!(
                key.key.as_str(),
                "shift" | "control" | "alt" | "platform" | "capslock"
            )
        {
            self.commit_deferred_key(None, window, cx);
        }
    }

    fn commit_deferred_key(
        &mut self,
        text: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pending) = self.deferred_key.take() else {
            return false;
        };
        let EncodedKeyAction::Win32 { logical, epoch, .. } = &pending.action else {
            return false;
        };
        let s = self.session.read(cx);
        if !self.focus_handle.is_focused(window)
            || self.has_ui_blocking_overlay()
            || self.ime.is_composing()
            || s.engine.win32_epoch() != Some(*epoch)
            || s.status != SessionStatus::Connected
            || s.active_prompt.is_some()
            || s.file_upload.is_some()
            || s.osc52_read_prompt.is_some()
            || s.osc8_link_confirm.is_some()
            || s.osc7_setup_open
            || s.osc7337_confirm.is_some()
            || s.zmodem_overwrite.is_some()
        {
            return true;
        }
        if text.is_some_and(|t| t.as_bytes() != logical.as_ref()) {
            // A remapped glyph is a single composition commit. It must
            // never be followed by a release of the original punctuation.
            return false;
        }
        self.history_preview = None;
        self.observe_manual_password_text(logical, cx);
        self.note_completion_input(&String::from_utf8_lossy(logical), cx);
        self.session.update(cx, |s, cx| {
            let pressed = s.send_keyboard_press(&pending.stroke, pending.phase, pending.action, cx);
            s.send_keyboard_release(&pending.stroke, pressed, cx);
        });
        true
    }
}

pub(super) fn remapped_text(stroke: &gpui_kit::Keystroke) -> Option<&str> {
    let mods = stroke.modifiers;
    if mods.control || mods.alt || mods.platform {
        return None;
    }
    let text = stroke.key_char.as_deref()?;
    if text.is_ascii() || text.chars().any(char::is_control) {
        return None;
    }
    match stroke.key.as_bytes() {
        [b'1'..=b'9'] => Some(text),
        [ch] if ch.is_ascii_punctuation() => Some(text),
        b" " | b"space" if !mods.shift => Some(text),
        _ => None,
    }
}
