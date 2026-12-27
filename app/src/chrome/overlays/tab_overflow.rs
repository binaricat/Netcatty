//! The overflow menu belongs to one window, including its trigger geometry and keyboard cursor.
use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::{cell::Cell, rc::Rc};

pub struct TabOverflowMenu {
    pub(crate) trigger: FocusHandle,
    pub(crate) trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    focus: FocusHandle,
    cursor: Rc<Cell<usize>>,
    count: Cell<usize>,
    scroll: ListState,
}

impl TabOverflowMenu {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            trigger: cx.focus_handle().tab_stop(true),
            trigger_bounds: Default::default(),
            focus: cx.focus_handle(),
            cursor: Default::default(),
            count: Cell::new(0),
            scroll: ListState::new(0, ListAlignment::Top, px(96.)).measure_all(),
        }
    }

    pub(crate) fn open(&self, window: &mut Window, cx: &mut App) {
        self.cursor.set(0);
        self.count.set(0);
        self.focus.focus(window, cx);
    }
}

struct Choice {
    id: String,
    label: String,
    action: OverlayAction,
}

impl Choice {
    fn tab(id: &str, label: &str) -> Self {
        Self {
            id: format!("overflow-tab-{id}"),
            label: label.to_owned(),
            action: OverlayAction::QuickSwitcherSelectTab(id.to_owned()),
        }
    }
}

fn choices(
    tabs: &[WorkTabItem],
    editors: &[crate::chrome::editor::EditorTab],
    order: &[String],
    cx: &App,
) -> Vec<Choice> {
    let mut items = vec![Choice::tab(VAULT_TAB_ID, "Vaults")];
    if cx
        .try_global::<crate::chrome::vault::HostListPreferences>()
        .is_none_or(|p| p.show_sftp_tab)
    {
        items.push(Choice::tab(SFTP_TAB_ID, "SFTP"));
    }
    let work: std::collections::HashMap<_, _> = tabs.iter().map(|t| (t.id.as_str(), t)).collect();
    let files: std::collections::HashMap<_, _> =
        editors.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut counts = std::collections::HashMap::new();
    for file in editors {
        *counts.entry(file.title.as_str()).or_insert(0usize) += 1;
    }
    for id in order {
        if let Some(editor) = id.strip_prefix(crate::chrome::top_tabs::EDITOR_TAB_ID_PREFIX) {
            if let Some(file) = files.get(editor) {
                let title = if counts[file.title.as_str()] > 1 {
                    &file.path
                } else {
                    &file.title
                };
                items.push(Choice::tab(id, title));
            }
        } else if let Some(tab) = work.get(id.as_str()) {
            items.push(Choice::tab(id, &tab.title));
        }
    }
    items.push(Choice {
        id: "overflow-open-quick-switcher-btn".into(),
        label: crate::chrome::i18n::Messages::current(cx)
            .text("topTabs.openQuickSwitcher")
            .into(),
        action: OverlayAction::OpenQuickSwitcher,
    });
    items
}

