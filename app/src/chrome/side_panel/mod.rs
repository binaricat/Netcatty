//! Dockable / splittable terminal side panel (`TerminalLayerSidePanelSection.tsx`
//! + `domain/sidePanelLayout.ts` + all 8 built-in tool panels).

pub(crate) mod ai_chat;
pub mod state;
pub(crate) mod system_manager;
mod docker_icons;
pub mod theme_panel;
pub(crate) mod tools;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::side_panel::{
    collect_side_panel_panes, get_side_panel_split_resize_bounds,
    SidePanelLayout as DomainSidePanelLayout, SidePanelNode as DomainSidePanelNode,
    SidePanelTool as DomainSidePanelTool, SIDE_PANEL_SPLIT_DIVIDER_PIXELS,
};
use netcatty_domain::workspace::SplitDirection as DomainSplitDirection;
use netcatty_ui::prelude::{NcPopover, RADIUS_SM};

use crate::theme::terminal_appearance::{renderer_to_domain_theme, TerminalSidePanelHslaTokens};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::to_ui_tokens;

use ai_chat::SidePanelDispatcher;
#[allow(unused_imports)]
pub use state::{
    clamp_terminal_side_panel_height, clamp_terminal_side_panel_width,
    close_side_panel_pane_official, detect_vendor_from_ssh_version, domain_tool_id,
    fit_terminal_side_panel_tabs, get_focused_side_panel_pane,
    get_terminal_side_panel_available_height, get_terminal_side_panel_available_width,
    get_terminal_side_panel_max_height, get_terminal_side_panel_max_shown_tools,
    get_terminal_side_panel_max_width, get_terminal_side_panel_shell_width,
    is_network_device_auto_open_target, move_side_panel_tab_map, move_side_panel_tab_set,
    normalize_terminal_side_panel_tab_order, normalized_split_sizes, parse_domain_side_panel_tool,
    partition_side_panel_tools, remap_mounted_side_panel_tab_ids, remap_side_panel_tab_map,
    reorder_terminal_side_panel_tab, resize_side_panel_split,
    resolve_ai_note_artifact_panel_intent, resolve_ai_side_panel_toggle_intent,
    resolve_scripts_side_panel_shortcut_intent, resolve_session_side_panel_auto_open,
    resolve_side_panel_toggle_intent, resolve_terminal_side_panel_auto_open,
    should_auto_open_sftp_for_host, side_panel_layout_has_tool, AiNoteArtifactPanelIntent,
    AiSidePanelToggleIntent, AutoOpenSftpHost, AutoOpenSftpHostOptions, MagnifiedSidePanelPane,
    ResolveSessionAutoOpenInput, SidePanelAction, SidePanelDock, SidePanelLiveSnapshot,
    SidePanelLiveStore, SidePanelPane, SidePanelPluginPage, SidePanelState, SidePanelTabLayout,
    SidePanelTabRemap, SidePanelToggleIntent, SidePanelTool, SidePanelToolbarPopover,
    SplitDirection, SystemManagerTab, ToolbarItemPlacement, DEFAULT_SIDE_PANEL_HEIGHT,
    DEFAULT_SIDE_PANEL_SIZE, DEFAULT_SIDE_PANEL_WIDTH, MAX_SIDE_PANEL_PANES, MAX_SIDE_PANEL_SIZE,
    MIN_SIDE_PANEL_SIZE, SIDE_PANEL_INNER_HEADER_HEIGHT, SIDE_PANEL_PANE_HEADER_HEIGHT,
    SIDE_PANEL_TOOLBAR_HEIGHT, TERMINAL_SIDE_PANEL_MAX_HEIGHT, TERMINAL_SIDE_PANEL_MAX_WIDTH,
    TERMINAL_SIDE_PANEL_MIN_HEIGHT, TERMINAL_SIDE_PANEL_MIN_TERMINAL_HEIGHT,
    TERMINAL_SIDE_PANEL_MIN_TERMINAL_WIDTH, TERMINAL_SIDE_PANEL_MIN_WIDTH,
    TERMINAL_SIDE_PANEL_TOOLBAR_HEIGHT,
};


mod panel_root;
mod chrome_bar;
mod split_host;

pub use panel_root::render_side_panel;
#[allow(unused_imports)]
use self::{chrome_bar::*, panel_root::*, split_host::*};

#[cfg(test)]
#[path = "side_panel_tests.rs"]
mod side_panel_tests;
