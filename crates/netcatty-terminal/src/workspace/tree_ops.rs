use super::*;

/// Directional drop target when dragging a session/tab over a workspace pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDropPosition {
    Left,
    Right,
    Top,
    Bottom,
}

/// Normalized `[0.0..=1.0]` layout rectangle for pure geometry tests & hit testing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaneRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Divider handle geometry between adjacent split children.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitDividerHandle {
    pub split_id: String,
    pub index: usize,
    pub direction: SplitDirection,
    pub rect: PaneRect,
}

/// Recursive workspace split tree matching official `domain/models/workspace.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SplitWorkspaceNode {
    Pane {
        id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    Split {
        id: String,
        direction: SplitDirection,
        children: Vec<SplitWorkspaceNode>,
        #[serde(default)]
        sizes: Vec<f32>,
    },
}

// Split sizes are relative weights. Electron uses equal shares when a
// restored list is incomplete. A floor on individual weights before division
// would make [0.001, 0.003] render differently from [1, 3].
fn weight_total(sizes: &[f32], count: usize) -> Option<f32> {
    if sizes.len() != count || sizes.iter().any(|s| !s.is_finite() || *s <= 0.) {
        return None;
    }
    let total = sizes.iter().sum::<f32>();
    (total.is_finite() && total > 0.).then_some(total)
}

pub(super) fn split_share(sizes: &[f32], count: usize) -> impl Fn(usize) -> f32 + '_ {
    let total = weight_total(sizes, count);
    move |index| match total {
        Some(sum) => sizes[index] / sum,
        None => 1. / count.max(1) as f32,
    }
}

fn normalize_weights(sizes: &mut Vec<f32>, count: usize) {
    if let Some(sum) = weight_total(sizes, count) {
        for size in sizes {
            *size /= sum;
        }
    } else {
        *sizes = vec![1. / count as f32; count];
    }
}

impl SplitWorkspaceNode {
    pub fn empty() -> Self {
        Self::Split {
            id: Uuid::new_v4().to_string(),
            direction: SplitDirection::Vertical,
            children: Vec::new(),
            sizes: Vec::new(),
        }
    }

    pub fn pane(session_id: impl Into<String>) -> Self {
        Self::Pane {
            id: Uuid::new_v4().to_string(),
            session_id: session_id.into(),
        }
    }

    pub fn collect_session_ids(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_into(&mut out);
        out
    }

    pub(super) fn collect_into(&self, out: &mut Vec<String>) {
        match self {
            Self::Pane { session_id, .. } => out.push(session_id.clone()),
            Self::Split { children, .. } => {
                for ch in children {
                    ch.collect_into(out);
                }
            }
        }
    }

    pub(super) fn first_session_matching(&self, accept: &impl Fn(&str) -> bool) -> Option<&str> {
        match self {
            Self::Pane { session_id, .. } => accept(session_id).then_some(session_id),
            Self::Split { children, .. } => children.iter().find_map(|c| c.first_session_matching(accept)),
        }
    }

    pub fn pane_count(&self) -> usize {
        match self {
            Self::Pane { .. } => 1,
            Self::Split { children, .. } => children.iter().map(Self::pane_count).sum(),
        }
    }

    /// Append at the root, preserving nested geometry and equalizing only root siblings.
    pub fn append_root_pane(&mut self, session_id: &str) {
        if self.first_session_matching(&|id| id == session_id).is_some() {
            return;
        }
        let pane = Self::pane(session_id);
        if self.pane_count() == 0 {
            *self = pane;
        } else if let Self::Split { children, sizes, .. } = self {
            children.push(pane);
            *sizes = vec![1.0 / children.len() as f32; children.len()];
        } else {
            *self = Self::Split {
                id: Uuid::new_v4().to_string(),
                direction: SplitDirection::Horizontal,
                children: vec![self.clone(), pane],
                sizes: vec![0.5, 0.5],
            };
        }
    }

