use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidePanelToolbarPopover {
    Overflow,
    SplitHorizontal,
    SplitVertical,
    DockSelect,
    DefaultLayout { x: i32, y: i32 },
    Customize { x: i32, y: i32, selected: Option<usize> },
}

pub const MIN_TERMINAL_FONT_SIZE: f32 = 10.0;
pub const MAX_TERMINAL_FONT_SIZE: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidePanelTool {
    Sftp,
    HostBrowser,
    Scripts,
    History,
    ThemeFont,
    AiCatty,
    SystemManager,
    Notes,
}

impl SidePanelTool {
    /// Matches official `TERMINAL_SIDE_PANEL_TAB_DEFAULT_ORDER`
    /// (`['sftp', 'browser', 'scripts', 'history', 'theme', 'system', 'notes', 'ai']`).
    pub const ALL: &'static [Self] = &[
        Self::Sftp,
        Self::HostBrowser,
        Self::Scripts,
        Self::History,
        Self::ThemeFont,
        Self::SystemManager,
        Self::Notes,
        Self::AiCatty,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Sftp => "sftp",
            Self::HostBrowser => "browser",
            Self::Scripts => "scripts",
            Self::History => "history",
            Self::ThemeFont => "theme",
            Self::AiCatty => "ai",
            Self::SystemManager => "system",
            Self::Notes => "notes",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "sftp" => Some(Self::Sftp),
            "browser" => Some(Self::HostBrowser),
            "scripts" => Some(Self::Scripts),
            "history" => Some(Self::History),
            "theme" => Some(Self::ThemeFont),
            "ai" => Some(Self::AiCatty),
            "system" => Some(Self::SystemManager),
            "notes" => Some(Self::Notes),
            _ => None,
        }
    }

    pub fn from_domain(tool: &DomainSidePanelTool) -> Option<Self> {
        match tool {
            DomainSidePanelTool::Builtin(b) => Some(match b {
                BuiltinSidePanelTool::Sftp => Self::Sftp,
                BuiltinSidePanelTool::Browser => Self::HostBrowser,
                BuiltinSidePanelTool::Scripts => Self::Scripts,
                BuiltinSidePanelTool::History => Self::History,
                BuiltinSidePanelTool::Theme => Self::ThemeFont,
                BuiltinSidePanelTool::Ai => Self::AiCatty,
                BuiltinSidePanelTool::System => Self::SystemManager,
                BuiltinSidePanelTool::Notes => Self::Notes,
            }),
            DomainSidePanelTool::PluginView(_) => None,
        }
    }

    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sftp => "SFTP",
            Self::HostBrowser => "Browser",
            Self::Scripts => "Scripts",
            Self::History => "History",
            Self::ThemeFont => "Theme",
            Self::AiCatty => "Catty AI",
            Self::SystemManager => "System",
            Self::Notes => "Notes",
        }
    }

    pub const fn icon(self) -> IconName {
        match self {
            Self::Sftp => IconName::FolderTree,
            Self::HostBrowser => IconName::Earth,
            Self::Scripts => IconName::Play,
            Self::History => IconName::RotateCcwClock,
            Self::ThemeFont => IconName::Palette,
            Self::AiCatty => IconName::MessageSquare,
            Self::SystemManager => IconName::Activity,
            Self::Notes => IconName::NotebookText,
        }
    }
}

impl From<SidePanelTool> for DomainSidePanelTool {
    fn from(tool: SidePanelTool) -> Self {
        Self::Builtin(match tool {
            SidePanelTool::Sftp => BuiltinSidePanelTool::Sftp,
            SidePanelTool::HostBrowser => BuiltinSidePanelTool::Browser,
            SidePanelTool::Scripts => BuiltinSidePanelTool::Scripts,
            SidePanelTool::History => BuiltinSidePanelTool::History,
            SidePanelTool::ThemeFont => BuiltinSidePanelTool::Theme,
            SidePanelTool::AiCatty => BuiltinSidePanelTool::Ai,
            SidePanelTool::SystemManager => BuiltinSidePanelTool::System,
            SidePanelTool::Notes => BuiltinSidePanelTool::Notes,
        })
    }
}

pub fn domain_tool_id(tool: &DomainSidePanelTool) -> &str {
    match tool {
        DomainSidePanelTool::Builtin(b) => match b {
            BuiltinSidePanelTool::Sftp => "sftp",
            BuiltinSidePanelTool::Browser => "browser",
            BuiltinSidePanelTool::Scripts => "scripts",
            BuiltinSidePanelTool::History => "history",
            BuiltinSidePanelTool::Theme => "theme",
            BuiltinSidePanelTool::Ai => "ai",
            BuiltinSidePanelTool::System => "system",
            BuiltinSidePanelTool::Notes => "notes",
        },
        DomainSidePanelTool::PluginView(id) => id.as_str(),
    }
}

