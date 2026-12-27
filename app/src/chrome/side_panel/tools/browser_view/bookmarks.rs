use super::super::*;
use super::{browser_bookmark_glyph, browser_tile_columns};
use crate::chrome::side_panel::state::BrowserBookmark;
use netcatty_ui::tokens::UiTokens;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

fn tab(event: &KeyDownEvent, w: &mut Window, cx: &mut App) -> Option<bool> {
    let m = event.keystroke.modifiers;
    if event.keystroke.key != "tab" || m.platform || m.control || m.alt || m.function {
        return None;
    }
    cx.stop_propagation();
    w.prevent_default();
    Some(m.shift)
}

fn leave(reverse: bool, w: &mut Window, cx: &mut App) {
    if reverse {
        w.focus_prev(cx);
    } else {
        w.focus_next(cx);
    }
}

pub(super) fn close_key(event: &KeyDownEvent, w: &mut Window, cx: &mut App) {
    if let Some(reverse) = tab(event, w, cx) {
        leave(reverse, w, cx);
    }
}

// The next DOM button exists even when its row is outside the viewport.
// GPUI only lays out visible rows. Allocate focus handles lazily, by stable
// bookmark ID so a deletion never retargets a keypress to its successor.
#[derive(Clone)]
struct Stops<const N: usize> {
    items: Rc<Vec<BrowserBookmark>>,
    handles: Rc<RefCell<HashMap<String, [FocusHandle; N]>>>,
    scroll: UniformListScrollHandle,
    columns: usize,
}
impl<const N: usize> Stops<N> {
    fn new(
        items: Rc<Vec<BrowserBookmark>>,
        scroll: UniformListScrollHandle,
        columns: usize,
        w: &mut Window,
        cx: &mut App,
    ) -> Self {
        let handles = w
            .use_keyed_state(("hb-bookmark-focus", N), cx, |_, _| {
                Rc::new(RefCell::new(HashMap::<String, [FocusHandle; N]>::new()))
            })
            .read(cx)
            .clone();
        let ids: HashSet<_> = items.iter().map(|b| b.id.as_str()).collect();
        handles.borrow_mut().retain(|k, _| ids.contains(k.as_str()));
        Self {
            items,
            handles,
            scroll,
            columns,
        }
    }
    fn handles(&self, idx: usize, cx: &mut App) -> [FocusHandle; N] {
        self.handles
            .borrow_mut()
            .entry(self.items[idx].id.clone())
            .or_insert_with(|| {
                std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true))
            })
            .clone()
    }
    fn navigate(&self, idx: usize) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
        let stops = self.clone();
        move |event, w, cx| {
            let Some(reverse) = tab(event, w, cx) else {
                return;
            };
            let Some(pos) = stops.handles(idx, cx).iter().position(|h| h.is_focused(w)) else {
                return;
            };
            let here = idx * N + pos;
            let Some(next) = here
                .checked_add_signed(if reverse { -1 } else { 1 })
                .filter(|n| *n < stops.items.len() * N)
            else {
                return leave(reverse, w, cx);
            };
            let item = next / N;
            stops
                .scroll
                .scroll_to_item(item / stops.columns, ScrollStrategy::Nearest);
            w.focus(&stops.handles(item, cx)[next % N], cx);
            w.refresh();
        }
    }
}

