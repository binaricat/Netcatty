//! Keep the compact desktop action list inside the window and give its
//! enabled controls the same keyboard order as the Radix popover.
use super::*;
use std::cell::RefCell;

#[derive(Clone, Default)]
pub(super) struct OverflowState {
    folder_controls: Rc<RefCell<Vec<[FocusHandle; 3]>>>,
    handles: Rc<RefCell<HashMap<&'static str, FocusHandle>>>,
    pub(super) scroll: ScrollHandle,
}

impl OverflowState {
    pub(super) fn handle(&self, name: &'static str, cx: &App) -> FocusHandle {
        self.handles
            .borrow_mut()
            .entry(name)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    // Changing the access mode assigns a new RDP device ID. Keep keyboard
    // focus on the same row without retaining handles for obsolete IDs.
    pub(super) fn folder_controls(&self, row: usize, cx: &App) -> [FocusHandle; 3] {
        let mut controls = self.folder_controls.borrow_mut();
        while controls.len() <= row {
            controls.push(std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
        }
        controls[row].clone()
    }

    pub(super) fn trigger(&self, cx: &App) -> FocusHandle {
        self.handle("rd-overflow-btn", cx)
    }
}

#[derive(IntoElement)]
pub(super) struct OverflowList {
    pub(super) menu: RemoteDesktopToolbarPopover,
    pub(super) body: Div,
    pub(super) scroll: ScrollHandle,
    pub(super) controls: Vec<(FocusHandle, usize)>,
    pub(super) triggers: Rc<RefCell<HashMap<RemoteDesktopToolbarPopover, Bounds<Pixels>>>>,
}

struct OverflowBindings;
impl Global for OverflowBindings {}

impl RenderOnce for OverflowList {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        const KEYS: &str = "DesktopOverflowControls";
        if !cx.has_global::<OverflowBindings>() {
            cx.bind_keys(
                ["tab", "shift-tab", "space", "enter", "escape"]
                    .map(|key| KeyBinding::new(key, NoAction, Some(KEYS))),
            );
            cx.bind_keys(
                ["tab", "shift-tab"]
                    .map(|key| KeyBinding::new(key, NoAction, Some("DesktopMenuTrigger"))),
            );
            cx.bind_keys(
                ["up", "down"].map(|key| KeyBinding::new(key, NoAction, Some("DesktopResolution"))),
            );
            cx.set_global(OverflowBindings);
        }
        let top = self
            .triggers
            .borrow()
            .get(&self.menu)
            .map(|rect| rect.bottom())
            .unwrap_or(px(TERMINAL_TOPBAR_HEIGHT));
        let available = super::popover_display::available_height(w, top);
        let order = self.controls;
        let folders = self.menu == RemoteDesktopToolbarPopover::SharedFolders;
        // Folder rows have their own viewport below the fixed Add button.
        // Only short windows also need the whole popover to scroll.
        let scroll = if folders {
            w.use_keyed_state("rd-folder-outer", cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone()
        } else {
            self.scroll.clone()
        };
        let panel = scroll.clone();
        let id = if self.menu != RemoteDesktopToolbarPopover::Overflow {
            "rd-toolbar-scroll"
        } else {
            "rd-overflow-scroll"
        };
        let list = self
            .body
            .id(id)
            .key_context(KEYS)
            .debug_selector(move || id.into())
            .max_h(available)
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .capture_key_down(move |event, w, cx| {
                let key = &event.keystroke;
                if key.key != "tab"
                    || key.modifiers.alt
                    || key.modifiers.control
                    || key.modifiers.platform
                {
                    return;
                }
                let Some(current) = order.iter().position(|(h, _)| h.is_focused(w)) else {
                    return;
                };
                let next = if key.modifiers.shift {
                    (current + order.len() - 1) % order.len()
                } else {
                    (current + 1) % order.len()
                };
                let (handle, row) = &order[next];
                w.focus(handle, cx);
                if folders {
                    panel.scroll_to_item(usize::from(*row > 0));
                    if let Some(index) = row.checked_sub(1) {
                        self.scroll.scroll_to_item(index);
                    }
                } else {
                    self.scroll.scroll_to_item(*row);
                }
                w.prevent_default();
                cx.stop_propagation();
                w.refresh();
            });
        use gpui_kit::component::scroll::Scrollbar;
        div()
            .relative()
            .flex()
            .flex_col()
            .child(list)
            .child(Scrollbar::vertical(&scroll))
    }
}
