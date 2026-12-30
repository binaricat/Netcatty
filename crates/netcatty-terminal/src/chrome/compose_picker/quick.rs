use super::*;
use std::collections::HashMap;
gpui_kit::actions!(compose_quick_menu, [Next, Previous]);
pub(crate) fn bind(cx: &mut App) {
    let scope = Some("NetcattyQuickPins");
    cx.bind_keys([
        KeyBinding::new("tab", Next, scope),
        KeyBinding::new("shift-tab", Previous, scope),
    ]);
}

// The Radix popover loops focus in display order, beginning with the filter.
// Keep stable identities when a pin change redraws the list.
pub(crate) struct QuickNavigation {
    pub filter: FocusHandle,
    pub rows: HashMap<String, FocusHandle>,
    pub scroll: ScrollHandle,
}

impl QuickNavigation {
    pub(crate) fn prepare(
        slot: &mut Option<Self>,
        filter: FocusHandle,
        snippets: &[crate::ComposeSnippet],
        cx: &mut App,
    ) {
        let nav = slot.get_or_insert_with(|| Self {
            filter,
            rows: HashMap::new(),
            scroll: ScrollHandle::new(),
        });
        if nav.rows.len() == snippets.len() && snippets.iter().all(|s| nav.rows.contains_key(&s.id))
        {
            return;
        }
        let mut old = std::mem::take(&mut nav.rows);
        nav.rows = snippets
            .iter()
            .map(|s| {
                let handle = old
                    .remove(&s.id)
                    .unwrap_or_else(|| cx.focus_handle().tab_index(0));
                (s.id.clone(), handle)
            })
            .collect();
    }

    pub(crate) fn traversal(
        &self,
        visible: &[crate::ComposeSnippet],
    ) -> impl FnOnce(Stateful<Div>) -> Stateful<Div> + 'static {
        let buttons: Vec<_> = std::iter::once(self.filter.clone())
            .chain(visible.iter().filter_map(|s| self.rows.get(&s.id).cloned()))
            .collect();
        let scroll = self.scroll.clone();
        let step = Rc::new(move |reverse: bool, w: &mut Window, cx: &mut App| {
            let Some(i) = buttons.iter().position(|b| b.is_focused(w)) else {
                return;
            };
            w.prevent_default();
            cx.stop_propagation();
            let next = if reverse {
                (i + buttons.len() - 1) % buttons.len()
            } else {
                (i + 1) % buttons.len()
            };
            if next > 0 {
                scroll.scroll_to_item(next - 1);
            }
            buttons[next].focus(w, cx);
            w.refresh();
        });
        move |card| {
            let back = step.clone();
            card.key_context("NetcattyQuickPins")
                .on_action(move |_: &Next, w, cx| step(false, w, cx))
                .on_action(move |_: &Previous, w, cx| back(true, w, cx))
        }
    }
}