fn render_speed_dial_tile(
    idx: usize,
    bm: &BrowserBookmark,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    stops: &Stops<1>,
    cx: &mut App,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.secondary.alpha(0.50);
    let target_url = bm.url.clone();
    let tooltip = target_url.clone();
    let ring = tokens.ring;
    div()
        .id(("hb-speeddial", idx))
        .debug_selector(|| format!("hb-speeddial-{}", bm.id))
        .role(Role::Button)
        .aria_label(bm.title.clone())
        .aria_description(bm.url.clone())
        .tooltip(move |w, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(w, cx)
        })
        .track_focus(&stops.handles(idx, cx)[0])
        .focus_visible(move |s| s.bg(ring.alpha(0.18)))
        .on_key_down(stops.navigate(idx))
        .p(px(12.0))
        .rounded(px(8.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, w, cx| {
            dispatch(
                SidePanelAction::BrowserOpenBookmark(target_url.clone()),
                w,
                cx,
            );
        })
        .child(
            div()
                .w(px(36.0))
                .h(px(36.0))
                .rounded(px(8.0))
                .bg(tokens.secondary.alpha(0.60))
                .p(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(tokens.primary)
                .child(browser_bookmark_glyph(bm, muted)),
        )
        .child(
            div()
                .w_full()
                .text_size(px(12.0))
                .line_height(px(16.))
                .text_center()
                .text_color(fg)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(bm.title.clone()),
        )
        .into_any_element()
}

pub(super) fn render_speed_dial_grid(
    bookmarks: &[BrowserBookmark],
    pane_width: f32,
    bookmarks_open: bool,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let cols = browser_tile_columns(pane_width, bookmarks_open).max(1) as usize;
    let row_count = bookmarks.len().div_ceil(cols);
    let scroll_state =
        window.use_keyed_state(SharedString::from("hb-speeddial-scroll"), cx, |_, _| {
            UniformListScrollHandle::new()
        });
    let scroll = scroll_state.read(cx).clone();
    let bookmarks = std::rc::Rc::new(bookmarks.to_vec());
    let palette = *tokens;
    let stops = Stops::<1>::new(bookmarks.clone(), scroll.clone(), cols, window, cx);
    uniform_list("hb-speeddial-grid", row_count, move |range, _, cx| {
        range
            .map(|row_idx| {
                let start = row_idx * cols;
                let end = (start + cols).min(bookmarks.len());
                div()
                    .w_full()
                    .pb(px(4.0))
                    .grid()
                    .grid_cols(cols as u16)
                    .gap(px(4.0))
                    .children((start..end).map(|idx| {
                        render_speed_dial_tile(
                            idx,
                            &bookmarks[idx],
                            &palette,
                            dispatch.clone(),
                            &stops,
                            cx,
                        )
                    }))
            })
            .collect()
    })
    .track_scroll(&scroll)
    .flex_1()
    .min_h_0()
    .w_full()
    .into_any_element()
}

fn render_drawer_row(
    idx: usize,
    bm: &BrowserBookmark,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: Messages,
    dispatch: SidePanelDispatcher,
    stops: &Stops<3>,
    cx: &mut App,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.secondary.alpha(0.45);
    let target_url = bm.url.clone();
    let on_open = dispatch.clone();
    let remove = dispatch.clone();
    let bookmark_id = bm.id.clone();
    let edit_id = bm.id.clone();
    let edit = dispatch;
    let remove_label = messages.text("common.delete");
    let [open_focus, edit_focus, delete_focus] = stops.handles(idx, cx);
    let ring = tokens.ring;
    div()
        .id(("hb-drawer-bm", idx))
        .on_key_down(stops.navigate(idx))
        .w_full()
        .px(px(8.0))
        .py(px(8.0))
        .rounded(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .hover(move |s| s.bg(hover_bg))
        .child(
            div()
                .id(("hb-drawer-icon", idx))
                .debug_selector(|| format!("hb-drawer-icon-{}", bm.id))
                .w(px(24.0))
                .h(px(24.0))
                .flex_shrink_0()
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .child(browser_bookmark_glyph(bm, muted)),
        )
        .child(
            div()
                .id(("hb-drawer-open", idx))
                .debug_selector(|| format!("hb-drawer-open-{}", bm.id))
                .role(Role::Button)
                .aria_label(format!("{} {}", bm.title, bm.url))
                .track_focus(&open_focus)
                .focus_visible(move |s| s.bg(ring.alpha(0.18)))
                .cursor_pointer()
                .on_click(move |_, w, cx| {
                    on_open(
                        SidePanelAction::BrowserOpenBookmark(target_url.clone()),
                        w,
                        cx,
                    );
                })
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(fg)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(bm.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .line_height(px(16.5))
                        .text_color(muted)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(bm.url.clone()),
                ),
        )
        .child(
            NcButton::new(SharedString::from(format!("hb-edit-{}", bm.id)), ui)
                .size(NcButtonSize::IconXs)
                .variant(NcButtonVariant::Ghost)
                .track_focus(&edit_focus)
                .icon(IconName::Pencil)
                .accessibility_label(messages.text("common.edit"))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    edit(SidePanelAction::BrowserEditBookmark(edit_id.clone()), w, cx);
                }),
        )
        .child(
            NcButton::new(SharedString::from(format!("hb-delete-{}", bm.id)), ui)
                .size(NcButtonSize::IconXs)
                .variant(NcButtonVariant::Ghost)
                .track_focus(&delete_focus)
                .icon(IconName::Trash)
                .accessibility_label(remove_label)
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    remove(
                        SidePanelAction::BrowserRemoveBookmark(bookmark_id.clone()),
                        w,
                        cx,
                    );
                }),
        )
        .into_any_element()
}

pub(super) fn render_drawer_list(
    bookmarks: &[BrowserBookmark],
    tokens: &NetcattyTokens,
    messages: Messages,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut container = div()
        .id("hb-bookmarks-list")
        .flex_1()
        .min_h_0()
        .p(px(4.0))
        .flex()
        .flex_col();
    if !bookmarks.is_empty() {
        let scroll_state = window.use_keyed_state(
            SharedString::from("hb-bookmarks-drawer-scroll"),
            cx,
            |_, _| UniformListScrollHandle::new(),
        );
        let scroll = scroll_state.read(cx).clone();
        let bookmarks = std::rc::Rc::new(bookmarks.to_vec());
        let palette = *tokens;
        let ui = to_ui_tokens(tokens);
        let count = bookmarks.len();
        let stops = Stops::<3>::new(bookmarks.clone(), scroll.clone(), 1, window, cx);
        container = container.child(
            uniform_list("hb-bookmarks-drawer-rows", count, move |range, _, cx| {
                range
                    .map(|idx| {
                        div().w_full().child(render_drawer_row(
                            idx,
                            &bookmarks[idx],
                            &palette,
                            &ui,
                            messages,
                            dispatch.clone(),
                            &stops,
                            cx,
                        ))
                    })
                    .collect()
            })
            .track_scroll(&scroll)
            .flex_1()
            .min_h_0()
            .w_full(),
        );
    }
    container.into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
