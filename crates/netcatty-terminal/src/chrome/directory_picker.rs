use super::*;
use crate::engine::ComposeDirectoryEntry;
use gpui_kit::{uniform_list, Focusable, ScrollHandle, ScrollStrategy, UniformListScrollHandle};
use netcatty_ui::i18n::Messages;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(crate) struct DirectoryNavigation {
    pub active: Option<usize>,
    pub trigger_bounds: Rc<std::cell::Cell<Option<gpui_kit::Bounds<Pixels>>>>,
    epoch: Option<(u64, bool, bool)>,
    query: String,
    pub cwd: Option<String>,
    pub entries: Rc<[ComposeDirectoryEntry]>,
    pub parent: Option<String>,
    short: ScrollHandle,
    long: UniformListScrollHandle,
}
impl DirectoryNavigation {
    pub fn update(&mut self, s: &ComposeState, cwd: Option<&str>, query: &str) {
        let parent = cwd
            .and_then(crate::compose_context::parent_posix_path)
            .map(str::to_owned);
        let epoch = (
            s.directory_list_generation,
            s.directory_loading,
            s.directory_show_hidden,
        );
        if self.epoch == Some(epoch) && self.query == query && self.cwd.as_deref()==cwd && self.parent == parent {
            return;
        }
        self.epoch = Some(epoch);
        self.cwd=cwd.map(str::to_owned);
        self.query = query.to_owned();
        self.parent = parent;
        self.entries =
            filter_directories(&s.directory_entries, query, s.directory_show_hidden).into();
        self.active = (!self.entries.is_empty()).then_some(usize::from(self.parent.is_some()));
        self.short.set_offset(gpui_kit::point(px(0.), px(0.)));
        self.long.scroll_to_item_strict(0, ScrollStrategy::Top);
    }
    pub fn step(&mut self, down: bool) {
        let offset = usize::from(self.parent.is_some());
        let count = self.entries.len() + offset;
        if count == 0 {
            return;
        }
        let index = match self.active {
            Some(i) if down => (i + 1).min(count - 1),
            Some(i) => i.saturating_sub(1),
            None if down => 0,
            None => count - 1,
        };
        self.active = Some(index);
        if let Some(child) = index.checked_sub(offset) {
            if self.entries.len() > 200 {
                self.long.scroll_to_item(child, ScrollStrategy::Nearest)
            } else {
                self.short.scroll_to_item(child)
            }
        }
    }
    pub fn select(&self) -> Option<TerminalChromeAction> {
        let i = self.active?;
        if self.parent.is_some() && i == 0 {
            return Some(TerminalChromeAction::NavigateComposeParentDirectory);
        }
        self.entries
            .get(i - usize::from(self.parent.is_some()))
            .map(|e| TerminalChromeAction::SelectComposeDirectory(e.path.clone()))
    }
}

