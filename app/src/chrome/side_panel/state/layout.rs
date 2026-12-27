use super::*;

/// Maximum simultaneous split panes inside the terminal side panel
/// (matches `MAX_SIDE_PANEL_PANES = 8` in `domain/sidePanelLayout.ts`).
pub const MAX_SIDE_PANEL_PANES: usize = netcatty_domain::side_panel::MAX_SIDE_PANEL_PANES;

/// Official width & height constants (`application/state/terminalSidePanelWidth.ts`).
pub const TERMINAL_SIDE_PANEL_MIN_WIDTH: f32 = 280.0;
pub const TERMINAL_SIDE_PANEL_MAX_WIDTH: f32 = 1200.0;
pub const TERMINAL_SIDE_PANEL_MIN_TERMINAL_WIDTH: f32 = 320.0;
pub const TERMINAL_SIDE_PANEL_TOOL_BUTTON_WIDTH: f32 = 28.0;
pub const TERMINAL_SIDE_PANEL_TOOLBAR_RESERVED_WIDTH: f32 = 200.0;

pub const TERMINAL_SIDE_PANEL_MIN_HEIGHT: f32 = 200.0;
pub const TERMINAL_SIDE_PANEL_MAX_HEIGHT: f32 = 1200.0;
pub const TERMINAL_SIDE_PANEL_MIN_TERMINAL_HEIGHT: f32 = 240.0;
pub const TERMINAL_SIDE_PANEL_TOOLBAR_HEIGHT: f32 = 36.0;

pub const SIDE_PANEL_WIDTH_KEY: &str = "netcatty_side_panel_width";
pub const SIDE_PANEL_HEIGHT_KEY: &str = "netcatty_side_panel_height";

pub const DEFAULT_SIDE_PANEL_WIDTH: f32 = 420.0;
pub const DEFAULT_SIDE_PANEL_HEIGHT: f32 = 360.0;

pub const DEFAULT_SIDE_PANEL_SIZE: f32 = DEFAULT_SIDE_PANEL_WIDTH;
pub const MIN_SIDE_PANEL_SIZE: f32 = TERMINAL_SIDE_PANEL_MIN_WIDTH;
pub const MAX_SIDE_PANEL_SIZE: f32 = TERMINAL_SIDE_PANEL_MAX_WIDTH;
pub const SIDE_PANEL_TOOLBAR_HEIGHT: f32 = TERMINAL_SIDE_PANEL_TOOLBAR_HEIGHT;
pub const SIDE_PANEL_PANE_HEADER_HEIGHT: f32 = 28.0;
/// Shared inner header height token (`components/terminalLayer/terminalSidePanelChrome.ts`: `h-8 shrink-0`).
#[allow(dead_code)]
pub const SIDE_PANEL_INNER_HEADER_HEIGHT: f32 = 32.0;

/// Compute available horizontal surface width after subtracting fixed sibling panels (e.g. Focus Sidebar).
pub fn get_terminal_side_panel_available_width(
    terminal_layer_width: f32,
    occupied_sibling_width: f32,
) -> f32 {
    if !terminal_layer_width.is_finite() {
        return 0.0;
    }
    let sibling = if occupied_sibling_width.is_finite() {
        occupied_sibling_width
    } else {
        0.0
    };
    (terminal_layer_width - sibling).max(0.0)
}

/// Maximum side-panel width preserving `TERMINAL_SIDE_PANEL_MIN_TERMINAL_WIDTH = 320px`.
pub fn get_terminal_side_panel_max_width(available_surface_width: f32) -> f32 {
    let available_width = available_surface_width - TERMINAL_SIDE_PANEL_MIN_TERMINAL_WIDTH;
    TERMINAL_SIDE_PANEL_MIN_WIDTH.max(TERMINAL_SIDE_PANEL_MAX_WIDTH.min(available_width))
}

/// Clamp side-panel width to `[min(max_w, max(MIN_WIDTH, content_min)), max_w]`.
pub fn clamp_terminal_side_panel_width(
    width: f32,
    available_surface_width: f32,
    content_minimum_width: f32,
) -> f32 {
    let maximum_width = get_terminal_side_panel_max_width(available_surface_width);
    let minimum_width = maximum_width.min(TERMINAL_SIDE_PANEL_MIN_WIDTH.max(content_minimum_width));
    width.clamp(minimum_width, maximum_width)
}

/// Compute how many tool icons fit directly in the side panel toolbar before collapsing the
/// remainder into the overflow `...` popover (1:1 port of `getTerminalSidePanelMaxShownTools`
/// in `application/state/terminalSidePanelWidth.ts`).
pub fn get_terminal_side_panel_max_shown_tools(panel_width: f32) -> usize {
    if !panel_width.is_finite() {
        return 1;
    }
    let raw = ((panel_width - TERMINAL_SIDE_PANEL_TOOLBAR_RESERVED_WIDTH)
        / TERMINAL_SIDE_PANEL_TOOL_BUTTON_WIDTH)
        .floor()
        .max(1.0) as usize;
    raw.max(1)
}

