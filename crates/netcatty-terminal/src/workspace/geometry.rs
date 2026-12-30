use super::*;

/// Determine directional drag-to-split zone from normalized pointer position `(nx, ny)` in `[0..1]`.
///
/// Electron `computeSplitHint` compares the distance from the pane centre on both axes:
/// `|relX - 0.5| > |relY - 0.5|` picks the side (left / right), otherwise the stack
/// (top / bottom). A tie resolves to top / bottom.
/// Direction for keyboard focus movement between panes (Electron `FocusDirection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusDirection {
    Left,
    Right,
    Up,
    Down,
}

impl FocusDirection {
    pub(super) fn from_key(key: &str) -> Option<Self> {
        match key {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }
}

/// Port of Electron `getNextFocusSessionId` (`domain/workspace.ts`): normalized pane rects,
/// candidates strictly on the requested side (wrapping to the far edge when none), then the
/// closest centre with a 2x penalty for candidates that do not overlap on the other axis.
pub fn next_focus_session_id(
    root: &SplitWorkspaceNode,
    current_session_id: &str,
    direction: FocusDirection,
) -> Option<String> {
    let positions = root.compute_pane_rects();
    let current = positions.iter().find(|(id, _)| id == current_session_id)?.1;
    let others: Vec<&(String, PaneRect)> = positions
        .iter()
        .filter(|(id, _)| id != current_session_id)
        .collect();
    if others.is_empty() {
        return None;
    }
    const EPS: f32 = 0.001;
    let candidates: Vec<&(String, PaneRect)> = match direction {
        FocusDirection::Left => {
            let mut list: Vec<_> = others
                .iter()
                .copied()
                .filter(|(_, r)| r.x + r.w <= current.x + EPS)
                .collect();
            if list.is_empty() {
                let max_x = others.iter().map(|(_, r)| r.x).fold(f32::NEG_INFINITY, f32::max);
                list = others.iter().copied().filter(|(_, r)| r.x >= max_x - EPS).collect();
            }
            list
        }
        FocusDirection::Right => {
            let mut list: Vec<_> = others
                .iter()
                .copied()
                .filter(|(_, r)| r.x >= current.x + current.w - EPS)
                .collect();
            if list.is_empty() {
                let min_x = others.iter().map(|(_, r)| r.x).fold(f32::INFINITY, f32::min);
                list = others.iter().copied().filter(|(_, r)| r.x <= min_x + EPS).collect();
            }
            list
        }
        FocusDirection::Up => {
            let mut list: Vec<_> = others
                .iter()
                .copied()
                .filter(|(_, r)| r.y + r.h <= current.y + EPS)
                .collect();
            if list.is_empty() {
                let max_y = others.iter().map(|(_, r)| r.y).fold(f32::NEG_INFINITY, f32::max);
                list = others.iter().copied().filter(|(_, r)| r.y >= max_y - EPS).collect();
            }
            list
        }
        FocusDirection::Down => {
            let mut list: Vec<_> = others
                .iter()
                .copied()
                .filter(|(_, r)| r.y >= current.y + current.h - EPS)
                .collect();
            if list.is_empty() {
                let min_y = others.iter().map(|(_, r)| r.y).fold(f32::INFINITY, f32::min);
                list = others.iter().copied().filter(|(_, r)| r.y <= min_y + EPS).collect();
            }
            list
        }
    };
    let current_cx = current.x + current.w / 2.0;
    let current_cy = current.y + current.h / 2.0;
    let horizontal = matches!(direction, FocusDirection::Left | FocusDirection::Right);
    let mut best: Option<(&String, f32)> = None;
    for (id, rect) in &candidates {
        let cx = rect.x + rect.w / 2.0;
        let cy = rect.y + rect.h / 2.0;
        let score = if horizontal {
            let overlap = (current.y + current.h).min(rect.y + rect.h) > current.y.max(rect.y);
            (cx - current_cx).abs() + if overlap { 0.0 } else { (cy - current_cy).abs() * 2.0 }
        } else {
            let overlap = (current.x + current.w).min(rect.x + rect.w) > current.x.max(rect.x);
            (cy - current_cy).abs() + if overlap { 0.0 } else { (cx - current_cx).abs() * 2.0 }
        };
        if best.is_none_or(|(_, best_score)| score < best_score) {
            best = Some((id, score));
        }
    }
    best.map(|(id, _)| id.clone())
}

pub fn drop_zone_for_normalized_point(nx: f32, ny: f32) -> SplitDropPosition {
    // Electron compares `Math.abs(relX - 0.5) > Math.abs(relY - 0.5)` on double-precision DOM
    // coordinates, so a pointer on the exact centre pixel of a pane ties and goes horizontal
    // (bottom). GPUI's X11 pointer position is quantised to 1/65535 of the window, which leaves
    // a sub-0.02px error (up to ~1e-4 of a 120px pane) and would break the tie either way, so
    // both the side branch and the top branch need a clear margin.
    const TIE_EPSILON: f32 = 2e-4;
    let dx = (nx - 0.5).abs();
    let dy = (ny - 0.5).abs();
    if dx > dy + TIE_EPSILON {
        if nx < 0.5 {
            SplitDropPosition::Left
        } else {
            SplitDropPosition::Right
        }
    } else if ny < 0.5 - TIE_EPSILON {
        SplitDropPosition::Top
    } else {
        SplitDropPosition::Bottom
    }
}

/// Split axis and insert order for a drop position.
pub fn split_axis_for_position(position: SplitDropPosition) -> (SplitDirection, bool) {
    match position {
        SplitDropPosition::Left => (SplitDirection::Horizontal, true),
        SplitDropPosition::Right => (SplitDirection::Horizontal, false),
        SplitDropPosition::Top => (SplitDirection::Vertical, true),
        SplitDropPosition::Bottom => (SplitDirection::Vertical, false),
    }
}

/// Active drag-to-split preview hint rendered over a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitDropHint {
    pub target_session_id: String,
    pub position: SplitDropPosition,
}

