use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
struct BrowserTabDrag {
    id: String,
    title: String,
    background: Hsla,
    foreground: Hsla,
}
impl Render for BrowserTabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(28.))
            .max_w(px(200.))
            .px(px(8.))
            .bg(self.background)
            .text_color(self.foreground)
            .rounded(px(4.))
            .text_size(px(12.))
            .overflow_hidden()
            .child(self.title.clone())
    }
}

fn activate(ev: &KeyDownEvent, w: &mut Window, cx: &mut App) -> bool {
    if !matches!(ev.keystroke.key.as_str(), "enter" | "space") {
        return false;
    }
    w.prevent_default();
    cx.stop_propagation();
    !ev.is_held
}

#[derive(Default)]
struct Strip {
    scroll: ScrollHandle,
    active: Option<(String, f32)>,
    keyboard_target: Option<usize>,
    dragging: Rc<Cell<bool>>,
}

impl Strip {
    // A mouse still held over either edge should keep revealing drop targets,
    // without drawing the add button into the scrollable region.
    fn scroll_drag(&self, window: &mut Window, cx: &App) {
        if !cx.has_active_drag() {
            self.dragging.set(false);
            return;
        }
        if !self.dragging.get() {
            return;
        }
        let point = window.mouse_position();
        let bounds = self.scroll.bounds();
        if !bounds.contains(&point) {
            return;
        }
        let dx = if point.x < bounds.left() + px(20.) {
            px(9.)
        } else if point.x > bounds.right() - px(20.) {
            px(-9.)
        } else {
            return;
        };
        let mut offset = self.scroll.offset();
        let x = (offset.x + dx).clamp(-self.scroll.max_offset().x, px(0.));
        if x != offset.x {
            offset.x = x;
            self.scroll.set_offset(offset);
            window.request_animation_frame();
        }
    }
}

