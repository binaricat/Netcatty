//! Keyboard navigation uses the logical collection, including rows outside
//! the virtualized viewport. Section offsets come from the viewport canvas.
use super::*;
use std::{cell::Cell, rc::Rc};

struct Target {
    item: VaultListItem,
    section: Section,
    top: f32,
    height: f32,
    depth: usize,
    expanded: Option<bool>,
}

pub(super) struct Navigation {
    targets: Vec<Target>,
    scroll: ScrollHandle,
    bounds: [Rc<Cell<(f32, f32)>>; 5],
    grid: bool,
    columns: usize,
    grouped: bool,
    current: Option<usize>,
}
impl Navigation {
    pub fn new(
        viewport: &HostViewport,
        mode: VaultViewMode,
        columns: u16,
        sort: VaultSortMode,
    ) -> Self {
        let grid = mode == VaultViewMode::Grid;
        Self {
            targets: vec![],
            scroll: viewport.scroll.clone(),
            bounds: viewport.bounds.clone(),
            grid,
            columns: if grid { columns.max(1) as usize } else { 1 },
            grouped: sort == VaultSortMode::Group,
            current: None,
        }
    }
    pub fn cards(&mut self, section: Section, items: impl Iterator<Item = VaultListItem>) {
        let height = if self.grid {
            VAULT_GRID_CARD_HEIGHT
        } else {
            VAULT_LIST_ROW_HEIGHT
        };
        let stride = height + if self.grid { 12. } else { 0. };
        for (n, item) in items.enumerate() {
            self.targets.push(Target {
                item,
                section,
                top: (n / self.columns) as f32 * stride,
                height,
                depth: 0,
                expanded: None,
            });
        }
    }
    pub fn grouped_row(&mut self, top: f32, height: f32, hosts: &[&HostEntry]) {
        for host in hosts {
            self.targets.push(Target {
                item: VaultListItem::Host(host.id.clone()),
                section: Section::Hosts,
                top,
                height,
                depth: 0,
                expanded: None,
            });
        }
    }
    pub fn tree(&mut self, item: VaultListItem, depth: usize, expanded: Option<bool>) {
        self.targets.push(Target {
            item,
            section: Section::Tree,
            top: self.targets.len() as f32 * 40.,
            height: 40.,
            depth,
            expanded,
        });
    }
    pub fn locate(&mut self, item: Option<&VaultListItem>) {
        self.current = item.and_then(|item| self.targets.iter().position(|t| &t.item == item));
    }
    fn focus(&self, index: usize) -> Option<VaultAction> {
        let target = self.targets.get(index)?;
        let (top, bottom) = self.bounds[target.section as usize].get();
        let dy = if target.top < top {
            top - target.top
        } else {
            (bottom - target.top - target.height).min(0.)
        };
        if dy != 0. {
            let mut offset = self.scroll.offset();
            offset.y += px(dy);
            self.scroll.set_offset(offset);
        }
        Some(VaultAction::FocusItem(target.item.clone()))
    }
    pub fn key(&self, key: &str, held: bool) -> Option<VaultAction> {
        let Some(i) = self.current else {
            return match key {
                "home" | "down" | "right" => self.focus(0),
                "end" | "up" | "left" => self.focus(self.targets.len().checked_sub(1)?),
                _ => None,
            };
        };
        let t = &self.targets[i];
        if matches!(key, "enter" | "space" | " ") {
            return (!held).then_some(VaultAction::OpenFocusedItem);
        }
        if t.section == Section::Tree && matches!(key, "left" | "right") {
            let right = key == "right";
            if let VaultListItem::Group(path) = &t.item {
                if t.expanded == Some(!right) {
                    return Some(VaultAction::ToggleTreeGroup(path.clone()));
                }
            }
            return if right {
                self.focus(
                    (i + 1..self.targets.len())
                        .next()
                        .filter(|n| self.targets[*n].depth > t.depth)?,
                )
            } else {
                self.focus((0..i).rev().find(|n| self.targets[*n].depth < t.depth)?)
            };
        }
        let start = self
            .targets
            .partition_point(|v| (v.section as usize) < (t.section as usize));
        let end = self
            .targets
            .partition_point(|v| (v.section as usize) <= (t.section as usize))
            - 1;
        let grouped = self.grouped && t.section == Section::Hosts;
        let back = matches!(key, "up" | "left");
        let next = match key {
            "home" => start,
            "end" => end,
            "left" if self.grid => i.saturating_sub(1).max(start),
            "right" if self.grid => (i + 1).min(end),
            "up" | "down" if self.grid && grouped => {
                let row = self.targets.partition_point(|v| {
                    (v.section as usize) < (t.section as usize)
                        || (v.section == t.section && v.top < t.top)
                });
                let after = self.targets.partition_point(|v| {
                    (v.section as usize) < (t.section as usize)
                        || (v.section == t.section && v.top <= t.top)
                });
                let col = i - row;
                if back && row > start {
                    let prev = self.targets[row - 1].top;
                    let first = (start..row)
                        .rev()
                        .take_while(|&n| self.targets[n].top == prev)
                        .last()?;
                    (first + col).min(row - 1)
                } else if !back && after <= end {
                    (after..=end)
                        .take_while(|&n| self.targets[n].top == self.targets[after].top)
                        .take(col + 1)
                        .last()?
                } else {
                    i
                }
            }
            "up" => i.saturating_sub(self.columns).max(start),
            "down" => (i + self.columns).min(end),
            _ => return None,
        };
        if next != i {
            return self.focus(next);
        }
        if matches!(key, "home" | "end") || (grouped && matches!(key, "left" | "right")) {
            return None;
        }
        if back {
            self.focus(start.checked_sub(1)?)
        } else {
            self.focus(end + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn host(id: &str) -> VaultListItem {
        VaultListItem::Host(id.into())
    }

    #[::core::prelude::v1::test]
    fn vault_collection_hidden_or_repeated_activation_is_ignored() {
        let mut nav = Navigation::new(
            &HostViewport::default(),
            VaultViewMode::List,
            1,
            VaultSortMode::Az,
        );
        nav.cards(Section::Hosts, [host("visible")].into_iter());
        nav.locate(Some(&host("hidden")));
        assert!(nav.key("enter", false).is_none());
        assert!(nav.key("space", false).is_none());
        nav.locate(Some(&host("visible")));
        assert!(nav.key("enter", true).is_none());
        assert!(nav.key("space", true).is_none());
        assert!(matches!(
            nav.key("space", false),
            Some(VaultAction::OpenFocusedItem)
        ));
        assert!(nav.key("right", false).is_none());
    }

    #[::core::prelude::v1::test]
    fn vault_collection_grouped_grid_vertical_arrows_skip_headers_and_clamp_columns() {
        let mut nav = Navigation::new(
            &HostViewport::default(),
            VaultViewMode::Grid,
            4,
            VaultSortMode::Group,
        );
        for (top, ids) in [
            (56., &["a", "b", "c"][..]),
            (192., &["d", "e"][..]),
            (328., &["f"][..]),
        ] {
            for id in ids {
                nav.targets.push(Target {
                    item: host(id),
                    section: Section::Hosts,
                    top,
                    height: 68.,
                    expanded: None,
                    depth: 0,
                });
            }
        }
        for (id, key, expected) in [
            ("c", "down", "e"),
            ("e", "down", "f"),
            ("f", "up", "d"),
            ("e", "up", "b"),
        ] {
            nav.locate(Some(&host(id)));
            assert!(
                matches!(nav.key(key,false),Some(VaultAction::FocusItem(item)) if item==host(expected))
            );
        }
    }
}
