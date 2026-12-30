//! Dialog boundaries are declared by the source. Drawers restore focus but
//! only modal layers limit sequential keyboard navigation.
use super::*;
use std::sync::Arc;

#[derive(Clone, Default)]
pub(super) struct Scope {
    pub(super) dialog: Option<usize>,
    pub(super) modal: Option<usize>,
    popup_anchor: Option<Arc<str>>,
}

pub(super) struct Dialog {
    id: Arc<str>,
    pub(super) modal: Option<usize>,
    pub(super) path: PaintPath,
    origin: Option<WeakFocusHandle>,
}

impl Order {
    // Nesting follows the actual render walk, including early returns.
    pub(in super::super) fn enter<'a>(&'a self, node: &Node) -> impl Drop + 'a {
        struct Guard<'a> {
            order: &'a Order,
            previous: Option<Scope>,
        }
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.order.path.borrow_mut().pop();
                if let Some(previous) = self.previous.take() {
                    self.order.scope.replace(previous);
                }
            }
        }
        let mut guard = Guard {
            order: self,
            previous: None,
        };
        let ordinal = self.ordinal.get();
        self.ordinal.set(ordinal + 1);
        self.path
            .borrow_mut()
            .push((super::super::stacking::rank(node), ordinal));
        let layout = &node.props["layout"];
        if node.kind != "Popover" && layout["dialog"] != true {
            return guard;
        }
        let mut scope = self.scope.borrow_mut();
        guard.previous = Some(scope.clone());
        if node.kind == "Popover" {
            scope.popup_anchor = node.props["anchor"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(Arc::from);
        } else {
            let mut dialogs = self.dialogs.borrow_mut();
            let index = dialogs.len();
            scope.dialog = Some(index);
            if layout["modal"] == true {
                scope.modal = Some(index);
            }
            dialogs.push(Dialog {
                id: node.id.clone(),
                modal: scope.modal,
                path: self.path.borrow().clone(),
                origin: None,
            });
        }
        guard
    }
}

impl Frame {
    // A non-modal tool can move a text selection while its own controls
    // have keyboard focus. Share highlight visibility only with the opener,
    // never across a modal boundary. Store indices in this frame, not handles
    // or callbacks from a previous frame. The field holds a weak handle.
    fn selection_target(&self, w: &Window) -> Option<(usize, usize)> {
        if self.dialogs.is_empty() {
            return None;
        }
        let target = self.stops.iter().position(|s| s.focus.is_focused(w))?;
        let scope = &self.stops[target].scope;
        let dialog = scope.dialog?;
        if scope.modal == Some(dialog) || scope.modal != self.modal {
            return None;
        }
        let origin = self.dialogs[dialog].origin.as_ref()?;
        let opener = self.stops.iter().position(|s| {
            s.field.is_some() && s.scope.modal == scope.modal && s.focus == *origin
        })?;
        Some((opener, target))
    }

    pub(super) fn reconcile_selection(&mut self, old: &Self, w: &Window, cx: &mut App) {
        self.selection_pair = self.selection_target(w);
        if let Some((from, to)) = old.selection_pair {
            if let Some((next, target)) = self.selection_pair {
                if self.stops[next].focus == old.stops[from].focus
                    && self.stops[target].focus == old.stops[to].focus
                {
                    return;
                }
            }
            if let Some(field) = &old.stops[from].field {
                field(FieldAction::SelectionFocus(None), cx);
            }
        }
        if let Some((from, to)) = self.selection_pair {
            if let Some(field) = &self.stops[from].field {
                field(
                    FieldAction::SelectionFocus(Some(self.stops[to].focus.clone())),
                    cx,
                );
            }
        }
    }

    fn first_in(&self, dialog: usize) -> Option<&FocusHandle> {
        self.stops
            .iter()
            .filter(|s| s.scope.dialog == Some(dialog) && (s.autofocus || s.index >= 0))
            .min_by_key(|s| !s.autofocus)
            .map(|s| &s.focus)
    }

    // A control can disable itself after activation. Preserve its sequential
    // navigation position without keeping its handle, events or editor alive.
    // The page owns focus until the next Tab, just as the document does in
    // the browser. Use the new sibling order, even when a list shrank.
    pub(super) fn resume_page_focus(
        &mut self,
        old: &Self,
        disabled: Vec<Disabled>,
        w: &Window,
    ) -> Option<FocusHandle> {
        if !w.is_window_active() {
            return None;
        }
        let source = old.stops.iter().find(|s| s.focus.is_focused(w))?;
        let id = source.id.as_ref()?;
        let Some(place) = disabled
            .into_iter()
            .find(|d| &d.id == id && d.scope.modal == self.modal)
        else {
            // A focused inline action can remove itself (for example, closing
            // a log pane). Keep page shortcuts alive without focusing a sibling.
            // Dialogs and popups have their own opener restoration below.
            if old.dialogs.is_empty()
                && self.dialogs.is_empty()
                && old.popup.is_none()
                && self.popup.is_none()
                && !self.stops.iter().any(|s| s.focus == source.focus)
            {
                return self
                    .stops
                    .last()
                    .filter(|s| s.id.is_none())
                    .map(|s| s.focus.clone());
            }
            return None;
        };
        // set_root runs once, after the render walk. Some embedded test
        // surfaces have no page handle and keep their normal fallback.
        if self.stops.last()?.id.is_some() {
            return None;
        }
        let mut root = self.stops.pop()?;
        let focus = root.focus.clone();
        root.id = Some(place.id);
        root.scope = place.scope;
        root.index = place.index;
        self.stops.insert(place.at, root);
        Some(focus)
    }