pub(super) fn render(
    state: &HostBrowserPanelState,
    tokens: &NetcattyTokens,
    pane_width: f32,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let messages = Messages::current(cx);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let ring = tokens.ring;
    let hover_bg = tokens.secondary.alpha(0.7);
    let tab_inactive_hover = tokens.secondary.alpha(0.30);
    let on_new_tab = dispatch.clone();
    let key_new = dispatch.clone();
    let mut keyboard_target = None;
    let active_tab_id = state
        .active_tab()
        .map(|t| t.id.as_str())
        .unwrap_or(state.active_tab_id.as_str());
    let tab_elements: Vec<AnyElement> = state
        .tabs
        .iter()
        .enumerate()
        .map(|(index, tab)| {
            let focus = window
                .use_keyed_state(
                    SharedString::from(format!("hb-strip-focus-{}", tab.id)),
                    cx,
                    |_, cx| [cx.focus_handle(), cx.focus_handle()],
                )
                .read(cx)
                .clone();
            if window.last_input_was_keyboard() && focus.iter().any(|h| h.is_focused(window)) {
                keyboard_target = Some(index);
            }
            let key_close = dispatch.clone();
            let close_id = tab.id.clone();
            let is_active = tab.id == active_tab_id;
            let tid_select = tab.id.clone();
            let tid_close = tab.id.clone();
            let menu_tab = tab.id.clone();
            let trigger = netcatty_ui::overlay::MenuTriggerBounds::default();
            let menu_action = dispatch.clone();
            let tab_key = format!("hb-tab-{}", tab.id);
            let close_key = format!("hb-tab-close-{}", tab.id);
            let keyboard = dispatch.clone();
            let reorder = dispatch.clone();
            let before_tab = tab.id.clone();
            let label = if tab.url.is_empty() {
                messages.text("terminal.browser.newTab").to_string()
            } else if !tab.title.is_empty() {
                tab.title.clone()
            } else {
                tab.url.clone()
            };
            let title_key = format!("hb-tab-title-{}", tab.id);
            let drag = BrowserTabDrag {
                id: tab.id.clone(),
                title: label.clone(),
                background: tokens.background,
                foreground: fg,
            };
            let keyboard_tab = tab.id.clone();
            let on_sel = dispatch.clone();
            let on_cls = dispatch.clone();
            div()
                .id(SharedString::from(tab_key.clone()))
                .debug_selector(move || tab_key)
                .on_mouse_down(MouseButton::Right, move |event, w, cx| {
                    cx.stop_propagation();
                    menu_action(
                        SidePanelAction::BrowserSiteMenu(Some((menu_tab.clone(), event.position))),
                        w,
                        cx,
                    );
                })
                .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_drop(move |drag: &BrowserTabDrag, w, cx| {
                    cx.stop_propagation();
                    if drag.id == before_tab {
                        return;
                    }
                    reorder(
                        SidePanelAction::BrowserReorderTab {
                            tab: drag.id.clone(),
                            before: before_tab.clone(),
                        },
                        w,
                        cx,
                    );
                })
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(is_active)
                .relative()
                .child(trigger.marker())
                .track_focus(&focus[0].clone().tab_index(0).tab_stop(is_active))
                .focus_visible(move |s| s.bg(ring.alpha(0.2)))
                .on_key_down(move |event, w, cx| {
                    if netcatty_ui::overlay::is_context_menu_key(&event.keystroke) {
                        if let Some(bounds) = trigger.bounds() {
                            w.prevent_default();
                            cx.stop_propagation();
                            keyboard(
                                SidePanelAction::BrowserSiteMenu(Some((
                                    keyboard_tab.clone(),
                                    bounds.center(),
                                ))),
                                w,
                                cx,
                            );
                        }
                    } else if activate(event, w, cx) {
                        keyboard(
                            SidePanelAction::BrowserSelectTab(keyboard_tab.clone()),
                            w,
                            cx,
                        );
                    }
                })
                .h(px(28.0))
                .min_w(px(90.0))
                .max_w(px(200.0))
                .flex_1()
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .text_size(px(12.0))
                .when(is_active, |el| {
                    el.bg(tokens.secondary.alpha(0.65)).text_color(fg)
                })
                .when(!is_active, |el| {
                    el.text_color(muted)
                        .hover(move |s| s.bg(tab_inactive_hover).text_color(fg))
                })
                .on_click(move |_, w, cx| {
                    on_sel(SidePanelAction::BrowserSelectTab(tid_select.clone()), w, cx);
                })
                .child(site_icons::tab_icon(tab, state, tokens))
                .child(
                    div()
                        .id(SharedString::from(title_key))
                        .when(!tab.url.is_empty(), |el| {
                            let title = label.clone();
                            el.tooltip(move |w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(title.clone())
                                    .build(w, cx)
                            })
                        })
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(label),
                )
                .child(
                    div()
                        .id(SharedString::from(close_key.clone()))
                        .debug_selector(move || close_key)
                        .role(Role::Button)
                        .track_focus(&focus[1].clone().tab_index(0).tab_stop(true))
                        .focus_visible(move |s| s.bg(ring.alpha(0.2)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_key_down(move |ev, w, cx| {
                            if activate(ev, w, cx) {
                                key_close(
                                    SidePanelAction::BrowserCloseTab(close_id.clone()),
                                    w,
                                    cx,
                                );
                            }
                        })
                        .aria_label(messages.text("terminal.browser.closeTab"))
                        .w(px(16.0))
                        .h(px(16.0))
                        .flex_shrink_0()
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            on_cls(SidePanelAction::BrowserCloseTab(tid_close.clone()), w, cx);
                        })
                        .child(Icon::new(IconName::X).size(px(11.0))),
                )
                .into_any_element()
        })
        .collect();

    let (scroll, dragging) = window
        .use_keyed_state("hb-tabs-scroll", cx, |_, _| Strip::default())
        .update(cx, |strip, cx| {
            // Reapplying scroll_to_item on every status update would trap the user
            // on the active page while scrolling to a different page.
            let active = (active_tab_id.to_owned(), pane_width);
            if strip.active.as_ref() != Some(&active) {
                if let Some(i) = state.tabs.iter().position(|t| t.id == active_tab_id) {
                    strip.scroll.scroll_to_item(i);
                }
                strip.active = Some(active);
            } else if strip.keyboard_target != keyboard_target {
                if let Some(i) = keyboard_target {
                    strip.scroll.scroll_to_item(i);
                }
            }
            strip.keyboard_target = keyboard_target;
            strip.scroll_drag(window, cx);
            (strip.scroll.clone(), strip.dragging.clone())
        });
    // The add button and padding consume 42 px. Each tab needs at least
    // 90 px, with a 2 px gap between adjacent tabs.
    let overflow = state.tabs.len() as f32 * 92. - 2. > pane_width - 42.;
    div()
        .id("hb-tab-row")
        .on_key_down(|ev, w, cx| {
            let m = ev.keystroke.modifiers;
            if ev.keystroke.key == "tab" && !(m.control || m.platform || m.alt || m.function) {
                w.prevent_default();
                cx.stop_propagation();
                if m.shift {
                    w.focus_prev(cx);
                } else {
                    w.focus_next(cx);
                }
            }
        })
        .w_full()
        .px(px(6.0))
        .pt(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(if overflow { 38. } else { 28. }))
                .child(
                    div()
                        .id("hb-tab-strip")
                        .debug_selector(|| "hb-tab-strip".into())
                        .role(Role::TabList)
                        .aria_label(messages.text("terminal.browser.title"))
                        .w_full()
                        .h(px(28.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .overflow_x_scroll()
                        .track_scroll(&scroll)
                        .on_drag_move::<BrowserTabDrag>(move |event, w, _| {
                            dragging.set(event.bounds.contains(&event.event.position));
                            w.refresh();
                        })
                        .children(tab_elements),
                )
                .when(overflow, |strip| {
                    strip.child(
                        // Anchor to the row. In block flow a following absolute
                        // child with auto insets starts below the 28px list.
                        div().absolute().inset_0().child(
                            Scrollbar::horizontal(&scroll)
                                .viewport_from_layout()
                                .mode(ScrollbarMode::Always)
                                .styles(move |style| {
                                    style
                                        .track(|track| {
                                            track
                                                .width(px(10.))
                                                .bg(Hsla::transparent_black())
                                                .border_color(Hsla::transparent_black())
                                        })
                                        .thumb(|thumb| {
                                            thumb
                                                .width(px(4.))
                                                .inset(px(3.))
                                                .radius(px(2.))
                                                .bg(muted.alpha(0.32))
                                        })
                                }),
                        ),
                    )
                }),
        )
        .child(
            div()
                .id("hb-new-tab")
                .debug_selector(|| "hb-new-tab".into())
                .role(Role::Button)
                .focusable()
                .tab_index(0)
                .focus_visible(move |s| s.bg(ring.alpha(0.2)))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(
                        messages.text("terminal.browser.newTab"),
                    )
                    .build(w, cx)
                })
                .on_key_down(move |ev, w, cx| {
                    if activate(ev, w, cx) {
                        key_new(SidePanelAction::BrowserNewTab, w, cx);
                    }
                })
                .aria_label(messages.text("terminal.browser.newTab"))
                .w(px(28.0))
                .h(px(28.0))
                .flex_shrink_0()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_click(move |_, w, cx| {
                    on_new_tab(SidePanelAction::BrowserNewTab, w, cx);
                })
                .child(Icon::new(IconName::Plus).size(px(14.0))),
        )
        .into_any_element()
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn sidepanel_188_browser_new_tab_ids_stay_unique_after_closing_earlier_tabs() {
    use crate::chrome::side_panel::state::SidePanelState;
    use std::collections::HashSet;

    let mut state = SidePanelState::default();
    let mut seen = HashSet::new();
    seen.insert(state.browser.tabs[0].id.clone());

    for _ in 0..4 {
        state.apply(SidePanelAction::BrowserNewTab);
        assert!(seen.insert(state.browser.active_tab_id.clone()));
    }
    let first_id = state.browser.tabs[0].id.clone();
    state.apply(SidePanelAction::BrowserSiteMenu(Some((
        first_id.clone(),
        point(px(10.), px(10.)),
    ))));
    assert!(state.browser.site_icon_menu.is_some());

    // Closing an earlier tab clears any site menu attached to it and never causes duplicate IDs on new tabs.
    state.apply(SidePanelAction::BrowserCloseTab(first_id));
    assert!(state.browser.site_icon_menu.is_none());

    for _ in 0..5 {
        state.apply(SidePanelAction::BrowserNewTab);
        assert!(
            seen.insert(state.browser.active_tab_id.clone()),
            "BrowserNewTab must never reuse a previous tab ID"
        );
    }
    let active_ids: HashSet<_> = state.browser.tabs.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(active_ids.len(), state.browser.tabs.len());
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;