    /// Split the pane owning `target_session_id` in `direction`, inserting `new_session_id`
    /// either before (`insert_before = true`) or after (`insert_before = false`).
    pub fn split_session(
        &mut self,
        target_session_id: &str,
        new_session_id: impl Into<String>,
        direction: SplitDirection,
        insert_before: bool,
    ) -> bool {
        let new_session_id = new_session_id.into();
        match self {
            Self::Pane { session_id, .. } if session_id == target_session_id => {
                let existing = self.clone();
                let added = Self::pane(new_session_id);
                let children = if insert_before {
                    vec![added, existing]
                } else {
                    vec![existing, added]
                };
                *self = Self::Split {
                    id: Uuid::new_v4().to_string(),
                    direction,
                    children,
                    sizes: vec![0.5, 0.5],
                };
                true
            }
            Self::Pane { .. } => false,
            Self::Split { children, .. } => {
                // Electron `insertPaneIntoWorkspace` always wraps the target pane in a new
                // 1:1 split (`createSplitFromPane`) instead of adding a root sibling.
                for child in children.iter_mut() {
                    if child.split_session(
                        target_session_id,
                        new_session_id.clone(),
                        direction,
                        insert_before,
                    ) {
                        return true;
                    }
                }
                false
            }
        }
    }

    /// Remove `target_session_id` from the tree, matching `pruneWorkspaceNode`
    /// (`domain/workspace.ts`, used by `removeSessionFromWorkspace`).
    ///
    /// A split that loses a direct child equalizes the surviving siblings.
    /// A split whose prune happened only inside a descendant keeps its ratios.
    /// A one-child split collapses to that child. Returns `None` when the
    /// removed pane was the whole tree.
    pub fn remove_session(self, target_session_id: &str) -> Option<Self> {
        self.remove_session_inner(target_session_id, false)
    }

    pub fn prune_restored_session(self, target_session_id: &str) -> Option<Self> {
        self.remove_session_inner(target_session_id, true)
    }

    pub(super) fn remove_session_inner(self, target_session_id: &str, preserve_ratios: bool) -> Option<Self> {
        match self {
            Self::Pane { ref session_id, .. } => {
                if session_id == target_session_id {
                    None
                } else {
                    Some(self)
                }
            }
            Self::Split {
                id,
                direction,
                children,
                sizes,
            } => {
                let size_list: Vec<f32> = if sizes.len() == children.len()
                    && (!preserve_ratios || sizes.iter().all(|v| v.is_finite() && *v > 0.0))
                {
                    sizes
                } else {
                    let each = 1.0 / (children.len().max(1) as f32);
                    vec![each; children.len()]
                };
                let mut kept_children = Vec::with_capacity(children.len());
                let mut kept_sizes = Vec::with_capacity(size_list.len());
                let mut removed_direct_child = false;
                for (idx, child) in children.into_iter().enumerate() {
                    if let Some(next_child) = child.remove_session_inner(target_session_id, preserve_ratios) {
                        kept_children.push(next_child);
                        kept_sizes.push(size_list.get(idx).copied().unwrap_or(1.0));
                    } else {
                        removed_direct_child = true;
                    }
                }
                match kept_children.len() {
                    0 => None,
                    1 => kept_children.into_iter().next(),
                    _ => {
                        let next_sizes = if removed_direct_child && !preserve_ratios {
                            let equal = 1.0 / (kept_children.len() as f32);
                            vec![equal; kept_children.len()]
                        } else {
                            let sum: f32 = kept_sizes.iter().sum::<f32>().max(0.001);
                            kept_sizes.into_iter().map(|size| size / sum).collect()
                        };
                        Some(Self::Split {
                            id,
                            direction,
                            children: kept_children,
                            sizes: next_sizes,
                        })
                    }
                }
            }
        }
    }

