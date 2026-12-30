//! Pure split-pane layout tree for the dockable Terminal Side Panel
//! matching `../netcatty/domain/sidePanelLayout.ts`.

pub mod preset;

use serde::{Deserialize, Serialize};

use crate::models::EntityId;
use crate::workspace::SplitDirection;

pub const SIDE_PANEL_POSITION_KEY: &str = "netcatty_side_panel_position";
pub const MAX_SIDE_PANEL_PANES: usize = 8;
pub const MIN_SIDE_PANEL_PANE_PIXELS: f32 = 80.0;
pub const MIN_SIDE_PANEL_PANE_RATIO: f32 = 0.04;
pub const SIDE_PANEL_SPLIT_DIVIDER_PIXELS: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuiltinSidePanelTool {
    Sftp,
    Browser,
    Scripts,
    History,
    Theme,
    Ai,
    System,
    Notes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SidePanelTool {
    Builtin(BuiltinSidePanelTool),
    PluginView(String),
}

impl SidePanelTool {
    pub fn is_valid_plugin_tool(value: &str) -> bool {
        if value.len() > 256 {
            return false;
        }
        let Some(rest) = value.strip_prefix("plugin-view:") else {
            return false;
        };
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidePanelDock {
    Left,
    #[default]
    Right,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SidePanelNode {
    Pane {
        id: EntityId,
        tool: SidePanelTool,
    },
    Split {
        id: EntityId,
        direction: SplitDirection,
        children: Vec<SidePanelNode>,
        sizes: Vec<f32>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidePanelLayout {
    pub root: SidePanelNode,
    pub focused_pane_id: EntityId,
    #[serde(default)]
    pub dock: SidePanelDock,
}

pub fn can_split_side_panel_pane_at_size(axis_length: f32) -> bool {
    axis_length.is_finite()
        && axis_length >= (MIN_SIDE_PANEL_PANE_PIXELS * 2.0 + SIDE_PANEL_SPLIT_DIVIDER_PIXELS)
}

pub fn get_side_panel_node_minimum_pixels(
    node: &SidePanelNode,
    direction: SplitDirection,
) -> f32 {
    match node {
        SidePanelNode::Pane { .. } => MIN_SIDE_PANEL_PANE_PIXELS,
        SidePanelNode::Split {
            direction: node_dir,
            children,
            ..
        } => {
            if children.is_empty() {
                return MIN_SIDE_PANEL_PANE_PIXELS;
            }
            let mins: Vec<f32> = children
                .iter()
                .map(|c| get_side_panel_node_minimum_pixels(c, direction))
                .collect();
            if *node_dir != direction {
                mins.into_iter().fold(MIN_SIDE_PANEL_PANE_PIXELS, f32::max)
            } else {
                let sum: f32 = mins.into_iter().sum();
                sum + (children.len().saturating_sub(1) as f32) * SIDE_PANEL_SPLIT_DIVIDER_PIXELS
            }
        }
    }
}

pub fn get_side_panel_split_resize_bounds(
    node: &SidePanelNode,
    index: usize,
    pair_size: f32,
    axis_length: f32,
) -> Option<(f32, f32)> {
    let SidePanelNode::Split {
        direction,
        children,
        ..
    } = node
    else {
        return None;
    };
    if index + 1 >= children.len() {
        return None;
    }
    let ratio_for = |child: &SidePanelNode| -> f32 {
        if axis_length > 0.0 {
            MIN_SIDE_PANEL_PANE_RATIO
                .max(get_side_panel_node_minimum_pixels(child, *direction) / axis_length)
        } else {
            MIN_SIDE_PANEL_PANE_RATIO
        }
    };
    let first_min = ratio_for(&children[index]);
    let second_min = ratio_for(&children[index + 1]);
    let combined = first_min + second_min;
    if combined >= pair_size {
        // Proportional compression leaves exactly one possible position.
        // Rounding the two ends independently can invert the range by one
        // ULP, which makes clamp panic on both mouse and keyboard resize.
        let fixed = first_min * (pair_size / combined);
        Some((fixed, fixed))
    } else {
        Some((first_min, (pair_size - second_min).max(first_min)))
    }
}

pub fn create_side_panel_layout(tool: SidePanelTool, pane_id: EntityId) -> SidePanelLayout {
    SidePanelLayout {
        root: SidePanelNode::Pane {
            id: pane_id.clone(),
            tool,
        },
        focused_pane_id: pane_id,
        dock: SidePanelDock::Right,
    }
}

pub fn collect_side_panel_panes(node: &SidePanelNode) -> Vec<(&str, &SidePanelTool)> {
    let mut out = Vec::new();
    collect_panes_inner(node, &mut out);
    out
}

fn collect_panes_inner<'a>(node: &'a SidePanelNode, out: &mut Vec<(&'a str, &'a SidePanelTool)>) {
    match node {
        SidePanelNode::Pane { id, tool } => out.push((id.as_str(), tool)),
        SidePanelNode::Split { children, .. } => {
            for c in children {
                collect_panes_inner(c, out);
            }
        }
    }
}

pub fn focus_side_panel_pane(layout: &SidePanelLayout, pane_id: &str) -> SidePanelLayout {
    if layout.focused_pane_id == pane_id {
        return layout.clone();
    }
    if !collect_side_panel_panes(&layout.root)
        .iter()
        .any(|(id, _)| *id == pane_id)
    {
        return layout.clone();
    }
    SidePanelLayout {
        focused_pane_id: pane_id.to_string(),
        ..layout.clone()
    }
}

/// Select a tool in the focused pane, or focus the existing pane if the tool is already open (unique tools).
pub fn select_side_panel_tool(layout: &SidePanelLayout, tool: SidePanelTool) -> SidePanelLayout {
    let panes = collect_side_panel_panes(&layout.root);
    if let Some((existing_id, _)) = panes.iter().find(|(_, t)| **t == tool) {
        return focus_side_panel_pane(layout, existing_id);
    }

    let target_id = panes
        .iter()
        .find(|(id, _)| *id == layout.focused_pane_id)
        .or_else(|| panes.first())
        .map(|(id, _)| (*id).to_string());
    let Some(target_id) = target_id else {
        return layout.clone();
    };

    SidePanelLayout {
        root: replace_pane_tool(&layout.root, &target_id, &tool),
        ..layout.clone()
    }
}

fn replace_pane_tool(node: &SidePanelNode, target_id: &str, tool: &SidePanelTool) -> SidePanelNode {
    match node {
        SidePanelNode::Pane { id, .. } if id == target_id => SidePanelNode::Pane {
            id: id.clone(),
            tool: tool.clone(),
        },
        SidePanelNode::Split {
            id,
            direction,
            children,
            sizes,
        } => SidePanelNode::Split {
            id: id.clone(),
            direction: *direction,
            children: children
                .iter()
                .map(|c| replace_pane_tool(c, target_id, tool))
                .collect(),
            sizes: sizes.clone(),
        },
        _ => node.clone(),
    }
}

/// Split `target_pane_id` to open `tool` (enforcing uniqueness, `MAX_SIDE_PANEL_PANES = 8`,
/// and minimum pixel size).
pub fn split_side_panel_pane(
    layout: &SidePanelLayout,
    target_pane_id: &str,
    tool: SidePanelTool,
    direction: SplitDirection,
    new_pane_id: EntityId,
    new_split_id: EntityId,
    available_axis_length: f32,
) -> SidePanelLayout {
    let panes = collect_side_panel_panes(&layout.root);
    if let Some((existing_id, _)) = panes.iter().find(|(_, t)| **t == tool) {
        return focus_side_panel_pane(layout, existing_id);
    }
    if panes.len() >= MAX_SIDE_PANEL_PANES {
        return layout.clone();
    }
    if !panes.iter().any(|(id, _)| *id == target_pane_id) {
        return layout.clone();
    }
    if !can_split_side_panel_pane_at_size(available_axis_length) {
        return layout.clone();
    }

    let new_pane = SidePanelNode::Pane {
        id: new_pane_id.clone(),
        tool,
    };
    let root = insert_side_split(
        &layout.root,
        target_pane_id,
        new_pane,
        direction,
        &new_split_id,
    );
    SidePanelLayout {
        root,
        focused_pane_id: new_pane_id,
        dock: layout.dock,
    }
}

fn insert_side_split(
    node: &SidePanelNode,
    target_pane_id: &str,
    new_pane: SidePanelNode,
    direction: SplitDirection,
    split_id: &str,
) -> SidePanelNode {
    match node {
        SidePanelNode::Pane { id, .. } if id == target_pane_id => SidePanelNode::Split {
            id: split_id.to_string(),
            direction,
            children: vec![node.clone(), new_pane],
            sizes: vec![0.5, 0.5],
        },
        SidePanelNode::Split {
            id,
            direction: dir,
            children,
            sizes,
        } => SidePanelNode::Split {
            id: id.clone(),
            direction: *dir,
            children: children
                .iter()
                .map(|c| insert_side_split(c, target_pane_id, new_pane.clone(), direction, split_id))
                .collect(),
            sizes: sizes.clone(),
        },
        _ => node.clone(),
    }
}

/// Close a pane, collapsing single-child splits. Returns `None` when the last pane closes.
pub fn close_side_panel_pane(layout: &SidePanelLayout, pane_id: &str) -> Option<SidePanelLayout> {
    let root = prune_side_panel_node(&layout.root, pane_id)?;
    let remaining = collect_side_panel_panes(&root);
    let focused_pane_id = if remaining
        .iter()
        .any(|(id, _)| *id == layout.focused_pane_id)
    {
        layout.focused_pane_id.clone()
    } else {
        remaining.first()?.0.to_string()
    };
    Some(SidePanelLayout {
        root,
        focused_pane_id,
        dock: layout.dock,
    })
}

fn prune_side_panel_node(node: &SidePanelNode, pane_id: &str) -> Option<SidePanelNode> {
    match node {
        SidePanelNode::Pane { id, .. } => {
            if id == pane_id {
                None
            } else {
                Some(node.clone())
            }
        }
        SidePanelNode::Split {
            id,
            direction,
            children,
            sizes,
        } => {
            let mut next_children = Vec::new();
            let mut kept_sizes = Vec::new();
            for (idx, child) in children.iter().enumerate() {
                if let Some(pruned) = prune_side_panel_node(child, pane_id) {
                    next_children.push(pruned);
                    kept_sizes.push(
                        sizes
                            .get(idx)
                            .copied()
                            .unwrap_or(1.0 / children.len().max(1) as f32),
                    );
                }
            }
            if next_children.is_empty() {
                return None;
            }
            if next_children.len() == 1 {
                return next_children.into_iter().next();
            }
            let sum: f32 = kept_sizes.iter().sum();
            let denom = if sum > 0.0 { sum } else { 1.0 };
            Some(SidePanelNode::Split {
                id: id.clone(),
                direction: *direction,
                children: next_children,
                sizes: kept_sizes.into_iter().map(|s| s / denom).collect(),
            })
        }
    }
}

#[cfg(test)]
#[path = "side_panel/resize_tests.rs"]
mod resize_tests;
