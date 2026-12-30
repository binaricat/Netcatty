//! A label default action runs in the worker, after capture and bubble.
//! Honor only a click the current surface actually sent. Never turn a
//! property change into an unconditional focus command.
use super::*;

pub(super) struct Click {
    id: u64,
    source: Option<WeakFocusHandle>,
}

impl Click {
    pub(super) fn new(id: u64, w: &Window, cx: &App) -> Self {
        Self {
            id,
            source: w.focused(cx).map(|f| f.downgrade()),
        }
    }
    fn current(&self, w: &Window, cx: &App) -> bool {
        w.is_window_active() && self.source == w.focused(cx).map(|f| f.downgrade())
    }
}

impl Frame {
    pub(super) fn reconcile_label(&self, old: &Self, ack: u64, w: &mut Window, cx: &mut App) {
        let Some(click) = old.click.take() else {
            return;
        };
        if !click.current(w, cx) {
            return;
        }
        if ack < click.id {
            self.click.set(Some(click));
            return;
        }
        if ack != click.id {
            return;
        }
        let Some(target) = self
            .stops
            .iter()
            .find(|s| s.request == Some(click.id) && s.scope.modal == self.modal)
        else {
            return;
        };
        if !old.stops.iter().any(|s| {
            s.focus == target.focus && s.scope.modal == old.modal && s.request != target.request
        }) {
            return;
        }
        let focus = target.focus.downgrade();
        w.defer(cx, move |w, cx| {
            if click.current(w, cx) {
                if let Some(target) = focus.upgrade().filter(|f| f.is_rendered(w)) {
                    w.focus(&target, cx);
                }
            }
        });
    }
}
