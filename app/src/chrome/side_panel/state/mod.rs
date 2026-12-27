//! State model and pure state transitions for the dockable / splittable
//! terminal side panel (`domain/sidePanelLayout.ts` + all 8 built-in tools).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{Bounds, Pixels};
use netcatty_domain::host_tree::classify_distro_id;
use netcatty_domain::host_tree::DeviceClass;
use netcatty_domain::side_panel::{
    can_split_side_panel_pane_at_size, collect_side_panel_panes, create_side_panel_layout,
    focus_side_panel_pane, get_side_panel_node_minimum_pixels, get_side_panel_split_resize_bounds,
    select_side_panel_tool, split_side_panel_pane, BuiltinSidePanelTool,
    SidePanelDock as DomainSidePanelDock, SidePanelLayout as DomainSidePanelLayout,
    SidePanelNode as DomainSidePanelNode, SidePanelTool as DomainSidePanelTool,
    MIN_SIDE_PANEL_PANE_PIXELS, MIN_SIDE_PANEL_PANE_RATIO, SIDE_PANEL_SPLIT_DIVIDER_PIXELS,
};
use netcatty_domain::workspace::SplitDirection as DomainSplitDirection;
use parking_lot::Mutex;


mod layout;
mod tools_and_splits;
mod auto_open_and_remap;
mod tool_panels;
mod ai_state;
mod sysmgr_state;
mod notes_and_actions;
mod state_queries;
mod state_apply_workspace;
mod state_apply_tools;

pub use layout::*;
pub use tools_and_splits::*;
pub use auto_open_and_remap::*;
pub use tool_panels::*;
pub use ai_state::*;
pub use sysmgr_state::*;
pub use notes_and_actions::*;
#[allow(unused_imports)]
use self::{
    ai_state::*, auto_open_and_remap::*, layout::*, notes_and_actions::*, sysmgr_state::*, tool_panels::*, tools_and_splits::*,
};

#[derive(Debug, Clone)]
pub struct SidePanelState {
    pub open: bool,
    pub dock: SidePanelDock,
    /// Active dock's current size (`panel_width` for Left/Right, `panel_height` for Bottom).
    pub panel_size: f32,
    pub panel_width: f32,
    pub panel_height: f32,
    pub available_surface_width: f32,
    pub available_surface_height: f32,
    pub terminal_layer_width: f32,
    pub split_direction: SplitDirection,
    /// Flattened projection of the active tab's recursive split tree (for compatibility).
    pub panes: Vec<SidePanelPane>,
    pub focused_pane_id: String,
    pub toolbar_popover: Option<SidePanelToolbarPopover>,
    pub popover_selected_index: Option<usize>,

    /// Per-terminal-tab isolated layout state (`useTerminalSidePanelLayoutState.ts`).
    pub active_tab_id: String,
    pub tab_layouts: HashMap<String, DomainSidePanelLayout>,
    pub tab_open_tools: HashMap<String, DomainSidePanelTool>,
    pub tab_last_tool: HashMap<String, DomainSidePanelTool>,
    /// Per-tab retained System Manager snapshots (`sidepanel-044`, `sidepanel-108`).
    pub tab_system_states: HashMap<String, SystemManagerPanelState>,
    /// Per-tab retained AI side-panel snapshots across tab switch & workspace merge/dissolve (`sidepanel-106`).
    pub tab_ai_states: HashMap<String, AiChatPanelState>,
    /// Per-tab isolated SFTP side-panel state & sidebar tabs (`sidepanel-140`, `sidepanel-143`).
    pub tab_sftp_states: HashMap<String, SftpPanelState>,
    /// Warm per-session process list cache (`sidepanel-548`).
    pub process_cache: super::system_manager::process_cache::ProcessListCache,
    /// Only user-initiated zooms show the transient hint. Restoring a tab does not.
    pub(super) show_magnification_hint: bool,
    pub tab_magnified_pane: HashMap<String, MagnifiedSidePanelPane>,
    pub tab_last_pane_focus: HashMap<String, (String, u64)>,
    pub mounted_tabs_by_tool: HashMap<SidePanelTool, Vec<String>>,
    pub tab_layout: SidePanelTabLayout,
    pub plugin_pages: Vec<SidePanelPluginPage>,
    pub focused_session_protocol: Option<String>,
    pub remote_desktop_companion_sftp: bool,
    pub live_store: SidePanelLiveStore,
    pub pane_bounds: Arc<Mutex<HashMap<String, Bounds<Pixels>>>>,
    pub split_bounds: Arc<Mutex<HashMap<String, Bounds<Pixels>>>>,
    pub active_split_drag: Option<ActiveSidePanelSplitDrag>,
    pub last_closed_needs_terminal_refocus: bool,

