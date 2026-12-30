//! Recursive split-pane terminal workspace (`SplitWorkspaceNode`, `SplitWorkspaceView`),
//! drag-to-split drop zones, pane magnification (NEVER bound to bare `Esc` per #4168),
//! unfocused dimming (0.82) / focus border mode, and Focus Mode resizable left session sidebar (`224px`).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    div, px, relative, Animation, AnimationExt as _, AnyElement, AppContext, Bounds, Context,
    DispatchPhase, Entity, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Window,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::themes::{default_dark_theme, hex_rgb, TerminalChromeColors};
use crate::view::TerminalView;


mod types;
mod tree_ops;
mod geometry;
mod view_lifecycle;
mod view_drag_input;
mod view_render_nodes;
mod view_render_root;

pub use types::*;
pub use tree_ops::*;
pub use geometry::*;
#[allow(unused_imports)]
use self::{geometry::*, tree_ops::*, types::*, view_render_root::*};

/// Divider drag preview. Only mouse-up updates the persisted layout.
#[derive(Debug, Clone)]
struct ActiveSplitDrag {
    split_id: String,
    index: usize,
    direction: SplitDirection,
    start_pointer: Point<Pixels>,
    initial_pixels: Vec<f32>,
    preview_delta: f32,
    container_extent_px: f32,
}

/// Active pane drag state for drag-to-split pane reorganization.
#[derive(Debug, Clone)]
struct ActivePaneDrag {
    source_session_id: String,
    start_pointer: Point<Pixels>,
    activated: bool,
}

/// Active drag state for resizing the Focus Mode left session sidebar.
#[derive(Debug, Clone)]
struct ActiveSidebarDrag {
    start_x: f32,
    initial_width: f32,
}

#[derive(Clone)]
struct FocusRowDrag {
    workspace_id: String,
    session_id: String,
    label: String,
}

impl Render for FocusRowDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(8.)).text_xs().child(self.label.clone())
    }
}

#[derive(PartialEq)]
struct FocusRowPreview {
    source: String,
    target: String,
    after: bool,
}

struct FocusRow {
    handle: gpui_kit::FocusHandle,
    index: Rc<Cell<usize>>,
    _focus: gpui_kit::Subscription,
}

/// Recursive GPUI split-pane workspace view supporting Split Mode, Focus Mode (`224px` sidebar),
/// pane magnification, focus border / unfocused dimming (`0.82`), live mouse-drag split divider
/// resizing, and drag-to-split overlay.
pub struct SplitWorkspaceView {
    pub custom_name: Option<String>,
    /// Electron `generatedTitle`: set when standalone session tabs were merged into this
    /// workspace by a drop. The tab label is then composed from the members' session titles
    /// (`"a/b"`, duplicates removed, pane-tree order) until the user renames the workspace.
    pub generated_title: bool,
    pub anchor_chat_id: Option<String>,
    pub workspace_id: String,
    pub root: SplitWorkspaceNode,
    pub view_mode: WorkspaceViewMode,
    pub focus_style: WorkspaceFocusStyle,
    pub focused_session_id: String,
    pub magnified_session_id: Option<String>,
    side_panel_visible: bool,
    pub last_focus_seq: u64,
    magnification_hint: Option<gpui_kit::Task<()>>,
    pub focus_sidebar_width: f32,
    pub focus_session_order: Vec<String>,
    pub drop_hint: Option<SplitDropHint>,
    pub panes: HashMap<String, Entity<TerminalView>>,
    sleeping: HashMap<String, (Entity<crate::engine::TerminalSessionEntity>, crate::view::TerminalViewCallbacks)>,
    compose_panel: Option<(String, Entity<WorkspaceComposePanel>)>,
    active_split_drag: Option<ActiveSplitDrag>,
    active_pane_drag: Option<ActivePaneDrag>,
    active_sidebar_drag: Option<ActiveSidebarDrag>,
    /// Session dragged over this workspace by another view (a top tab drag).
    external_drag_source: Option<String>,
    /// Last pointer position of an active drag, used to place the drag ghost.
    drag_pointer: Option<Point<Pixels>>,
    /// Focused pane before the drag handle was pressed, restored when the gesture ends
    /// (Electron keeps the previous focus: pressing the handle never focuses the pane).
    focus_before_pane_drag: Option<String>,
    /// Focused pane before the most recent `set_focused` call.
    previous_focused_session_id: Option<String>,
    /// Measured bounds of the panes region in window coordinates.
    workspace_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Divider handle (`split_id-index`) currently under the pointer.
    hovered_divider: Option<String>,
    /// Drop-indicator rect painted in the previous frame (workspace-local px) and the slide
    /// animation state. Electron keeps the indicator mounted while the hint moves and lets
    /// `transition-all duration-150` slide it; a fresh hint is inserted without a transition.
    indicator_prev_rect: Cell<Option<(f32, f32, f32, f32)>>,
    indicator_anim_from: Cell<Option<(f32, f32, f32, f32)>>,
    indicator_anim_seq: Cell<u64>,
    closed_pane_focus: Option<gpui_kit::FocusHandle>,
    pub on_focus_row_menu: Option<FocusRowMenuHandler>,
    /// The app owns host drag payloads. Session reorder stays in this crate.
    pub focus_sidebar_drop_target: Option<Rc<dyn Fn(gpui_kit::Div, &TerminalChromeColors) -> AnyElement>>,
    row_drag_preview: Option<FocusRowPreview>,
    row_focus: HashMap<String, FocusRow>,
    sidebar_scroll: gpui_kit::ScrollHandle,
    row_rename: Option<FocusRowRename>,
    sidebar_search: Option<(Entity<InputState>, gpui_kit::Subscription)>,
    pending_restore_keyboard_focus: bool,
}


#[cfg(test)]
#[path = "workspace_tests.rs"]
mod workspace_tests;