/// Compute available vertical surface height after subtracting fixed siblings (e.g. Compose Bar).
pub fn get_terminal_side_panel_available_height(
    terminal_layer_height: f32,
    occupied_sibling_height: f32,
) -> f32 {
    if !terminal_layer_height.is_finite() {
        return 0.0;
    }
    let sibling = if occupied_sibling_height.is_finite() {
        occupied_sibling_height
    } else {
        0.0
    };
    (terminal_layer_height - sibling).max(0.0)
}

/// Maximum bottom-dock height preserving `TERMINAL_SIDE_PANEL_MIN_TERMINAL_HEIGHT = 240px`.
/// Can shrink all the way to `0.0` in tiny viewports so the terminal 240px floor always wins.
pub fn get_terminal_side_panel_max_height(available_surface_height: f32) -> f32 {
    let available_height = available_surface_height - TERMINAL_SIDE_PANEL_MIN_TERMINAL_HEIGHT;
    0.0_f32.max(TERMINAL_SIDE_PANEL_MAX_HEIGHT.min(available_height))
}

/// Clamp bottom-dock height respecting split content minimum + toolbar height while keeping
/// the terminal's 240px floor victorious.
pub fn clamp_terminal_side_panel_height(
    height: f32,
    available_surface_height: f32,
    content_minimum_height: f32,
) -> f32 {
    let maximum_height = get_terminal_side_panel_max_height(available_surface_height);
    let minimum_height =
        maximum_height.min(TERMINAL_SIDE_PANEL_MIN_HEIGHT.max(content_minimum_height));
    height.clamp(minimum_height, maximum_height)
}

/// 1:1 port of `getTerminalSidePanelShellWidth` (`TerminalLayerSidePanelSection.tsx:540-557`).
pub fn get_terminal_side_panel_shell_width(
    active_side_panel_tab: Option<&DomainSidePanelTool>,
    force_hide_ai_shell: bool,
    is_open_for_current_tab: bool,
    resize_preview_size: Option<f32>,
    saved_size: f32,
) -> f32 {
    if force_hide_ai_shell
        && matches!(
            active_side_panel_tab,
            Some(DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Ai))
        )
    {
        return 0.0;
    }
    if is_open_for_current_tab {
        resize_preview_size.unwrap_or(saved_size)
    } else {
        0.0
    }
}

pub use crate::chrome::toolbar_customization::Placement as ToolbarItemPlacement;

pub const TAB_LAYOUT_KEY: &str = "netcatty_terminal_side_panel_tab_layout_v1";
pub const TAB_ORDER_KEY: &str = "netcatty_terminal_side_panel_tab_order_v1";

/// Persisted customizable side-panel toolbar layout (`application/state/terminalSidePanelTabs.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidePanelTabLayout {
    pub order: Vec<DomainSidePanelTool>,
    pub placement: HashMap<String, ToolbarItemPlacement>,
}

impl Default for SidePanelTabLayout {
    fn default() -> Self {
        let order: Vec<DomainSidePanelTool> = SidePanelTool::ALL
            .iter()
            .map(|t| DomainSidePanelTool::from(*t))
            .collect();
        let placement = order
            .iter()
            .map(|t| (domain_tool_id(t).to_string(), ToolbarItemPlacement::Show))
            .collect();
        Self { order, placement }
    }
}

impl SidePanelTabLayout {
    pub fn load(raw: &serde_json::Value) -> Self {
        let Some(order) = raw.as_array().or_else(|| raw["order"].as_array()) else {
            return Self::default();
        };
        let ids: Vec<_> = order.iter().filter_map(serde_json::Value::as_str).collect();
        let order = normalize_terminal_side_panel_tab_order(Some(&ids));
        let mut layout = Self {
            order,
            placement: HashMap::new(),
        };
        let available: Vec<_> = SidePanelTool::ALL.iter().copied().map(Into::into).collect();
        for tool in &layout.order {
            let id = domain_tool_id(tool);
            let p = serde_json::from_value(raw["placement"][id].clone())
                .unwrap_or(ToolbarItemPlacement::Show);
            layout.placement.insert(id.to_owned(), p);
        }
        if available
            .iter()
            .all(|t| layout.placement_of(t) == ToolbarItemPlacement::Hide)
        {
            layout
                .placement
                .insert("sftp".into(), ToolbarItemPlacement::Show);
        }
        layout
    }

