//! Textareas exchange UTF-16 positions with the worker. Keep native ranges
//! in bytes and never hold a copy of the document or of a focused control.
use super::*;
use gpui_kit::base::input::{RopeExt, TextDecoration};
use std::sync::{Arc, Weak as WeakProps};

const LIMIT: usize = 131_072;

fn positions<M: InputModeKind>(state: &InputBaseState<M>) -> (usize, usize) {
    let range = state.selected_range();
    let text = state.text();
    (
        text.offset_to_offset_utf16(range.start).min(LIMIT),
        text.offset_to_offset_utf16(range.end).min(LIMIT),
    )
}

pub(super) fn annotate<M: InputModeKind>(state: &InputBaseState<M>, event: &mut Value) {
    let (start, end) = positions(state);
    event["selectionStart"] = json!(start);
    event["selectionEnd"] = json!(end);
}

#[derive(Default)]
pub(super) struct Binding {
    request: Cell<u64>,
    unwrapped: Cell<bool>,
    painted: RefCell<WeakProps<Value>>,
    scroll: Rc<Cell<Point<Pixels>>>,
    watch: RefCell<Option<Subscription>>,
}

impl Binding {
    pub(super) fn present(
        &self,
        input: &Entity<TextareaState>,
        node: &Node,
        current: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let off = node.props["softWrap"] == false;
        if self.unwrapped.replace(off) != off {
            input.update(cx, |s, cx| s.set_soft_wrap(!off, window, cx));
        }
        // Ranges automatically track local edits until the matching controlled
        // value arrives. Do not walk the list on caret blinks or retain a
        // second copy of a large document.
        let state = input.read(cx);
        let props = Arc::downgrade(&node.props);
        if !current || state.is_composing() {
            self.painted.take();
            return;
        }
        if self.painted.borrow().ptr_eq(&props) {
            return;
        }
        self.painted.replace(props);
        let entries = node.props["decorations"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if entries.is_empty() && state.decorations().is_empty() {
            return;
        }
        let text = state.text();
        let items = entries
            .iter()
            .take(512)
            .filter_map(|part| {
                let a = text.offset_utf16_to_offset(part["start"].as_u64()? as usize);
                let b = text.offset_utf16_to_offset(part["end"].as_u64()? as usize);
                let color = u32::try_from(part["colorRgba"].as_u64()?).ok()?;
                (a < b).then(|| {
                    TextDecoration::new(
                        a..b,
                        HighlightStyle {
                            color: Some(rgba(color).into()),
                            ..Default::default()
                        },
                    )
                })
            })
            .collect();
        input.update(cx, |s, cx| s.set_decorations(items, cx));
    }

    pub(super) fn sync<M: InputModeKind>(
        &self,
        input: &Entity<InputBaseState<M>>,
        node: &Node,
        disabled: bool,
        current: bool,
        send: &SendEvent,
        window: &mut Window,
        cx: &mut App,
    ) {
        // GPUI clamps scrolling during layout. Sample only after it has
        // finished, using weak ownership across the frame boundary.
        if !disabled && listens(node, "scroll") {
            let weak = input.downgrade();
            let last = Rc::downgrade(&self.scroll);
            let dispatch = send.clone();
            window.defer(cx, move |w,cx| {
                let (Some(input),Some(last)) = (weak.upgrade(),last.upgrade()) else {return};
                let state=input.read(cx);
                if !Focusable::focus_handle(state, cx).is_rendered(w) { return; }
                let offset=state.scroll_offset();
                if last.replace(offset)!=offset {
                    dispatch(json!({"type":"scroll","scrollTop": -offset.y.as_f32(), "scrollLeft": -offset.x.as_f32()}),cx);
                }
            });
        }
        let mut watch = self.watch.borrow_mut();
        if disabled || !listens(node, "select") {
            watch.take();
        } else if watch.is_none() {
            let dispatch = send.clone();
            let mut previous = positions(input.read(cx));
            *watch = Some(window.observe(input, cx, move |input, w, cx| {
                let state = input.read(cx);
                if state.is_composing() || !Focusable::focus_handle(state, cx).is_rendered(w) {
                    return;
                }
                let next = positions(state);
                if next != previous {
                    previous = next;
                    dispatch(
                        json!({"type":"select","selectionStart":next.0,"selectionEnd":next.1}),
                        cx,
                    );
                }
            }));
        }
        let props = &node.props;
        let Some(receipt) = props["selectionRequest"].as_u64() else {
            return;
        };
        // Consume stale commands as well. Do not overwrite a more recent
        // user edit or move the caret after a candidate has been accepted.
        if receipt == self.request.replace(receipt)
            || disabled
            || !current
            || input.read(cx).is_composing()
        {
            return;
        }
        let (Some(start), Some(end)) = (
            props["selectionStart"].as_u64(),
            props["selectionEnd"].as_u64(),
        ) else {
            return;
        };
        let text = input.read(cx).text();
        let a = text.offset_utf16_to_offset(start.min(end) as usize);
        let b = text.offset_utf16_to_offset(end as usize);
        if input.read(cx).selected_range() != (a..b) {
            input.update(cx, |s, cx| s.set_selected_range(a..b, cx));
        }
    }
}

// JS runs in another process. It must declare individual editing keys
// ahead of a press to prevent an extra native newline, tab or caret move.
// Unrelated shortcuts, undo, clipboard and marked text remain native.
#[derive(Clone, Copy)]
pub(super) struct Retained(u16);

impl Retained {
    const KEYS: [&'static str; 11] = [
        "enter",
        "tab",
        "arrowup",
        "arrowdown",
        "ctrl+space",
        "mod+enter",
        "mod+shift+f",
        "alt+shift+f",
        "mod+t",
        "mod+w",
        "mod+f",
    ];

    pub(super) fn from(props: &Value) -> Self {
        let Some(entries) = props.as_array() else {
            return Self(0);
        };
        let mut bits = 0;
        for (i, key) in Self::KEYS.iter().enumerate() {
            if entries.iter().any(|entry| entry.as_str() == Some(key)) {
                bits |= 1 << i;
            }
        }
        Self(bits)
    }

    pub(super) fn contains(self, key: &Keystroke) -> bool {
        let m = key.modifiers;
        let ctrl = m.platform || m.control;
        let index = match (key.key.as_str(), ctrl, m.alt, m.shift) {
            ("enter" | "return", false, false, false) => 0,
            ("tab", false, false, false) => 1,
            ("up", false, false, false) => 2,
            ("down", false, false, false) => 3,
            ("space", true, false, false) if m.control && !m.platform => 4,
            ("enter" | "return", true, false, false) => 5,
            ("f", true, false, true) => 6,
            ("f", false, true, true) => 7,
            ("t", true, false, false) => 8,
            ("w", true, false, false) => 9,
            ("f", true, false, false) => 10,
            _ => return false,
        };
        self.0 & (1 << index) != 0
    }
}

#[cfg(test)]
mod tests;