#[derive(PartialEq, Eq)]
pub struct PaneZoomShortcut(pub String);
impl gpui_kit::Global for PaneZoomShortcut {}

pub(super) static INTERACTION_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Monotonic stamp shared by terminal panes and side-panel panes, so the Quick Switcher can
/// tell which surface the user interacted with last (Electron `lastInteractedPaneRef`).
pub fn next_interaction_seq() -> u64 {
    INTERACTION_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Pure guard for pane magnification keyboard shortcut (#4168):
/// Bare `Esc` MUST NEVER exit pane magnification because it collides with Vim/TUI `Esc`.
pub fn is_pane_magnification_shortcut(key: &str, ctrl: bool, shift: bool, alt: bool, cmd: bool) -> bool {
    let k = key.to_ascii_lowercase();
    if k == "escape" {
        return false;
    }
    // Cmd+Shift+M on macOS, Ctrl+Shift+M or Alt+M on Linux/Windows (#4331).
    (k == "m" && shift && (cmd || ctrl)) || (k == "m" && alt && !ctrl && !cmd)
}

/// Compute the updated `(first, second)` pixel sizes during a split divider drag.
///
/// Mirrors Electron `clampAdjacentPaneSizes`: `a = start_a + delta`, `b = start_b - delta`,
/// each clamped to `min(SPLIT_MIN_PANE_PX, dimension / 2)` while the pair total is preserved.
pub fn compute_split_drag_px_pair(
    start_a_px: f32,
    start_b_px: f32,
    delta_px: f32,
    dimension_px: f32,
) -> (f32, f32) {
    if !delta_px.is_finite() || dimension_px <= 0.0 {
        return (start_a_px, start_b_px);
    }
    let min_px = SPLIT_MIN_PANE_PX.min(dimension_px / 2.0);
    let mut a = start_a_px + delta_px;
    let mut b = start_b_px - delta_px;
    if a < min_px {
        b -= min_px - a;
        a = min_px;
    }
    if b < min_px {
        a -= min_px - b;
        b = min_px;
    }
    (a.max(min_px), b.max(min_px))
}

/// Normalized `(first, second)` weights for a divider drag on a split whose two adjacent
/// children start at `initial_a` / `initial_b` (normalized) inside `container_extent_px`.
pub fn compute_split_drag_ratio_pair(
    initial_a: f32,
    initial_b: f32,
    delta_px: f32,
    container_extent_px: f32,
) -> (f32, f32) {
    let pair = (initial_a + initial_b).max(0.0001);
    if container_extent_px <= 1.0 || !delta_px.is_finite() {
        return (initial_a, initial_b);
    }
    let (a_px, b_px) = compute_split_drag_px_pair(
        initial_a * container_extent_px,
        initial_b * container_extent_px,
        delta_px,
        container_extent_px,
    );
    let total = (a_px + b_px).max(0.0001);
    let next_a = pair * a_px / total;
    (next_a, (pair - next_a).max(0.0))
}