    pub fn value(&self) -> serde_json::Value {
        let order: Vec<_> = self.order.iter().map(domain_tool_id).collect();
        serde_json::json!({"order": order, "placement": self.placement})
    }

    pub fn placement_of(&self, tool: &DomainSidePanelTool) -> ToolbarItemPlacement {
        self.placement
            .get(domain_tool_id(tool))
            .copied()
            .unwrap_or(ToolbarItemPlacement::Show)
    }

    /// Merge newly installed plugin sidebar tools at index `sftp + 1` while preserving
    /// saved preferences for temporarily disabled plugins (`terminalSidePanelTabs.ts:146-161`).
    pub fn sync_plugin_tools(&mut self, active_plugins: &[DomainSidePanelTool]) {
        let fresh: Vec<DomainSidePanelTool> = active_plugins
            .iter()
            .filter(|t| matches!(t, DomainSidePanelTool::PluginView(_)))
            .filter(|t| !self.order.contains(t))
            .cloned()
            .collect();
        if fresh.is_empty() {
            return;
        }
        let sftp_idx = self
            .order
            .iter()
            .position(|t| *t == DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Sftp))
            .map(|i| i + 1)
            .unwrap_or(0);
        for (offset, tool) in fresh.into_iter().enumerate() {
            let id = domain_tool_id(&tool).to_string();
            self.placement
                .entry(id)
                .or_insert(ToolbarItemPlacement::Show);
            self.order.insert(sftp_idx + offset, tool);
        }
    }

    /// Partition `available` tools into `(shown, collapsed, hidden)` honoring saved order & placement.
    pub fn partition(
        &self,
        available: &[DomainSidePanelTool],
    ) -> (
        Vec<DomainSidePanelTool>,
        Vec<DomainSidePanelTool>,
        Vec<DomainSidePanelTool>,
    ) {
        let mut shown = Vec::new();
        let mut collapsed = Vec::new();
        let mut hidden = Vec::new();
        let mut seen = HashSet::new();

        for tool in &self.order {
            if available.contains(tool) && seen.insert(domain_tool_id(tool).to_string()) {
                match self.placement_of(tool) {
                    ToolbarItemPlacement::Show => shown.push(tool.clone()),
                    ToolbarItemPlacement::Collapse => collapsed.push(tool.clone()),
                    ToolbarItemPlacement::Hide => hidden.push(tool.clone()),
                }
            }
        }
        for tool in available {
            if seen.insert(domain_tool_id(tool).to_string()) {
                match self.placement_of(tool) {
                    ToolbarItemPlacement::Show => shown.push(tool.clone()),
                    ToolbarItemPlacement::Collapse => collapsed.push(tool.clone()),
                    ToolbarItemPlacement::Hide => hidden.push(tool.clone()),
                }
            }
        }
        (shown, collapsed, hidden)
    }

    /// Set placement for `tool_id`, enforcing `requireReachable` (at least one available tool
    /// must remain Show or Collapse). Returns the resulting effective placement.
    pub fn set_placement(
        &mut self,
        tool_id: &str,
        placement: ToolbarItemPlacement,
        available: &[DomainSidePanelTool],
    ) -> ToolbarItemPlacement {
        self.placement.insert(tool_id.to_string(), placement);
        if placement == ToolbarItemPlacement::Hide
            && available.iter().all(|t| self.placement_of(t) == ToolbarItemPlacement::Hide)
        {
            // Electron restores the first available default, which can differ from the item hidden.
            if let Some(first) = available.first() {
                self.placement.insert(domain_tool_id(first).into(), ToolbarItemPlacement::Show);
            }
        }
        self.placement[tool_id]
    }

    pub fn move_item(&mut self, tool_id: &str, delta: isize, available: &[DomainSidePanelTool]) {
        let visible_ids: Vec<String> = self
            .order
            .iter()
            .filter(|t| available.contains(t))
            .map(|t| domain_tool_id(t).to_string())
            .collect();
        let Some(vis_idx) = visible_ids.iter().position(|id| id == tool_id) else {
            return;
        };
        let target_vis = (vis_idx as isize + delta)
            .clamp(0, visible_ids.len().saturating_sub(1) as isize)
            as usize;
        if target_vis == vis_idx {
            return;
        }
        let target_id = &visible_ids[target_vis];
        let Some(from_idx) = self.order.iter().position(|t| domain_tool_id(t) == tool_id) else {
            return;
        };
        let Some(to_idx) = self
            .order
            .iter()
            .position(|t| domain_tool_id(t) == target_id)
        else {
            return;
        };
        // Swap the filtered neighbors without moving temporarily unavailable entries.
        self.order.swap(from_idx, to_idx);
    }

    pub fn reorder(&mut self, dragged_id: &str, target_id: &str, after: bool) {
        self.order = reorder_terminal_side_panel_tab(&self.order, dragged_id, target_id, after);
    }
}

