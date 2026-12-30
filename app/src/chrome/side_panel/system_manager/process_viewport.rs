use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::ops::Range;

pub(super) const ROW_HEIGHT: f32 = 56.;
pub(super) const DETAIL_HEIGHT: f32 = 112.;
pub(super) const POLL_ROW_HEIGHT: f32 = 54.;
const OVERSCAN: usize = 8;

#[derive(Debug, PartialEq)]
struct Layout {
    count: usize,
    expanded: Option<usize>,
}

impl Layout {
    fn top(&self, index: usize) -> f32 {
        ROW_HEIGHT * index as f32
            + if self.expanded.is_some_and(|row| row < index) {
                DETAIL_HEIGHT
            } else {
                0.
            }
    }

    fn range(&self, offset: f32, height: f32) -> Range<usize> {
        let top = offset.clamp(0., (self.top(self.count) - height).max(0.));
        let mut first = (top / ROW_HEIGHT) as usize;
        while first > 0 && self.top(first) > top {
            first -= 1;
        }
        let start = first.saturating_sub(OVERSCAN);
        let bottom = top + height + OVERSCAN as f32 * 40.;
        let mut end = first;
        while end < self.count && self.top(end) < bottom {
            end += 1;
        }
        start..(end + OVERSCAN).min(self.count)
    }
}

pub(super) struct ProcessViewport {
    pub range: Range<usize>,
    layout: Layout,
    scroll: ScrollHandle,
    height: Pixels,
}

