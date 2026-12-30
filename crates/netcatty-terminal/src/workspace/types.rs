use super::*;

#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = netcatty_workspace, no_json)]
pub struct RequestAppendSession {
    pub workspace_id: String,
}

#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = netcatty_workspace, no_json)]
pub struct RequestPaneAction {
    pub session_id: String,
    pub command: PaneCommand,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaneCommand {
    Rename,
    Detach,
}

pub type FocusRowMenuHandler = Rc<dyn Fn(String, Point<Pixels>, &mut Window, &mut gpui_kit::App)>;

pub(super) struct FocusRowRename {
    pub(super) session_id: String,
    pub(super) input: Entity<InputState>,
    pub(super) _events: gpui_kit::Subscription,
}

/// Default width of the Focus Mode left session list sidebar (`224px`).
pub const FOCUS_SIDEBAR_DEFAULT_WIDTH: f32 = 224.0;
pub const FOCUS_SIDEBAR_MIN_WIDTH: f32 = 160.0;
pub const FOCUS_SIDEBAR_MAX_WIDTH: f32 = 480.0;
pub const FOCUS_SIDEBAR_HEADER_HEIGHT: f32 = 36.0;

/// Shared across workspaces, saved only when the pointer resize finishes (useStoredNumber).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusSidebarWidth(pub f32);
impl gpui_kit::Global for FocusSidebarWidth {}
impl gpui_kit::EventEmitter<FocusSidebarWidth> for SplitWorkspaceView {}

/// Emitted when an activated pane drag is released outside the workspace bounds.
/// Electron releases over the top tab bar detach the pane into a standalone tab.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneDragDroppedOutside {
    pub session_id: String,
    pub position: Point<Pixels>,
}
impl gpui_kit::EventEmitter<PaneDragDroppedOutside> for SplitWorkspaceView {}

/// Live pointer of an activated pane drag, published so the top tab bar can draw the
/// detach insertion line while the pointer is over the tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneDragPointer {
    pub session_id: String,
    pub position: Point<Pixels>,
}
impl gpui_kit::Global for PaneDragPointer {}

impl FocusSidebarWidth {
    pub const STORAGE_KEY: &'static str = "netcatty_workspace_focus_sidebar_width";

    pub fn from_saved(value: Option<&serde_json::Value>) -> Self {
        let width = value.and_then(|value| {
            if let Some(n) = value.as_f64() {
                return Some(n.trunc() as f32);
            }
            // The Electron storage adapter reads integer prefixes using parseInt(value, 10).
            let raw = value.as_str()?.trim_start();
            let digits = raw.trim_start_matches(['-', '+']);
            let sign_len = raw.len() - digits.len();
            if sign_len > 1 {
                return None;
            }
            let end = sign_len + digits.bytes().take_while(u8::is_ascii_digit).count();
            raw[..end].parse::<f32>().ok()
        });
        Self(width.unwrap_or(FOCUS_SIDEBAR_DEFAULT_WIDTH).clamp(FOCUS_SIDEBAR_MIN_WIDTH, FOCUS_SIDEBAR_MAX_WIDTH))
    }
}

/// Minimum and maximum clamped ratio for a dragged split pane pair (`0.15..=0.85`).
pub const SPLIT_MIN_RATIO: f32 = 0.15;
pub const SPLIT_MAX_RATIO: f32 = 0.85;
/// Pointer drag threshold (in pixels) before a pane drag handle activates drag-to-split
/// (Electron `useWorkspaceDetachPointerDrag`: `Math.hypot(dx, dy) < 4`).
pub(super) const PANE_DRAG_THRESHOLD_PX: f32 = 4.0;
/// Minimum pixel size of each pane in a dragged divider pair
/// (Electron `clampAdjacentPaneSizes`: `Math.min(120, dimension / 2)`).
pub const SPLIT_MIN_PANE_PX: f32 = 120.0;

/// Split axis used by `netcatty-terminal` layout trees.
///
/// Note: Electron `domain/workspace.ts` and `netcatty_domain::workspace::SplitDirection`
/// name the **divider** orientation (`Vertical` = left/right, `Horizontal` = top/bottom),
/// whereas `netcatty-terminal` names the **child flow** axis (`Horizontal` = left/right,
/// `Vertical` = top/bottom). Always convert across the domain/wire boundary via
/// [`SplitDirection::to_domain`] and [`SplitDirection::from_domain`] (`04c-092`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplitDirection {
    /// Side-by-side (left / right). Corresponds to domain/Electron `"vertical"`.
    Horizontal,
    /// Stacked (top / bottom). Corresponds to domain/Electron `"horizontal"`.
    Vertical,
}

impl SplitDirection {
    /// Convert to `netcatty_domain::workspace::SplitDirection` (Electron wire semantics).
    pub const fn to_domain(self) -> netcatty_domain::workspace::SplitDirection {
        match self {
            Self::Horizontal => netcatty_domain::workspace::SplitDirection::Vertical,
            Self::Vertical => netcatty_domain::workspace::SplitDirection::Horizontal,
        }
    }