pub fn parse_domain_side_panel_tool(id: &str) -> Option<DomainSidePanelTool> {
    if let Some(builtin) = SidePanelTool::from_id(id) {
        return Some(builtin.into());
    }
    if DomainSidePanelTool::is_valid_plugin_tool(id) {
        return Some(DomainSidePanelTool::PluginView(id.to_string()));
    }
    None
}

/// Plugin terminal sidebar page contribution (`usePluginTerminalSidebar`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidePanelPluginPage {
    pub tool: DomainSidePanelTool,
    pub plugin_id: String,
    pub view_id: String,
    pub plugin_name: String,
    pub title: String,
}

impl SidePanelPluginPage {
    pub fn display_label(&self) -> String {
        format!("{} · {}", self.title, self.plugin_name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidePanelDock {
    Right,
    Left,
    Bottom,
}

impl SidePanelDock {
    pub const ALL: &'static [Self] = &[Self::Left, Self::Right, Self::Bottom];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Left => "left",
            Self::Bottom => "bottom",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        match value {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Right => "terminal.layer.dockRight",
            Self::Left => "terminal.layer.dockLeft",
            Self::Bottom => "terminal.layer.dockBottom",
        }
    }
}

impl From<SidePanelDock> for DomainSidePanelDock {
    fn from(dock: SidePanelDock) -> Self {
        match dock {
            SidePanelDock::Left => Self::Left,
            SidePanelDock::Right => Self::Right,
            SidePanelDock::Bottom => Self::Bottom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

impl SplitDirection {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Horizontal => "Split Horizontal",
            Self::Vertical => "Split Vertical",
        }
    }

    /// Official icon parity (`TerminalLayerSidePanelSection.tsx:471-473`):
    /// - `horizontal` splits top/bottom (`flex-col`) -> `SplitSquareVertical`
    /// - `vertical` splits left/right (`flex-row`) -> `SplitSquareHorizontal`
    pub const fn icon(self) -> IconName {
        match self {
            Self::Horizontal => IconName::SquareSplitVertical,
            Self::Vertical => IconName::SquareSplitHorizontal,
        }
    }

    pub const fn to_domain(self) -> DomainSplitDirection {
        match self {
            Self::Horizontal => DomainSplitDirection::Horizontal,
            Self::Vertical => DomainSplitDirection::Vertical,
        }
    }

    pub const fn from_domain(dir: DomainSplitDirection) -> Self {
        match dir {
            DomainSplitDirection::Horizontal => Self::Horizontal,
            DomainSplitDirection::Vertical => Self::Vertical,
        }
    }
}

// ---------------------------------------------------------------------------
// Recursive Split Tree Helpers (`domain/sidePanelLayout.ts` parity)
// ---------------------------------------------------------------------------

pub fn side_panel_layout_has_tool(
    layout: Option<&DomainSidePanelLayout>,
    tool: &DomainSidePanelTool,
) -> bool {
    layout
        .map(|l| collect_side_panel_panes(&l.root).iter().any(|(_, t)| *t == tool))
        .unwrap_or(false)
}

pub fn get_focused_side_panel_pane<'a>(
    layout: &'a DomainSidePanelLayout,
) -> Option<(&'a str, &'a DomainSidePanelTool)> {
    let panes = collect_side_panel_panes(&layout.root);
    panes
        .iter()
        .find(|(id, _)| *id == layout.focused_pane_id)
        .or_else(|| panes.first())
        .copied()
}

/// 1:1 port of `closeSidePanelPane` (`domain/sidePanelLayout.ts:216-234`):
/// prunes `pane_id`, collapses single-child splits, renormalizes sibling sizes,
/// returns `None` on last pane, and picks fallback focus at `min(removed_index, remaining.len() - 1)`.
pub fn close_side_panel_pane_official(
    layout: &DomainSidePanelLayout,
    pane_id: &str,
) -> Option<DomainSidePanelLayout> {
    let panes = collect_side_panel_panes(&layout.root);
    let removed_index = panes.iter().position(|(id, _)| *id == pane_id);
    let Some(removed_index) = removed_index else {
        return Some(layout.clone());
    };
    if panes.len() <= 1 {
        return None;
    }
    let root = prune_domain_node(&layout.root, pane_id)?;
    let remaining = collect_side_panel_panes(&root);
    if remaining.is_empty() {
        return None;
    }
    let focused_pane_id = if remaining
        .iter()
        .any(|(id, _)| *id == layout.focused_pane_id)
    {
        layout.focused_pane_id.clone()
    } else {
        let fallback_idx = removed_index.min(remaining.len() - 1);
        remaining[fallback_idx].0.to_string()
    };
    Some(DomainSidePanelLayout {
        root,
        focused_pane_id,
        dock: layout.dock,
    })
}

pub(super) fn prune_domain_node(node: &DomainSidePanelNode, pane_id: &str) -> Option<DomainSidePanelNode> {
    match node {
        DomainSidePanelNode::Pane { id, .. } => {
            if id == pane_id {
                None
            } else {
                Some(node.clone())
            }
        }
        DomainSidePanelNode::Split {
            id,
            direction,
            children,
            sizes,
        } => {
            let mut next_children = Vec::new();
            let mut kept_sizes = Vec::new();
            for (idx, child) in children.iter().enumerate() {
                if let Some(pruned) = prune_domain_node(child, pane_id) {
                    next_children.push(pruned);
                    kept_sizes.push(sizes.get(idx).copied().unwrap_or(1.0).max(0.0));
                }
            }
            if next_children.is_empty() {
                return None;
            }
            if next_children.len() == 1 {
                return next_children.into_iter().next();
            }
            let total: f32 = kept_sizes.iter().sum();
            let norm_sizes = if total > 0.0 {
                kept_sizes.into_iter().map(|s| s / total).collect()
            } else {
                let even = 1.0 / next_children.len() as f32;
                vec![even; next_children.len()]
            };
            Some(DomainSidePanelNode::Split {
                id: id.clone(),
                direction: *direction,
                children: next_children,
                sizes: norm_sizes,
            })
        }
    }
}

/// 1:1 port of `resizeSidePanelSplit` (`domain/sidePanelLayout.ts:236-258`).
pub fn resize_side_panel_split(
    layout: &DomainSidePanelLayout,
    split_id: &str,
    sizes: &[f32],
) -> DomainSidePanelLayout {
    pub(super) fn patch(node: &DomainSidePanelNode, split_id: &str, sizes: &[f32]) -> DomainSidePanelNode {
        match node {
            DomainSidePanelNode::Pane { .. } => node.clone(),
            DomainSidePanelNode::Split {
                id,
                direction,
                children,
                sizes: current_sizes,
            } => {
                if id == split_id {
                    if sizes.len() != children.len()
                        || sizes.iter().any(|s| !s.is_finite() || *s <= 0.0)
                    {
                        return node.clone();
                    }
                    let total: f32 = sizes.iter().sum();
                    if !total.is_finite() || total <= 0.0 {
                        return node.clone();
                    }
                    return DomainSidePanelNode::Split {
                        id: id.clone(),
                        direction: *direction,
                        children: children.clone(),
                        sizes: sizes.iter().map(|s| *s / total).collect(),
                    };
                }
                DomainSidePanelNode::Split {
                    id: id.clone(),
                    direction: *direction,
                    children: children.iter().map(|c| patch(c, split_id, sizes)).collect(),
                    sizes: current_sizes.clone(),
                }
            }
        }
    }

    let root = patch(&layout.root, split_id, sizes);
    DomainSidePanelLayout {
        root,
        focused_pane_id: layout.focused_pane_id.clone(),
        dock: layout.dock,
    }
}

pub fn find_split_node<'a>(
    node: &'a DomainSidePanelNode,
    split_id: &str,
) -> Option<&'a DomainSidePanelNode> {
    match node {
        DomainSidePanelNode::Pane { .. } => None,
        DomainSidePanelNode::Split { id, children, .. } => {
            if id == split_id {
                return Some(node);
            }
            for child in children {
                if let Some(found) = find_split_node(child, split_id) {
                    return Some(found);
                }
            }
            None
        }
    }
}

/// Normalize split sizes safely for rendering & resize math.
pub fn normalized_split_sizes(children_len: usize, sizes: &[f32]) -> Vec<f32> {
    if children_len == 0 {
        return Vec::new();
    }
    let raw: Vec<f32> = (0..children_len)
        .map(|i| sizes.get(i).copied().filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0))
        .collect();
    let total: f32 = raw.iter().sum();
    if total > 0.0 {
        raw.into_iter().map(|s| s / total).collect()
    } else {
        vec![1.0 / children_len as f32; children_len]
    }
}

// ---------------------------------------------------------------------------
// Auto-Open Policy (`domain/terminalSidePanelAutoOpen.ts` + `sshServerVendor.mjs`)
// ---------------------------------------------------------------------------