/// Normalize a persisted tab order against default built-in tools (`terminalSidePanelTabs.ts:43-46`).
pub fn normalize_terminal_side_panel_tab_order(raw: Option<&[&str]>) -> Vec<DomainSidePanelTool> {
    let defaults: Vec<DomainSidePanelTool> = SidePanelTool::ALL
        .iter()
        .map(|t| DomainSidePanelTool::from(*t))
        .collect();
    let Some(list) = raw else {
        return defaults;
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in list {
        if let Some(tool) = parse_domain_side_panel_tool(item) {
            let id = domain_tool_id(&tool).to_string();
            if seen.insert(id) {
                out.push(tool);
            }
        }
    }
    for def in defaults {
        let id = domain_tool_id(&def).to_string();
        if seen.insert(id) {
            out.push(def);
        }
    }
    out
}

/// Reorder `dragged_id` before or after `target_id` (`terminalSidePanelTabs.ts:48-60`).
pub fn reorder_terminal_side_panel_tab(
    order: &[DomainSidePanelTool],
    dragged_id: &str,
    target_id: &str,
    after: bool,
) -> Vec<DomainSidePanelTool> {
    if dragged_id == target_id {
        return order.to_vec();
    }
    let Some(from_idx) = order.iter().position(|t| domain_tool_id(t) == dragged_id) else {
        return order.to_vec();
    };
    if !order.iter().any(|t| domain_tool_id(t) == target_id) {
        return order.to_vec();
    }
    let mut next = order.to_vec();
    let dragged = next.remove(from_idx);
    let Some(target_idx) = next.iter().position(|t| domain_tool_id(t) == target_id) else {
        next.insert(from_idx, dragged);
        return next;
    };
    let insert_idx = if after { target_idx + 1 } else { target_idx };
    next.insert(insert_idx, dragged);
    next
}

/// Fit `shown` + `collapsed` into `max_shown`, keeping `active` visible in the last slot
/// and prepending auto-collapsed items ahead of manually collapsed items without duplicates
/// (`application/state/terminalSidePanelTabs.ts:62-84`).
pub fn fit_terminal_side_panel_tabs(
    shown: &[DomainSidePanelTool],
    collapsed: &[DomainSidePanelTool],
    active: Option<&DomainSidePanelTool>,
    max_shown: usize,
) -> (Vec<DomainSidePanelTool>, Vec<DomainSidePanelTool>) {
    let cap = max_shown.max(1);
    if shown.len() <= cap {
        return (shown.to_vec(), collapsed.to_vec());
    }
    let mut kept_ids: Vec<String> = shown[..cap]
        .iter()
        .map(|t| domain_tool_id(t).to_string())
        .collect();
    if let Some(act) = active {
        let act_id = domain_tool_id(act);
        if shown.iter().any(|t| domain_tool_id(t) == act_id)
            && !kept_ids.iter().any(|id| id == act_id)
        {
            kept_ids.pop();
            kept_ids.push(act_id.to_string());
        }
    }
    let kept_set: HashSet<&str> = kept_ids.iter().map(|s| s.as_str()).collect();
    let final_shown: Vec<DomainSidePanelTool> = shown
        .iter()
        .filter(|t| kept_set.contains(domain_tool_id(t)))
        .cloned()
        .collect();
    let auto_collapsed: Vec<DomainSidePanelTool> = shown
        .iter()
        .filter(|t| !kept_set.contains(domain_tool_id(t)))
        .cloned()
        .collect();
    let mut final_collapsed = auto_collapsed.clone();
    for item in collapsed {
        if !auto_collapsed.contains(item) {
            final_collapsed.push(item.clone());
        }
    }
    (final_shown, final_collapsed)
}

/// Legacy compatibility helper wrapping `fit_terminal_side_panel_tabs` for built-in tools.
pub fn partition_side_panel_tools(
    all: &[SidePanelTool],
    active_tool: Option<SidePanelTool>,
    max_shown: usize,
) -> (Vec<SidePanelTool>, Vec<SidePanelTool>) {
    let domain_all: Vec<DomainSidePanelTool> = all.iter().map(|t| (*t).into()).collect();
    let domain_active = active_tool.map(DomainSidePanelTool::from);
    let (shown, overflow) =
        fit_terminal_side_panel_tabs(&domain_all, &[], domain_active.as_ref(), max_shown);
    (
        shown
            .iter()
            .filter_map(SidePanelTool::from_domain)
            .collect(),
        overflow
            .iter()
            .filter_map(SidePanelTool::from_domain)
            .collect(),
    )
}