    next_pane_seq: u32,
    next_split_seq: u32,

    pub sftp: SftpPanelState,
    pub browser: HostBrowserPanelState,
    /// Explicit pane closes only. Changing tabs or switching tools parks the browser.
    pub(crate) closed_browser_tabs: HashSet<String>,
    pub scripts: ScriptsPanelState,
    pub history: HistoryPanelState,
    pub theme_font: ThemeFontPanelState,
    pub ai: AiChatPanelState,
    pub system: SystemManagerPanelState,
    pub notes: NotesPanelState,
}

impl PartialEq for SidePanelState {
    fn eq(&self, other: &Self) -> bool {
        self.open == other.open
            && self.dock == other.dock
            && self.panel_size == other.panel_size
            && self.panel_width == other.panel_width
            && self.panel_height == other.panel_height
            && self.split_direction == other.split_direction
            && self.panes == other.panes
            && self.focused_pane_id == other.focused_pane_id
            && self.toolbar_popover == other.toolbar_popover
            && self.popover_selected_index == other.popover_selected_index
            && self.active_tab_id == other.active_tab_id
            && self.tab_layouts == other.tab_layouts
            && self.tab_open_tools == other.tab_open_tools
            && self.tab_last_tool == other.tab_last_tool
            && self.tab_system_states == other.tab_system_states
            && self.tab_ai_states == other.tab_ai_states
            && self.tab_sftp_states == other.tab_sftp_states
            && self.show_magnification_hint == other.show_magnification_hint
            && self.tab_magnified_pane == other.tab_magnified_pane
            && self.tab_last_pane_focus == other.tab_last_pane_focus
            && self.tab_layout == other.tab_layout
            && self.sftp == other.sftp
            && self.browser == other.browser
            && self.scripts == other.scripts
            && self.history == other.history
            && self.theme_font == other.theme_font
            && self.ai == other.ai
            && self.system == other.system
            && self.notes == other.notes
    }
}

impl Default for SidePanelState {
    fn default() -> Self {
        Self {
            open: false,
            dock: SidePanelDock::Right,
            panel_size: DEFAULT_SIDE_PANEL_WIDTH,
            panel_width: DEFAULT_SIDE_PANEL_WIDTH,
            panel_height: DEFAULT_SIDE_PANEL_HEIGHT,
            available_surface_width: 1440.0,
            available_surface_height: 900.0,
            terminal_layer_width: 1440.0,
            split_direction: SplitDirection::Vertical,
            panes: vec![SidePanelPane {
                id: "pane-1".to_string(),
                tool: SidePanelTool::AiCatty,
            }],
            focused_pane_id: "pane-1".to_string(),
            toolbar_popover: None,
            popover_selected_index: None,
            active_tab_id: "default".to_string(),
            tab_layouts: HashMap::new(),
            tab_open_tools: HashMap::new(),
            tab_last_tool: HashMap::new(),
            tab_system_states: HashMap::new(),
            tab_ai_states: HashMap::new(),
            tab_sftp_states: HashMap::new(),
            process_cache: super::system_manager::process_cache::ProcessListCache::new(),
            show_magnification_hint: false,
            tab_magnified_pane: HashMap::new(),
            tab_last_pane_focus: HashMap::new(),
            mounted_tabs_by_tool: HashMap::new(),
            tab_layout: SidePanelTabLayout::default(),
            plugin_pages: Vec::new(),
            focused_session_protocol: None,
            remote_desktop_companion_sftp: false,
            live_store: SidePanelLiveStore::default(),
            pane_bounds: Arc::new(Mutex::new(HashMap::new())),
            split_bounds: Arc::new(Mutex::new(HashMap::new())),
            active_split_drag: None,
            last_closed_needs_terminal_refocus: false,
            next_pane_seq: 2,
            next_split_seq: 1,
            sftp: SftpPanelState::default(),
            browser: HostBrowserPanelState::default(),
            closed_browser_tabs: HashSet::new(),
            scripts: ScriptsPanelState::default(),
            history: HistoryPanelState::default(),
            theme_font: ThemeFontPanelState::default(),
            ai: AiChatPanelState::default(),
            system: SystemManagerPanelState::default(),
            notes: NotesPanelState::default(),
        }
    }
}

