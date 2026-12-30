use gpui_kit::*;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

pub fn is_context_menu_key(stroke: &Keystroke) -> bool {
    let modifiers = stroke.modifiers;
    !modifiers.control
        && !modifiers.alt
        && !modifiers.platform
        && ((stroke.key == "f10" && modifiers.shift)
            || stroke.key == "menu"
            || stroke.key == "contextmenu")
}

struct MenuBindings;
impl Global for MenuBindings {}

type MenuAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// Focus belongs to one open menu. A submenu or a new dialog can take focus
/// after the item handler runs without an asynchronous restore stealing it back.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuFocus {
    panel: FocusHandle,
    previous: Option<FocusHandle>,
    items: Rc<RefCell<Vec<FocusHandle>>>,
    search: Rc<RefCell<(String, Option<Instant>)>>,
}

impl MenuFocus {
    pub(crate) fn child(cx: &mut App) -> Self {
        Self {
            panel: cx.focus_handle(),
            previous: None,
            items: Default::default(),
            search: Default::default(),
        }
    }

    pub(crate) fn focus_first(&self, window: &mut Window, cx: &mut App) {
        let mut items = self.items.borrow_mut();
        if items.is_empty() {
            items.push(cx.focus_handle());
        }
        items[0].focus(window, cx);
    }

    pub fn open(window: &mut Window, cx: &mut App) -> Self {
        if !cx.has_global::<MenuBindings>() {
            cx.bind_keys(
                ["tab", "shift-tab", "escape", "enter", "space"]
                    .map(|key| KeyBinding::new(key, NoAction, Some("NetcattyContextMenu"))),
            );
            cx.set_global(MenuBindings);
        }
        let previous = window.focused(cx);
        let panel = cx.focus_handle();
        let items = Rc::new(RefCell::new(Vec::new()));
        if window.last_input_was_keyboard() {
            let first = cx.focus_handle();
            first.focus(window, cx);
            items.borrow_mut().push(first);
        } else {
            panel.focus(window, cx);
        }
        Self {
            panel,
            previous,
            items,
            search: Default::default(),
        }
    }

    pub fn restore(&self, window: &mut Window, cx: &mut App) {
        if self.panel.contains_focused(window, cx) || self.panel.is_focused(window) {
            if let Some(previous) = &self.previous {
                previous.focus(window, cx);
            }
        }
    }

    pub(crate) fn restore_after_selection(&self, window: &mut Window, cx: &mut App) {
        let selected = window.focused(cx);
        let previous = self.previous.clone();
        let panel = self.panel.clone();
        self.restore(window, cx);
        window.on_next_frame(move |w, cx| {
            if panel.is_rendered(w) && w.focused(cx) == previous {
                if let Some(item) = selected.filter(|item| item.is_rendered(w)) {
                    item.focus(w, cx);
                }
            }
        });
    }

    pub fn rows(&self) -> MenuRows {
        MenuRows {
            focus: self.clone(),
            items: Vec::new(),
        }
    }
}

struct MenuTarget {
    focus: FocusHandle,
    label: String,
    activate: MenuAction,
    submenu: bool,
}

pub struct MenuRows {
    focus: MenuFocus,
    items: Vec<MenuTarget>,
}

impl MenuRows {
    pub fn item(
        &mut self,
        row: Stateful<Div>,
        label: &str,
        action: MenuAction,
        accent: Hsla,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.click_item(
            row,
            label,
            Rc::new(move |_, w, cx| action(w, cx)),
            false,
            accent,
            cx,
        )
    }

    pub(crate) fn click_item(
        &mut self,
        row: Stateful<Div>,
        label: &str,
        action: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
        submenu: bool,
        accent: Hsla,
        cx: &mut App,
    ) -> Stateful<Div> {
        let index = self.items.len();
        let mut handles = self.focus.items.borrow_mut();
        if index == handles.len() {
            handles.push(cx.focus_handle());
        }
        let handle = handles[index].clone();
        let keyboard = action.clone();
        self.items.push(MenuTarget {
            focus: handle.clone(),
            label: label.to_lowercase(),
            activate: Rc::new(move |w, cx| keyboard(&ClickEvent::default(), w, cx)),
            submenu,
        });
        row.track_focus(&handle)
            .focus(move |style| style.bg(accent))
            .on_mouse_move(move |_, window, cx| {
                if !handle.is_focused(window) {
                    handle.focus(window, cx);
                }
            })
            .on_click(move |ev, window, cx| {
                cx.stop_propagation();
                action(ev, window, cx);
            })
    }