#[allow(clippy::too_many_arguments)]
pub fn render_tab_overflow_popover<V: 'static>(
    menu: &TabOverflowMenu,
    window: &Window,
    tokens: &NetcattyTokens,
    tabs: &[WorkTabItem],
    editors: &[crate::chrome::editor::EditorTab],
    order: &[String],
    active_tab_id: &str,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let rows = Rc::new(choices(tabs, editors, order, cx));
    let count = rows.len();
    if menu.count.replace(count) != count {
        menu.scroll.reset(count);
        if menu.cursor.get() >= count {
            menu.cursor.set(count - 1);
        }
        menu.scroll.scroll_to_reveal_item(menu.cursor.get());
    }
    let viewport = window.viewport_size();
    let anchor = menu
        .trigger_bounds
        .get()
        .map(|b| b.bottom_right())
        .unwrap_or(point(viewport.width - px(8.), px(36.)));
    let top = anchor.y + px(4.);
    let width = px(256.).min((viewport.width - px(16.)).max(px(1.)));
    let max_height = (viewport.height * 0.65).min(viewport.height - top - px(8.));
    let content = px(count as f32 * 32. + 5.);
    let height = content.min((max_height - px(10.)).max(px(1.)));
    let overflow = content > height;
    let fg = tokens.foreground;
    let border = tokens.border;
    let highlight = fg.alpha(0.10);
    let thumb = tokens.muted_foreground.alpha(0.30);
    let active = active_tab_id.to_owned();
    let cursor = menu.cursor.clone();
    let current = cursor.get();
    let keyboard = window.last_input_was_keyboard();
    let scroll = menu.scroll.clone();
    let trigger = menu.trigger.clone();
    let click_trigger = trigger.clone();
    let bounds = menu.trigger_bounds.clone();
    let close = on_action.clone();
    let keys = on_action.clone();
    let actions = rows.clone();
    let owner = cx.entity().downgrade();
    let items = list(menu.scroll.clone(), move |i, _, _| {
        let item = &rows[i];
        let selected =
            matches!(&item.action, OverlayAction::QuickSwitcherSelectTab(id) if id==&active);
        let quick = i + 1 == count;
        let click = on_action.clone();
        let click_trigger = click_trigger.clone();
        let weak = owner.clone();
        let action = item.action.clone();
        let id = item.id.clone();
        let label = item.label.clone();
        let tip = label.clone();
        let row = div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(if quick {
                Role::MenuItem
            } else {
                Role::MenuItemRadio
            })
            .aria_label(label.clone())
            .when(!quick, |d| d.aria_toggled(selected.into()))
            .when(i == current, |d| {
                d.aria_active_descendant()
                    .when(keyboard, |d| d.bg(highlight))
            })
            .w_full()
            .h(px(if quick { 33. } else { 32. }))
            .rounded(px(4.))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .text_size(px(14.))
            .text_color(fg)
            .hover(move |d| d.bg(highlight))
            .when(quick, |d| {
                d.border_t_1()
                    .border_color(border)
                    .child(Icon::new(IconName::Plus).size(px(14.)))
            })
            .when(!quick, |d| {
                d.tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                })
                .child(div().w(px(16.)).flex_shrink_0().when(selected, |d| {
                    d.child(Icon::new(IconName::Check).size(px(14.)))
                }))
            })
            .child(div().min_w_0().truncate().child(label))
            .on_click(move |_, w, cx| {
                if let Some(view) = weak.upgrade() {
                    // The quick switcher stores the focused control for Escape.
                    // The menu itself is about to disappear.
                    click_trigger.focus(w, cx);
                    view.update(cx, |v, cx| click(v, action.clone(), w, cx));
                }
            });
        div()
            .w_full()
            .when(overflow, |d| d.pr(px(10.)))
            .when(quick, |d| d.pt(px(4.)))
            .child(row)
            .into_any_element()
    })
    .size_full();
    let panel = div()
        .id("top-tab-overflow-popover")
        .debug_selector(|| "top-tab-overflow-popover".into())
        .role(Role::Menu)
        .aria_label(crate::chrome::i18n::Messages::current(cx).text("topTabs.moreTabs"))
        .track_focus(&menu.focus)
        .occlude()
        .w(width)
        .h(height + px(10.))
        .p(px(4.))
        .rounded(px(6.))
        .bg(tokens.popover)
        .border_1()
        .border_color(border.alpha(0.6))
        .shadow_md()
        .overflow_hidden()
        .on_mouse_down_out(cx.listener(move |v, e: &MouseDownEvent, w, cx| {
            if !bounds.get().is_some_and(|b| b.contains(&e.position)) {
                close(v, OverlayAction::DismissTabOverflow, w, cx);
            }
        }))
        .capture_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            let key = e.keystroke.key.as_str();
            let index = cursor.get().min(count - 1);
            let next = match key {
                "up" => Some((index + count - 1) % count),
                "down" => Some((index + 1) % count),
                "home" => Some(0),
                "end" => Some(count - 1),
                "escape" | "tab" | "enter" | "space" | " " => None,
                _ => return,
            };
            if key != "tab" {
                w.prevent_default();
                cx.stop_propagation();
            }
            if let Some(next) = next {
                cursor.set(next);
                scroll.scroll_to_reveal_item(next);
                cx.notify();
            } else {
                trigger.focus(w, cx);
                let action = if matches!(key, "escape" | "tab") {
                    OverlayAction::DismissTabOverflow
                } else {
                    actions[index].action.clone()
                };
                keys(v, action, w, cx);
            }
        }));
    let panel = panel.child(
        div()
            .relative()
            .w_full()
            .h(height)
            .overflow_hidden()
            .child(items)
            .when(overflow, |d| {
                d.child(
                    Scrollbar::vertical(&menu.scroll)
                        .id("tab-overflow-scrollbar")
                        .mode(ScrollbarMode::Always)
                        .styles(move |s| {
                            s.track(|s| s.bg(Hsla::transparent_black()))
                                .thumb(move |s| {
                                    s.bg(thumb).width(px(4.)).inset(px(3.)).radius(px(2.))
                                })
                        }),
                )
            }),
    );
    deferred(
        anchored()
            .anchor(Anchor::TopRight)
            .position(point(anchor.x, top))
            .snap_to_window_with_margin(px(8.))
            .child(panel),
    )
    .with_priority(Z_POPOVER)
}