pub(super) fn render<F>(
    nav: &DirectoryNavigation,
    s: &ComposeState,
    cwd: Option<&str>,
    input: Option<&Entity<InputState>>,
    query: &str,
    c: &TerminalChromeColors,
    m: Messages,
    dispatch: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let trigger_bounds = nav.trigger_bounds.clone();
    let c = *c;
    let active = nav.active;
    let pending = s.context_write_pending;
    let draw_row = {
        let dispatch = dispatch.clone();
        move |index: usize, label: String, path: String, parent: bool| {
            let hover = dispatch.clone();
            let choose = dispatch.clone();
            let target = if parent {
                TerminalChromeAction::NavigateComposeParentDirectory
            } else {
                TerminalChromeAction::SelectComposeDirectory(path.clone())
            };
            let selected = active == Some(index);
            let selector = format!("compose-directory-row-{index}");
            div()
                .id(SharedString::from(format!("directory-{path}")))
                .debug_selector(move || selector)
                .role(gpui_kit::Role::ListBoxOption)
                .aria_selected(selected)
                .when(selected, |d| d.aria_active_descendant())
                .aria_label(directory_display_name(&path))
                .w_full()
                .h(px(32.))
                .px(px(12.))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .text_size(px(12.))
                .when(selected, |d| d.bg(c.toolbar_btn_hover))
                .text_color(if selected { c.surface_fg } else { c.muted_fg })
                .on_mouse_move(move |_, w, cx| {
                    if !selected {
                        hover(TerminalChromeAction::HoverComposeDirectory(index), w, cx);
                    }
                })
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    if !pending {
                        choose(target.clone(), w, cx);
                    }
                })
                .child(
                    Icon::new(if parent {
                        IconName::ArrowUp
                    } else {
                        IconName::Folder
                    })
                    .size(px(13.)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(directory_display_name(&label)),
                )
        }
    };
    let parent_count = usize::from(nav.parent.is_some());
    let rows = nav.entries.clone();
    let count = rows.len();
    let children =
        if count > 200 {
            let draw = draw_row.clone();
            uniform_list("compose-directory-virtual", count, move |range, _, _| {
                range
                    .map(|i| {
                        let e = &rows[i];
                        draw(i + parent_count, e.name.clone(), e.path.clone(), false)
                    })
                    .collect()
            })
            .h(px(224.))
            .w_full()
            .track_scroll(&nav.long)
            .into_any_element()
        } else {
            div()
                .id("compose-directory-children")
                .overflow_y_scroll()
                .h(px((count.min(7) * 32) as f32))
                .w_full()
                .track_scroll(&nav.short)
                .children(rows.iter().enumerate().map(|(i, e)| {
                    draw_row(i + parent_count, e.name.clone(), e.path.clone(), false)
                }))
                .into_any_element()
        };
    let ComposePalette { border: edge, muted, .. } = ComposePalette::new(c.surface_fg, c.surface_bg);
    let hide = dispatch.clone();
    let reload = dispatch.clone();
    let keys = dispatch.clone();
    let out = dispatch.clone();
    let search = input.cloned();
    let mut card = div()
        .id("compose-directory-picker")
        .debug_selector(|| "compose-directory-picker".into())
        .w_full()
        .max_w_full()
        .flex()
        .flex_col()
        .rounded(px(8.4))
        .border_1()
        .border_color(edge)
        .bg(c.surface_bg)
        .text_color(c.surface_fg)
        .shadow_lg()
        .occlude()
        .capture_key_down(move |e, w, cx| {
            let k = e.keystroke.key.as_str();
            if search
                .as_ref()
                .is_some_and(|field| field.read(cx).is_composing())
            {
                return;
            }
            let action = match k {
                "up" => TerminalChromeAction::StepComposeDirectory(false),
                "down" => TerminalChromeAction::StepComposeDirectory(true),
                "enter"
                    if search
                        .as_ref()
                        .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(w)) =>
                {
                    TerminalChromeAction::ChooseActiveComposeDirectory
                }
                "escape" => TerminalChromeAction::CloseComposePopover,
                _ => return,
            };
            w.prevent_default();
            cx.stop_propagation();
            keys(action, w, cx);
        })
        .on_mouse_down_out(move |event, w, cx| {
            if !trigger_bounds.get().is_some_and(|bounds| bounds.contains(&event.position)) {
                out(TerminalChromeAction::DismissComposeOutside, w, cx);
            }
        })
        .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| {
            cx.stop_propagation()
        });
    if let Some(input) = input {
        card = card.child(
            div()
                .debug_selector(|| "compose-directory-search".into())
                .px(px(12.))
                .py(px(8.))
                .border_b_1()
                .border_color(edge)
                .flex().items_center().h(px(41.))
                .child(Input::new(input).appearance(false).bordered(false).p_0().h(px(16.)).w_full().text_size(px(12.)).line_height(px(16.))),
        );
    }
    let mut list = div()
        .id("compose-directory-options").debug_selector(||"compose-directory-options".into())
        .role(gpui_kit::Role::ListBox)
        .aria_label(m.text("terminal.directory.directories"))
        .flex()
        .flex_col();
    if let Some(parent) = nav.parent.as_ref() {
        list = list.child(draw_row(
            0,
            m.text("terminal.directory.parent").into(),
            parent.clone(),
            true,
        ));
    }
    list = list.child(children);
    let notice = s.directory_error.map(|key| m.text(key).to_owned())
        .or_else(|| s.context_notice.clone())
        .or_else(|| {
            if cwd.is_none() {
                Some(m.text("terminal.directory.unknown").to_owned())
            } else if !s.directory_loading && s.directories_cwd.is_none() {
                Some(m.text("terminal.directory.unavailable").to_owned())
            } else {
                None
            }
        });
    let list_status = if s.directory_loading {
        Some("terminal.directory.loading")
    } else if notice.is_none() && count == 0 {
        Some(if query.is_empty() { "terminal.directory.empty" } else { "terminal.directory.noMatches" })
    } else {
        None
    };
    if let Some(key) = list_status {
        list = list.child(div().id("compose-directory-list-status").role(gpui_kit::Role::Status)
            .px(px(12.)).py(px(16.)).text_size(px(12.)).line_height(px(16.))
            .text_color(muted).child(m.text(key)));
    }
    let ready = !s.directory_loading && !pending && s.directory_error != Some("terminal.directory.unavailable");
    card = card
        .child(list)
        .when_some(notice, |d, msg| {
            d.child(
                div().id("compose-directory-status").debug_selector(||"compose-directory-status".into()).role(gpui_kit::Role::Status)
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(12.)).line_height(px(16.))
                    .text_color(c.surface_fg)
                    .child(SharedString::from(msg)),
            )
        })
        .child(
            div().debug_selector(||"compose-directory-footer".into())
                .px(px(12.))
                .py(px(8.))
                .h(px(33.5))
                .border_t_1()
                .border_color(edge)
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.)).line_height(px(16.5))
                .text_color(muted)
                .child(
                    div()
                        .id("compose-directory-hidden").role(gpui_kit::Role::CheckBox).aria_toggled(s.directory_show_hidden.into())
                        .aria_label(m.text("terminal.directory.hidden"))
                        .debug_selector(|| "compose-directory-hidden".into())
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(
                            Icon::new(if s.directory_show_hidden {
                                IconName::SquareCheck
                            } else {
                                IconName::Square
                            })
                            .size(px(12.)),
                        )
                        .child(m.text("terminal.directory.hidden"))
                        .on_click(move |_, w, cx| {
                            hide(TerminalChromeAction::ToggleComposeShowHidden, w, cx)
                        }),
                )
                .child(
                    div()
                        .id("compose-directory-refresh").role(gpui_kit::Role::Button).aria_label(m.text("terminal.directory.refresh"))
                        .debug_selector(|| "compose-directory-refresh".into())
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .when(!ready, |d| d.opacity(0.5))
                        .cursor_pointer()
                        .child(Icon::new(IconName::RefreshCw).size(px(11.)))
                        .child(m.text("terminal.directory.refresh"))
                        .on_click(move |_, w, cx| {
                            if ready {
                                reload(TerminalChromeAction::RefreshComposeDirectories, w, cx)
                            }
                        }),
                ),
        );
    super::compose_picker::popup(&nav.trigger_bounds,360.,false,card)
}
