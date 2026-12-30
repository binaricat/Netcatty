use super::*;
use std::collections::HashMap;

/// Like SystemPanelList, keep every row mounted. Only the order and scroll
/// position survive a refresh, never a previous snapshot's action targets.
#[derive(Default)]
pub(super) struct PollList {
    order: Vec<String>,
    token: String,
    visible: Vec<String>,
    scroll: ScrollHandle,
}

impl PollList {
    pub fn for_panel(
        state: &SystemManagerPanelState,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let key = SharedString::from(format!(
            "sp-list-{:?}-{:?}",
            state.active_tab, state.source_attempt
        ));
        window.use_keyed_state(key, cx, |_, _| Self::default())
    }

    pub fn arrange<'a, T>(
        &mut self,
        mut rows: Vec<&'a T>,
        token: String,
        row_height: f32,
        viewport_height: f32,
        key: impl Fn(&T) -> String,
        compare: impl Fn(&T, &T) -> Ordering,
        visible: impl Fn(&T) -> bool,
    ) -> (Vec<&'a T>, ScrollHandle) {
        let restored = (self.token == token && self.order.len() == rows.len())
            .then(|| {
                let mut by_key: HashMap<_, _> = rows.iter().map(|&row| (key(row), row)).collect();
                self.order
                    .iter()
                    .map(|id| by_key.remove(id))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten();
        if let Some(ordered) = restored {
            rows = ordered;
        } else {
            rows.sort_by(|a, b| compare(a, b));
            self.order = rows.iter().map(|row| key(row)).collect();
            self.token = token;
        }
        rows.retain(|row| visible(row));
        let next: Vec<_> = rows.iter().map(|row| key(row)).collect();
        if self.visible != next {
            self.anchor(&next, row_height, viewport_height);
            self.visible = next;
        }
        (rows, self.scroll.clone())
    }

    fn anchor(&self, next: &[String], row_height: f32, viewport_height: f32) {
        let mut offset = self.scroll.offset();
        if next.is_empty() {
            self.scroll.set_offset(Default::default());
        } else if offset.y < px(0.) {
            let measured_h = f32::from(self.scroll.bounds().size.height);
            let height = if measured_h > 0. {
                measured_h
            } else {
                viewport_height
            };
            let top = f32::from(-offset.y);
            let old_max = (self.visible.len() as f32 * row_height - height).max(0.);
            let new_max = (next.len() as f32 * row_height - height).max(0.);
            if old_max > 0. && (top - old_max).abs() < 0.5 {
                offset.y = px(-new_max);
                self.scroll.set_offset(offset);
                return;
            }
            // Retain the first surviving visible row at its old screen position.
            let first = (top / row_height).floor().max(0.) as usize;
            let last = ((top + height) / row_height).ceil().max(0.) as usize;
            let mut anchored = false;
            for i in first..last.min(self.visible.len()) {
                let row_bottom = (i + 1) as f32 * row_height;
                if row_bottom <= top {
                    continue;
                }
                let row_top = i as f32 * row_height;
                if row_top >= top + height {
                    break;
                }
                if let Some(j) = next.iter().position(|id| Some(id) == self.visible.get(i)) {
                    let next_y = (f32::from(offset.y) + row_height * (i as f32 - j as f32))
                        .clamp(-new_max, 0.);
                    offset.y = px(next_y);
                    self.scroll.set_offset(offset);
                    anchored = true;
                    break;
                }
            }
            if !anchored && top > new_max {
                offset.y = px(-new_max);
                self.scroll.set_offset(offset);
            }
        }
    }
}