impl ProcessViewport {
    pub fn new(
        attempt: Option<uuid::Uuid>,
        rows: &[&ProcessRow],
        selected: Option<u32>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let key = SharedString::from(format!("sp-process-scroll-{attempt:?}"));
        let scroll = window
            .use_keyed_state(key, cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let height = scroll.bounds().size.height;
        let layout = Layout {
            count: rows.len(),
            expanded: selected.and_then(|pid| rows.iter().position(|row| row.pid == pid)),
        };
        if rows.is_empty() {
            scroll.set_offset(point(px(0.), px(0.)));
        }
        let range = layout.range(
            f32::from(-scroll.offset().y),
            f32::from(if height > px(0.) {
                height
            } else {
                window.viewport_size().height
            }),
        );
        Self {
            range,
            layout,
            scroll,
            height,
        }
    }

    pub fn render(
        self,
        rows: impl Iterator<Item = AnyElement>,
        muted: Hsla,
        window: &mut Window,
    ) -> AnyElement {
        let Self {
            range,
            layout,
            scroll,
            height,
        } = self;
        let total = layout.top(layout.count);
        let gutter = if total > f32::from(height) { 10. } else { 0. };
        let owner = window.current_view();
        let measured_scroll = scroll.clone();
        let content = div()
            .id("sp-sys-processes-list")
            .debug_selector(|| "sp-sys-processes-list".into())
            .track_scroll(&scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .relative()
                    .h(px(total))
                    .w_full()
                    .child(
                        canvas(
                            move |_, w, _| {
                                let measured = measured_scroll.bounds().size.height;
                                if height != measured {
                                    w.on_next_frame(move |_, cx| cx.notify(owner));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .children(range.zip(rows).map(|(index, row)| {
                        div()
                            .absolute()
                            .left_0()
                            .right(px(gutter))
                            .top(px(layout.top(index)))
                            .h(px(layout.top(index + 1) - layout.top(index)))
                            .child(row)
                    })),
            );
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(content)
            .when(gutter > 0., |el| {
                el.child(
                    Scrollbar::vertical(&scroll)
                        .id("sp-process-scrollbar")
                        .mode(ScrollbarMode::Always)
                        .styles(move |styles| {
                            styles
                                .track(|s| s.bg(Hsla::transparent_black()))
                                .thumb(move |s| {
                                    s.bg(muted.alpha(0.32))
                                        .width(px(4.))
                                        .inset(px(3.))
                                        .radius(px(2.))
                                })
                        }),
                )
            })
            .into_any_element()
    }
}

pub(super) struct FixedListViewport {
    pub range: Range<usize>,
    count: usize,
    row_height: f32,
    scroll: ScrollHandle,
    height: Pixels,
}

impl FixedListViewport {
    fn compute_range(count: usize, row_height: f32, offset: f32, height: f32) -> Range<usize> {
        if count == 0 {
            return 0..0;
        }
        let total = count as f32 * row_height;
        let top = offset.clamp(0., (total - height).max(0.));
        let first = ((top / row_height).floor().max(0.) as usize).min(count);
        let start = first.saturating_sub(OVERSCAN);
        let visible_end = (((top + height) / row_height).ceil().max(0.) as usize).min(count);
        start..(visible_end + OVERSCAN).min(count)
    }

    pub fn new(
        count: usize,
        row_height: f32,
        scroll: ScrollHandle,
        window: &mut Window,
    ) -> Self {
        let height = scroll.bounds().size.height;
        if count == 0 {
            scroll.set_offset(point(px(0.), px(0.)));
        }
        let range = Self::compute_range(
            count,
            row_height,
            f32::from(-scroll.offset().y),
            f32::from(if height > px(0.) {
                height
            } else {
                window.viewport_size().height
            }),
        );
        Self {
            range,
            count,
            row_height,
            scroll,
            height,
        }
    }

    pub fn render(
        self,
        id: &'static str,
        rows: impl Iterator<Item = AnyElement>,
        window: &mut Window,
    ) -> AnyElement {
        let Self {
            range,
            count,
            row_height,
            scroll,
            height,
        } = self;
        let total = count as f32 * row_height;
        let owner = window.current_view();
        let measured_scroll = scroll.clone();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .track_scroll(&scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .relative()
                    .h(px(total))
                    .w_full()
                    .child(
                        canvas(
                            move |_, w, _| {
                                let measured = measured_scroll.bounds().size.height;
                                if height != measured {
                                    w.on_next_frame(move |_, cx| cx.notify(owner));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .children(range.zip(rows).map(|(index, row)| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(index as f32 * row_height))
                            .h(px(row_height))
                            .child(row)
                    })),
            )
            .into_any_element()
    }
}

pub(super) struct SyncedListState {
    layout: ListState,
    keys: Vec<String>,
    uniform_height: Pixels,
}

impl SyncedListState {
    pub fn for_key(
        key: impl Into<ElementId>,
        overdraw: Pixels,
        uniform_height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        window.use_keyed_state(key, cx, |_, _| Self {
            layout: ListState::new(0, ListAlignment::Top, overdraw)
                .with_uniform_item_height(uniform_height),
            keys: Vec::new(),
            uniform_height,
        })
    }

    pub fn sync(&mut self, next: Vec<String>) -> ListState {
        if next.is_empty() {
            if !self.keys.is_empty() {
                self.layout.reset(0);
                self.keys.clear();
            }
            return self.layout.clone();
        }
        let prefix = self
            .keys
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.keys[prefix..]
            .iter()
            .rev()
            .zip(next[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if prefix == 0 && suffix == 0 {
            self.layout
                .reset_with_uniform_height(next.len(), self.uniform_height);
            self.keys = next;
        } else if prefix + suffix != self.keys.len() || prefix + suffix != next.len() {
            self.layout.splice(
                prefix..self.keys.len() - suffix,
                next.len() - prefix - suffix,
            );
            self.keys = next;
        }
        self.layout.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{FixedListViewport, Layout};

    #[test]
    fn fixed_viewport_range_covers_visible_and_clamps_bounds() {
        assert_eq!(FixedListViewport::compute_range(0, 54., 0., 500.), 0..0);
        assert_eq!(FixedListViewport::compute_range(240, 54., 0., 540.), 0..18);
        assert_eq!(
            FixedListViewport::compute_range(240, 54., 6480., 540.),
            112..138
        );
        assert_eq!(
            FixedListViewport::compute_range(240, 54., 99999., 540.),
            222..240
        );
    }

    #[test]
    fn expanded_memory_rounds_half_tenths_like_to_fixed() {
        use super::domain::format_kb;
        assert_eq!(format_kb(1023), "1023 KB");
        assert_eq!(format_kb(32000), "31.3 MB");
        assert_eq!(format_kb(1280 * 1024), "1.3 GB");
    }

    #[test]
    fn range_matches_electron_at_both_ends_and_across_expansion() {
        let mut layout = Layout {
            count: 240,
            expanded: None,
        };
        assert_eq!(layout.range(0., 695.), 0..27);
        assert_eq!(layout.range(6720., 695.), 112..147);
        assert_eq!(layout.range(12745., 695.), 219..240);
        layout.expanded = Some(120);
        assert_eq!(layout.top(121), 6888.);
        assert_eq!(layout.range(6720., 695.), 112..145);
        assert_eq!(layout.range(6887., 695.).start, 112);
        assert_eq!(layout.range(6888., 695.).start, 113);
        layout.expanded = None;
        layout.count = 21;
        assert_eq!(layout.range(12745., 695.), 0..21);
        layout.count = 0;
        assert_eq!(layout.range(12745., 695.), 0..0);
    }
}