    /// Adjust the ratio between `children[index]` and `children[index + 1]` inside `split_id`,
    /// enforcing a minimum pane ratio (`0.15`) so panes can never collapse to zero width/height.
    pub fn resize_split(&mut self, split_id: &str, index: usize, delta_ratio: f32) -> bool {
        match self {
            Self::Pane { .. } => false,
            Self::Split {
                id,
                children,
                sizes,
                ..
            } => {
                if id == split_id && index + 1 < children.len() {
                    normalize_weights(sizes, children.len());
                    let pair = sizes[index] + sizes[index + 1];
                    let min_ratio = (pair * SPLIT_MIN_RATIO).min(pair * 0.45);
                    let next_first = (sizes[index] + delta_ratio).clamp(min_ratio, pair - min_ratio);
                    sizes[index] = next_first;
                    sizes[index + 1] = pair - next_first;
                    return true;
                }
                for ch in children.iter_mut() {
                    if ch.resize_split(split_id, index, delta_ratio) {
                        return true;
                    }
                }
                false
            }
        }
    }

    /// Return the normalized `(sizes[index], sizes[index + 1])` pair for `split_id`.
    pub fn find_split_pair_sizes(&self, split_id: &str, index: usize) -> Option<(f32, f32)> {
        match self {
            Self::Pane { .. } => None,
            Self::Split {
                id,
                children,
                sizes,
                ..
            } => {
                if id == split_id && index + 1 < children.len() {
                    let share = split_share(sizes, children.len());
                    let a = share(index);
                    let b = share(index + 1);
                    return Some((a, b));
                }
                for ch in children {
                    if let Some(pair) = ch.find_split_pair_sizes(split_id, index) {
                        return Some(pair);
                    }
                }
                None
            }
        }
    }

    /// Set the normalized pair `(first, second)` for `children[index]` and `children[index + 1]`
    /// inside `split_id`, keeping the split's sizes normalized.
    pub fn set_split_pair_sizes(
        &mut self,
        split_id: &str,
        index: usize,
        first: f32,
        second: f32,
    ) -> bool {
        if !first.is_finite() || !second.is_finite() || first <= 0. || second <= 0. {
            return false;
        }
        match self {
            Self::Pane { .. } => false,
            Self::Split {
                id,
                children,
                sizes,
                ..
            } => {
                if id == split_id && index + 1 < children.len() {
                    normalize_weights(sizes, children.len());
                    sizes[index] = first;
                    sizes[index + 1] = second;
                    return true;
                }
                for ch in children.iter_mut() {
                    if ch.set_split_pair_sizes(split_id, index, first, second) {
                        return true;
                    }
                }
                false
            }
        }
    }

    /// Collect all leaf session IDs contained within the split node with `split_id`.
    pub fn find_split_session_ids(&self, split_id: &str) -> Option<Vec<String>> {
        match self {
            Self::Pane { .. } => None,
            Self::Split { id, children, .. } => {
                if id == split_id {
                    return Some(self.collect_session_ids());
                }
                for ch in children {
                    if let Some(found) = ch.find_split_session_ids(split_id) {
                        return Some(found);
                    }
                }
                None
            }
        }
    }

    /// Return the normalized `[0..1]` rectangle owned by the split container `split_id`.
    pub fn find_split_rect(&self, split_id: &str) -> Option<PaneRect> {
        self.find_split_rect_in(
            split_id,
            PaneRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
        )
    }

    pub(super) fn find_split_rect_in(&self, split_id: &str, area: PaneRect) -> Option<PaneRect> {
        let Self::Split {
            id,
            direction,
            children,
            sizes,
        } = self
        else {
            return None;
        };
        if id == split_id {
            return Some(area);
        }
        let share = split_share(sizes, children.len());
        let mut cursor = 0.0f32;
        for (i, ch) in children.iter().enumerate() {
            let frac = share(i);
            let child_rect = match direction {
                SplitDirection::Horizontal => PaneRect {
                    x: area.x + area.w * cursor,
                    y: area.y,
                    w: area.w * frac,
                    h: area.h,
                },
                SplitDirection::Vertical => PaneRect {
                    x: area.x,
                    y: area.y + area.h * cursor,
                    w: area.w,
                    h: area.h * frac,
                },
            };
            cursor += frac;
            if let Some(found) = ch.find_split_rect_in(split_id, child_rect) {
                return Some(found);
            }
        }
        None
    }

