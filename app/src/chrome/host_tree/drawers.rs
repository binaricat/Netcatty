use super::*;
use gpui_kit::component::input::Input;
use std::time::Instant;

#[derive(Default, Clone)]
pub(super) struct Motion {
    start: Option<Instant>,
    from: f32,
    open: bool,
}

impl Motion {
    fn sample(&mut self, now: Instant, open: bool, reduced: bool) -> (f32, bool) {
        if open != self.open {
            self.from = self.value(now);
            self.start = Some(now);
            self.open = open;
        }
        let target = if open { 1. } else { 0. };
        let value = if reduced { target } else { self.value(now) };
        if value == target {
            self.start = None;
        }
        (value, self.start.is_some())
    }

    fn value(&self, now: Instant) -> f32 {
        let target = if self.open { 1. } else { 0. };
        let Some(start) = self.start else {
            return target;
        };
        let duration = 0.2 * (target - self.from).abs();
        let elapsed = now.saturating_duration_since(start).as_secs_f32();
        if elapsed >= duration {
            return target;
        }
        let progress = gpui_kit::base::animation::cubic_bezier(0., 0., 0.2, 1.)(elapsed / duration);
        self.from + (target - self.from) * progress
    }
}

pub(super) fn render(
    owner: WindowId,
    tokens: &NetcattyTokens,
    tags: &[String],
    query: &str,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let now = cx.background_executor().now();
    let reduced = cx.reduce_motion();
    let empty = div().w_full().flex_shrink_0();
    let Some(state) = WindowState::<HostTreeUiState>::get_existing_mut(owner, cx) else {
        return empty;
    };
    let (search, moving) = state.search_motion.sample(now, state.search_open, reduced);
    let (list, scrolling) = state
        .tags_motion
        .sample(now, state.tag_filter_open, reduced);
    if moving || scrolling {
        window.on_next_frame(|w, _| w.refresh());
    }
    if !state.search_open && search == 0. && list == 0. {
        return empty;
    }
    let search_open = state.search_open;
    let selected = state.selected_tags.clone();
    let m = crate::chrome::i18n::Messages::current(cx);
    let fg = tokens.host_tree_fg;
    let muted = tokens.host_tree_muted;
    let hover = tokens.host_tree_row_hover;
    let mut drawers = empty.flex().flex_col();
    if search_open || search > 0. {
        if let Some(field) = UiInputRegistry::input(owner, HOST_TREE_SEARCH_INPUT_KEY, cx) {
            let clear = m.text("common.clear");
            drawers = drawers.child(
                div()
                    .id("host-tree-search-drawer")
                    .debug_selector(|| "host-tree-search-drawer".into())
                    .w_full()
                    .h(px(36. * search))
                    .overflow_hidden()
                    .opacity(search)
                    .border_b_1()
                    .border_color(tokens.host_tree_separator)
                    .child(
                        div()
                            .w_full()
                            .h(px(36.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .px(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .pl(px(4.))
                                    .gap(px(8.))
                                    .child(
                                        Icon::new(IconName::Search).size(px(12.)).text_color(muted),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&field)
                                                .appearance(false)
                                                .p_0()
                                                .h(px(28.))
                                                .text_size(px(12.))
                                                .text_color(fg),
                                        ),
                                    ),
                            )
                            .when(!query.trim().is_empty(), |row| {
                                row.child(
                                    div()
                                        .id("host-tree-clear-search")
                                        .debug_selector(|| "host-tree-clear-search".into())
                                        .role(Role::Button)
                                        .aria_label(clear)
                                        .cursor_pointer()
                                        .size(px(24.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(muted)
                                        .tooltip(move |w, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(clear)
                                                .build(w, cx)
                                        })
                                        .on_click(|_, w, cx| {
                                            UiInputRegistry::set_value(
                                                HOST_TREE_SEARCH_INPUT_KEY,
                                                "",
                                                w,
                                                cx,
                                            );
                                            UiInputRegistry::focus(
                                                HOST_TREE_SEARCH_INPUT_KEY,
                                                w,
                                                cx,
                                            );
                                            w.refresh();
                                        })
                                        .child(Icon::new(IconName::X).size(px(14.))),
                                )
                            }),
                    ),
            );
        }
    }
    if list > 0. {
        drawers = drawers.child(
            div()
                .id("sidebar-tag-list")
                .debug_selector(|| "sidebar-tag-list".into())
                .w_full()
                .max_h(px(160. * list))
                .opacity(list)
                .overflow_y_scroll()
                .overflow_x_hidden()
                .flex()
                .flex_col()
                .py(px(4.))
                .border_b_1()
                .border_color(tokens.host_tree_separator)
                .text_size(px(12.))
                .line_height(px(16.))
                .when(tags.is_empty(), |panel| {
                    panel.child(
                        div()
                            .flex_shrink_0()
                            .py(px(12.))
                            .text_center()
                            .text_color(muted)
                            .child(m.text("terminal.layer.hostTree.tagsEmpty")),
                    )
                })
                .when(!selected.is_empty(), |panel| {
                    panel.child(
                        div()
                            .id("sidebar-tags-clear")
                            .role(Role::Button)
                            .aria_label(m.text("terminal.layer.hostTree.clearTags"))
                            .debug_selector(|| "sidebar-tags-clear".into())
                            .w_full()
                            .flex_shrink_0()
                            .px(px(12.))
                            .py(px(6.))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_click(|_, w, cx| HostTreeUiState::clear_tags(w, cx))
                            .child(m.text("terminal.layer.hostTree.clearTags")),
                    )
                })
                .children(tags.iter().map(|tag| {
                    let checked = selected.contains(tag);
                    let name = tag.clone();
                    let selector = format!("sidebar-tag-{tag}");
                    div()
                        .id(SharedString::from(selector.clone()))
                        .role(Role::Button)
                        .aria_label(tag.clone())
                        .debug_selector(move || selector.clone())
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(6.))
                        .text_color(fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, w, cx| HostTreeUiState::toggle_tag(name.clone(), w, cx))
                        .child(
                            div()
                                .size(px(10.))
                                .flex_shrink_0()
                                .rounded_full()
                                .border_1()
                                .border_color(fg)
                                .when(checked, |dot| dot.bg(fg))
                                .when(!checked, |dot| dot.opacity(0.5)),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(tag.clone()))
                        .when(checked, |row| {
                            row.child(Icon::new(IconName::Check).size(px(12.)))
                        })
                })),
        );
    }
    drawers
}