    pub fn panel(
        self,
        panel: Stateful<Div>,
        dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        self.panel_with_back(panel, dismiss, None)
    }

    /// Keep the focused row visible in a menu whose layout also contains non-action children.
    pub fn scrollable_panel(
        self,
        panel: Stateful<Div>,
        dismiss: impl Fn(&mut Window, &mut App) + 'static,
        scroll: ScrollHandle,
        row_indices: Vec<usize>,
    ) -> Stateful<Div> {
        debug_assert_eq!(row_indices.len(), self.items.len());
        self.panel_with_navigation(
            panel.track_scroll(&scroll).overflow_y_scroll(),
            dismiss,
            None,
            Some((scroll, row_indices)),
        )
    }

    pub(crate) fn last_handle(&self) -> Option<FocusHandle> {
        self.items.last().map(|item| item.focus.clone())
    }

    pub(crate) fn panel_with_back(
        self,
        panel: Stateful<Div>,
        dismiss: impl Fn(&mut Window, &mut App) + 'static,
        back: Option<MenuAction>,
    ) -> Stateful<Div> {
        self.panel_with_navigation(panel, dismiss, back, None)
    }

    fn panel_with_navigation(
        self,
        panel: Stateful<Div>,
        dismiss: impl Fn(&mut Window, &mut App) + 'static,
        back: Option<MenuAction>,
        scroll: Option<(ScrollHandle, Vec<usize>)>,
    ) -> Stateful<Div> {
        panel
            .track_focus(&self.focus.panel)
            .key_context("NetcattyContextMenu")
            .on_key_down(move |event, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                let key = &event.keystroke;
                if key.key == "escape" {
                    dismiss(window, cx);
                    return;
                }
                let len = self.items.len();
                if len == 0 {
                    return;
                }
                let current = self
                    .items
                    .iter()
                    .position(|item| item.focus.is_focused(window));
                let next = match key.key.as_str() {
                    "down" => current.map_or(0, |i| (i + 1).min(len - 1)),
                    "up" => current.map_or(len - 1, |i| i.saturating_sub(1)),
                    "home" => 0,
                    "end" => len - 1,
                    "left" => {
                        if let Some(back) = &back {
                            back(window, cx);
                        }
                        return;
                    }
                    "right" => {
                        if let Some(i) = current.filter(|&i| self.items[i].submenu) {
                            (self.items[i].activate)(window, cx);
                        }
                        return;
                    }
                    "enter" | "space" => {
                        if let Some(i) = current {
                            (self.items[i].activate)(window, cx);
                        }
                        return;
                    }
                    value
                        if value.chars().count() == 1
                            && !key.modifiers.control
                            && !key.modifiers.alt
                            && !key.modifiers.platform =>
                    {
                        let mut search = self.focus.search.borrow_mut();
                        if search
                            .1
                            .is_none_or(|at| at.elapsed() > Duration::from_secs(1))
                        {
                            search.0.clear();
                        }
                        search.1 = Some(Instant::now());
                        search.0.push_str(&value.to_lowercase());
                        let repeated = search.0.chars().all(|c| value.starts_with(c));
                        let prefix = if repeated { value } else { search.0.as_str() };
                        let start = current.map_or(0, |i| if repeated { i + 1 } else { i });
                        let Some(i) = (0..len)
                            .map(|n| (start + n) % len)
                            .find(|&i| self.items[i].label.starts_with(prefix))
                        else {
                            return;
                        };
                        i
                    }
                    _ => return,
                };
                if let Some((scroll, row_indices)) = &scroll {
                    scroll.scroll_to_item(row_indices[next]);
                    window.refresh();
                }
                self.items[next].focus.focus(window, cx);
            })
    }
}
