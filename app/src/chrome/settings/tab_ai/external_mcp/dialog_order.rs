use super::*;
use std::{cell::RefCell, rc::Rc};

/// Only controls actually rendered this frame participate. A code sample may
/// have two actions (reveal and copy) that both scroll the same row into view.
#[derive(Default)]
pub(super) struct TabOrder {
    pub(super) controls: Vec<FocusHandle>,
    bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
}

impl TabOrder {
    pub(super) fn rows(&mut self, body: Div, controls: Vec<FocusHandle>) -> Div {
        let first = self.controls.len();
        self.controls.extend(controls);
        let end = self.controls.len();
        self.bounds.borrow_mut().resize(end, None);
        let layout = self.bounds.clone();
        body.on_children_prepainted(move |bounds, _, _| {
            // Dividers alternate with settings.
            for (row, slot) in bounds
                .iter()
                .step_by(2)
                .zip(&mut layout.borrow_mut()[first..end])
            {
                *slot = Some(*row);
            }
        })
    }

    pub(super) fn row(&mut self, body: Div, controls: &[FocusHandle]) -> Div {
        let first = self.controls.len();
        self.controls.extend_from_slice(controls);
        let end = self.controls.len();
        self.bounds.borrow_mut().resize(end, None);
        let layout = self.bounds.clone();
        body.on_children_prepainted(move |bounds, _, _| {
            layout.borrow_mut()[first..end].fill(bounds.first().copied());
        })
    }

    pub(super) fn attach(
        self,
        base: NcDialog,
        scroll: &ScrollHandle,
        dismiss: &FocusHandle,
        close: &FocusHandle,
        cx: &mut Context<SettingsWindowView>,
    ) -> NcDialog {
        let mut order = self.controls;
        order.extend([close.clone(), dismiss.clone()]);
        let rows = self.bounds;
        let scroll = scroll.clone();
        base.track_body_scroll(&scroll).confirm_keyboard(
            dismiss,
            cx.listener(move |view, event: &KeyDownEvent, w, cx| {
                let key = &event.keystroke;
                if view.open_select_id.is_some()
                    || key.key != "tab"
                    || key.modifiers.control
                    || key.modifiers.platform
                    || key.modifiers.alt
                {
                    return;
                }
                let n = order.len();
                let next = match (
                    order.iter().position(|h| h.is_focused(w)),
                    key.modifiers.shift,
                ) {
                    (Some(i), true) => (i + n - 1) % n,
                    (Some(i), false) => (i + 1) % n,
                    (None, true) => n - 1,
                    (None, false) => 0,
                };
                w.focus(&order[next], cx);
                if let Some(Some(row)) = rows.borrow().get(next) {
                    let pane = scroll.bounds();
                    if row.top() < pane.top() || row.bottom() > pane.bottom() {
                        let y = scroll.offset().y + pane.center().y - row.center().y;
                        scroll.set_offset(point(px(0.), y.clamp(-scroll.max_offset().y, px(0.))));
                    }
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }
}