    /// Convert from `netcatty_domain::workspace::SplitDirection` (Electron wire semantics).
    pub const fn from_domain(dir: netcatty_domain::workspace::SplitDirection) -> Self {
        match dir {
            netcatty_domain::workspace::SplitDirection::Vertical => Self::Horizontal,
            netcatty_domain::workspace::SplitDirection::Horizontal => Self::Vertical,
        }
    }
}

/// Workspace view mode (`split` tiled vs `focus` left session sidebar + single pane).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceViewMode {
    #[default]
    Split,
    Focus,
}

/// Unfocused pane visual indicator style (`dim` 0.82 opacity vs `border` primary outline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceFocusStyle {
    #[default]
    Dim,
    Border,
}

impl gpui_kit::Global for WorkspaceFocusStyle {}

impl WorkspaceFocusStyle {
    pub fn publish(value: &str, cx: &mut gpui_kit::App) {
        let next = if value == "border" { Self::Border } else { Self::Dim };
        if cx.try_global::<Self>() != Some(&next) {
            cx.set_global(next);
        }
    }
}

/// Which outer edges of the split tree a pane touches.
///
/// Matches `getWorkspacePaneOuterEdges`: a horizontal split is side by side,
/// and a vertical split is stacked. Only a bottom corner that also touches the
/// host window receives `--workspace-corner-bl/br-radius`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkspacePaneEdges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

pub fn workspace_pane_edges(root: &SplitWorkspaceNode, session_id: &str) -> WorkspacePaneEdges {
    fn walk(
        node: &SplitWorkspaceNode,
        edges: WorkspacePaneEdges,
        session_id: &str,
    ) -> Option<WorkspacePaneEdges> {
        match node {
            SplitWorkspaceNode::Pane { session_id: id, .. } => (*id == session_id).then_some(edges),
            SplitWorkspaceNode::Split {
                direction, children, ..
            } => {
                let count = children.len();
                for (index, child) in children.iter().enumerate() {
                    let child_edges = match direction {
                        SplitDirection::Horizontal => WorkspacePaneEdges {
                            left: edges.left && index == 0,
                            right: edges.right && index + 1 == count,
                            top: edges.top,
                            bottom: edges.bottom,
                        },
                        SplitDirection::Vertical => WorkspacePaneEdges {
                            left: edges.left,
                            right: edges.right,
                            top: edges.top && index == 0,
                            bottom: edges.bottom && index + 1 == count,
                        },
                    };
                    if let Some(found) = walk(child, child_edges, session_id) {
                        return Some(found);
                    }
                }
                None
            }
        }
    }
    walk(
        root,
        WorkspacePaneEdges {
            left: true,
            right: true,
            top: true,
            bottom: true,
        },
        session_id,
    )
    .unwrap_or_default()
}

/// Side-panel dock used only to decide whether the workspace still touches the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceDockEdge {
    Left,
    Right,
    Bottom,
}

/// `--window-corner-radius` applied to the workspace's outer bottom corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkspaceCornerRadii {
    pub bottom_left: Pixels,
    pub bottom_right: Pixels,
}

impl Default for WorkspaceCornerRadii {
    fn default() -> Self {
        Self {
            bottom_left: px(0.),
            bottom_right: px(0.),
        }
    }
}

impl gpui_kit::Global for WorkspaceCornerRadii {}

/// Inputs for `TerminalLayerView` `--workspace-corner-bl-radius` / `br-radius`.
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceCornerContext {
    pub window_radius: Pixels,
    pub compose_open: bool,
    pub focus_mode: bool,
    pub host_tree_open: bool,
    pub dock: Option<WorkspaceDockEdge>,
}

impl WorkspaceCornerRadii {
    /// macOS non-fullscreen windows use 10px. Linux, Windows, and fullscreen stay square.
    pub fn window_radius(macos: bool, fullscreen: bool) -> Pixels {
        if macos && !fullscreen { px(10.) } else { px(0.) }
    }

    pub fn resolve(ctx: WorkspaceCornerContext) -> Self {
        let touches_bottom = !ctx.compose_open && ctx.dock != Some(WorkspaceDockEdge::Bottom);
        let touches_left =
            !ctx.host_tree_open && !ctx.focus_mode && ctx.dock != Some(WorkspaceDockEdge::Left);
        let touches_right = ctx.dock != Some(WorkspaceDockEdge::Right);
        Self {
            bottom_left: if touches_bottom && touches_left {
                ctx.window_radius
            } else {
                px(0.)
            },
            bottom_right: if touches_bottom && touches_right {
                ctx.window_radius
            } else {
                px(0.)
            },
        }
    }
}

pub(super) fn focus_border_corners(edges: WorkspacePaneEdges, radii: WorkspaceCornerRadii) -> gpui_kit::Corners<Pixels> {
    let mut corners = gpui_kit::Corners::default();
    if edges.left && edges.bottom {
        corners.bottom_left = radii.bottom_left;
    }
    if edges.right && edges.bottom {
        corners.bottom_right = radii.bottom_right;
    }
    corners
}