    /// Relocate an existing pane `source_session_id` to a new split position around
    /// `hint.target_session_id`. Returns `None` if source == target or either pane is missing.
    pub fn move_session_to_hint(
        &self,
        source_session_id: &str,
        hint: &SplitDropHint,
    ) -> Option<Self> {
        if source_session_id == hint.target_session_id {
            return None;
        }
        let ids = self.collect_session_ids();
        if !ids.iter().any(|id| id == source_session_id)
            || !ids.iter().any(|id| id == &hint.target_session_id)
        {
            return None;
        }
        let mut without_source = self.clone().remove_session(source_session_id)?;
        let (direction, insert_before) = split_axis_for_position(hint.position);
        if without_source.split_session(
            &hint.target_session_id,
            source_session_id.to_string(),
            direction,
            insert_before,
        ) {
            Some(without_source)
        } else {
            None
        }
    }

    /// Compute normalized `[0..1]` rects for every leaf session pane.
    pub fn compute_pane_rects(&self) -> Vec<(String, PaneRect)> {
        let mut out = Vec::new();
        self.collect_rects(
            PaneRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            &mut out,
        );
        out
    }

    pub(super) fn collect_rects(&self, area: PaneRect, out: &mut Vec<(String, PaneRect)>) {
        match self {
            Self::Pane { session_id, .. } => out.push((session_id.clone(), area)),
            Self::Split {
                direction,
                children,
                sizes,
                ..
            } => {
                if children.is_empty() {
                    return;
                }
                let share = split_share(sizes, children.len());
                let mut cursor = 0.0f32;
                for (i, ch) in children.iter().enumerate() {
                    let frac = share(i);
                    let child_rect = match direction {
                        SplitDirection::Horizontal => PaneRect {
                            x: area.x + area.w * cursor,
                            y: area.y,
                            w: area.w * frac,
                            h: area.h,
                        },
                        SplitDirection::Vertical => PaneRect {
                            x: area.x,
                            y: area.y + area.h * cursor,
                            w: area.w,
                            h: area.h * frac,
                        },
                    };
                    cursor += frac;
                    ch.collect_rects(child_rect, out);
                }
            }
        }
    }

    /// Compute all divider handles between adjacent split children.
    pub fn compute_split_handles(&self) -> Vec<SplitDividerHandle> {
        let mut out = Vec::new();
        self.collect_handles(
            PaneRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            &mut out,
        );
        out
    }

    pub(super) fn collect_handles(&self, area: PaneRect, out: &mut Vec<SplitDividerHandle>) {
        if let Self::Split {
            id,
            direction,
            children,
            sizes,
        } = self
        {
            if children.is_empty() {
                return;
            }
            let share = split_share(sizes, children.len());
            let mut cursor = 0.0f32;
            for (i, ch) in children.iter().enumerate() {
                let frac = share(i);
                let child_rect = match direction {
                    SplitDirection::Horizontal => PaneRect {
                        x: area.x + area.w * cursor,
                        y: area.y,
                        w: area.w * frac,
                        h: area.h,
                    },
                    SplitDirection::Vertical => PaneRect {
                        x: area.x,
                        y: area.y + area.h * cursor,
                        w: area.w,
                        h: area.h * frac,
                    },
                };
                ch.collect_handles(child_rect, out);
                cursor += frac;
                if i + 1 < children.len() {
                    let handle_rect = match direction {
                        SplitDirection::Horizontal => PaneRect {
                            x: area.x + area.w * cursor,
                            y: area.y,
                            w: 0.0,
                            h: area.h,
                        },
                        SplitDirection::Vertical => PaneRect {
                            x: area.x,
                            y: area.y + area.h * cursor,
                            w: area.w,
                            h: 0.0,
                        },
                    };
                    out.push(SplitDividerHandle {
                        split_id: id.clone(),
                        index: i,
                        direction: *direction,
                        rect: handle_rect,
                    });
                }
            }
        }
    }
}