    pub(super) fn reconcile_dialogs(
        &mut self,
        old: &Self,
        resume: Option<&FocusHandle>,
        w: &mut Window,
        cx: &mut App,
    ) {
        if resume.is_none()
            && self.dialogs.is_empty()
            && old.dialogs.is_empty()
            && old.popup.is_none()
        {
            return;
        }
        let source = old.stops.iter().find(|s| s.focus.is_focused(w));
        // A menu selection can unmount its own button, either in the same
        // render as opening a dialog or one render earlier. Only a surviving
        // trigger of that exact popup is eligible to receive focus.
        let popup_trigger = source.and_then(|item| {
            let id = item.scope.popup_anchor.as_deref()?;
            let trigger = old.stops.iter().find(|s| s.anchor.as_deref() == Some(id))?;
            (self.stops.iter().any(|s| s.focus == trigger.focus)
                && !self.stops.iter().any(|s| s.focus == item.focus))
            .then(|| trigger.focus.clone())
        });
        // Persist only a weak return address, never an old frame or handler.
        // A background update cannot save focus from a different surface.
        let mut opening: Option<usize> = None;
        for i in 0..self.dialogs.len() {
            let id = &self.dialogs[i].id;
            if let Some(prior) = old.dialogs.iter().position(|d| &d.id == id) {
                // A covered dialog can close while the top one stays open.
                // Retarget through any disappearing ancestors while the old
                // frame still knows which controls opened them.
                self.dialogs[i].origin = self.return_target(old, prior).map(FocusHandle::downgrade);
            } else if let Some(source) = source {
                // Replacing a dialog in the same commit also removes the
                // control that opened the next one. Inherit the closest
                // surviving opener, without retaining either dialog.
                let origin = match source.scope.dialog {
                    _ if popup_trigger.is_some() => {
                        popup_trigger.as_ref().map(FocusHandle::downgrade)
                    }
                    Some(parent)
                        if self.dialogs[i].modal != self.modal
                            || !self.stops.iter().any(|s| s.focus == source.focus) =>
                    {
                        self.return_target(old, parent).map(FocusHandle::downgrade)
                    }
                    _ => Some(source.focus.downgrade()),
                };
                self.dialogs[i].origin = origin;
                if self.dialogs[i].modal == self.modal
                    && opening.is_none_or(|old| self.dialogs[i].path > self.dialogs[old].path)
                {
                    opening = Some(i);
                }
            }
        }
        let Some(source) = source.filter(|_| w.is_window_active()) else {
            return;
        };
        let target = if let Some(dialog) = opening {
            self.first_in(dialog)
        } else if popup_trigger.is_some() {
            popup_trigger.as_ref()
        } else if let Some(root) = resume {
            if source.focus == *root {
                return;
            }
            Some(root)
        } else if let Some(index) = source
            .scope
            .dialog
            .filter(|_| !self.stops.iter().any(|s| s.focus == source.focus))
        {
            let prior = &old.dialogs[index];
            if let Some(current) = self.dialogs.iter().position(|d| d.id == prior.id) {
                // The same dialog changed steps and removed its focused field.
                self.first_in(current)
            } else {
                self.return_target(old, index)
            }
        } else {
            None
        };
        // Closing an overlay may uncover a sibling that did not open it.
        // Never restore to its background while a different modal is visible.
        let active = |f: &FocusHandle| {
            self.modal.is_none()
                || self
                    .stops
                    .iter()
                    .any(|s| s.focus == *f && s.scope.modal == self.modal)
        };
        let target = target.filter(|f| active(f)).or_else(|| {
            self.modal
                .filter(|_| !active(&source.focus))
                .and_then(|i| self.first_in(i))
        });
        let Some(target) = target else { return };
        let source = source.focus.clone();
        let target = target.downgrade();
        w.defer(cx, move |w, cx| {
            if w.is_window_active() && source.is_focused(w) {
                if let Some(target) = target.upgrade().filter(|f| f.is_rendered(w)) {
                    w.focus(&target, cx);
                }
            }
        });
    }

    // If multiple nested dialogs close in one commit, walk back through
    // their openers. Never jump to an unrelated or disabled button.
    fn return_target(&self, old: &Self, mut index: usize) -> Option<&FocusHandle> {
        for _ in 0..old.dialogs.len() {
            let origin = old.dialogs[index].origin.as_ref()?;
            if let Some(stop) = self.stops.iter().find(|s| &s.focus == origin) {
                return Some(&stop.focus);
            }
            index = old
                .stops
                .iter()
                .find(|s| &s.focus == origin)?
                .scope
                .dialog?;
        }
        None
    }
}
