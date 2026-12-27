//! Recursive split-pane workspace tree operations matching `../netcatty/domain/workspace.ts`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::EntityId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitPosition {
    Left,
    Right,
    Top,
    Bottom,
}

impl SplitPosition {
    pub const fn invert(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitHint {
    pub direction: SplitDirection,
    pub position: SplitPosition,
    pub target_session_id: Option<EntityId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum WorkspaceNode {
    Pane {
        id: EntityId,
        #[serde(rename = "sessionId")]
        session_id: EntityId,
    },
    Split {
        id: EntityId,
        direction: SplitDirection,
        children: Vec<WorkspaceNode>,
        #[serde(default)]
        sizes: Vec<f32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceViewMode {
    #[default]
    Split,
    Focus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: EntityId,
    pub title: String,
    pub root: WorkspaceNode,
    #[serde(default)]
    pub view_mode: WorkspaceViewMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused_session_id: Option<EntityId>,
    /// Explicitly magnified pane session ID (toggled via command/button, NEVER bare `Esc` per #15 #12).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnified_session_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_session_order: Vec<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_title: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated_title: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_chat_id: Option<EntityId>,
}

pub fn create_empty_workspace_root() -> WorkspaceNode {
    WorkspaceNode::Split {
        id: Uuid::new_v4().to_string(),
        direction: SplitDirection::Vertical,
        children: Vec::new(),
        sizes: Vec::new(),
    }
}

pub fn collect_session_ids(node: &WorkspaceNode) -> Vec<EntityId> {
    let mut out = Vec::new();
    collect_inner(node, &mut out);
    out
}

fn collect_inner(node: &WorkspaceNode, out: &mut Vec<EntityId>) {
    match node {
        WorkspaceNode::Pane { session_id, .. } => out.push(session_id.clone()),
        WorkspaceNode::Split { children, .. } => {
            for child in children {
                collect_inner(child, out);
            }
        }
    }
}

/// Remove a pane by `target_session_id`, collapsing single-child splits while preserving
/// untouched ancestor split ratios (exact parity with `pruneWorkspaceNode`).
pub fn prune_workspace_node(
    node: &WorkspaceNode,
    target_session_id: &str,
) -> Option<WorkspaceNode> {
    match node {
        WorkspaceNode::Pane { session_id, .. } => {
            if session_id == target_session_id {
                None
            } else {
                Some(node.clone())
            }
        }
        WorkspaceNode::Split {
            id,
            direction,
            children,
            sizes,
        } => {
            let fallback = if children.is_empty() {
                1.0
            } else {
                1.0 / children.len() as f32
            };
            let size_list: Vec<f32> = if sizes.len() == children.len() {
                sizes.clone()
            } else {
                vec![fallback; children.len()]
            };

            let mut next_children = Vec::new();
            let mut next_sizes = Vec::new();
            let mut removed_direct_child = false;

            for (idx, child) in children.iter().enumerate() {
                if let Some(pruned) = prune_workspace_node(child, target_session_id) {
                    next_children.push(pruned);
                    next_sizes.push(size_list[idx]);
                } else {
                    removed_direct_child = true;
                }
            }

            if next_children.is_empty() {
                return None;
            }
            if next_children.len() == 1 {
                return next_children.into_iter().next();
            }

            let final_sizes = if removed_direct_child {
                let eq = 1.0 / next_children.len() as f32;
                vec![eq; next_children.len()]
            } else {
                let total: f32 = next_sizes.iter().sum();
                let denom = if total > 0.0 { total } else { 1.0 };
                next_sizes.into_iter().map(|s| s / denom).collect()
            };

            Some(WorkspaceNode::Split {
                id: id.clone(),
                direction: *direction,
                children: next_children,
                sizes: final_sizes,
            })
        }
    }
}

pub fn append_pane_to_workspace_root(
    root: &WorkspaceNode,
    session_id: EntityId,
    direction: SplitDirection,
) -> WorkspaceNode {
    if collect_session_ids(root).iter().any(|id| id == &session_id) {
        return root.clone();
    }
    let new_pane = WorkspaceNode::Pane {
        id: Uuid::new_v4().to_string(),
        session_id,
    };
    if collect_session_ids(root).is_empty() {
        return new_pane;
    }

    if let WorkspaceNode::Split {
        id,
        direction: root_dir,
        children,
        ..
    } = root
    {
        if *root_dir == direction {
            let mut next_children = children.clone();
            next_children.push(new_pane);
            let eq = 1.0 / next_children.len() as f32;
            let len = next_children.len();
            return WorkspaceNode::Split {
                id: id.clone(),
                direction,
                children: next_children,
                sizes: vec![eq; len],
            };
        }
    }

    WorkspaceNode::Split {
        id: Uuid::new_v4().to_string(),
        direction,
        children: vec![root.clone(), new_pane],
        sizes: vec![0.5, 0.5],
    }
}

fn create_split_from_pane(
    existing_pane: WorkspaceNode,
    new_pane: WorkspaceNode,
    hint: &SplitHint,
) -> WorkspaceNode {
    let children = match hint.position {
        SplitPosition::Left | SplitPosition::Top => vec![new_pane, existing_pane],
        SplitPosition::Right | SplitPosition::Bottom => vec![existing_pane, new_pane],
    };
    WorkspaceNode::Split {
        id: Uuid::new_v4().to_string(),
        direction: hint.direction,
        children,
        sizes: vec![0.5, 0.5],
    }
}

pub fn insert_pane_into_workspace(
    root: &WorkspaceNode,
    session_id: EntityId,
    hint: &SplitHint,
) -> WorkspaceNode {
    if collect_session_ids(root).iter().any(|id| id == &session_id) {
        return root.clone();
    }

    let new_pane = WorkspaceNode::Pane {
        id: Uuid::new_v4().to_string(),
        session_id,
    };
    if collect_session_ids(root).is_empty() {
        return new_pane;
    }

    let Some(ref target_id) = hint.target_session_id else {
        return create_split_from_pane(root.clone(), new_pane, hint);
    };

    insert_recursive(root, new_pane, target_id, hint)
}

fn insert_recursive(
    node: &WorkspaceNode,
    new_pane: WorkspaceNode,
    target_id: &str,
    hint: &SplitHint,
) -> WorkspaceNode {
    match node {
        WorkspaceNode::Pane { session_id, .. } if session_id == target_id => {
            create_split_from_pane(node.clone(), new_pane, hint)
        }
        WorkspaceNode::Split {
            id,
            direction,
            children,
            sizes,
        } => WorkspaceNode::Split {
            id: id.clone(),
            direction: *direction,
            children: children
                .iter()
                .map(|c| insert_recursive(c, new_pane.clone(), target_id, hint))
                .collect(),
            sizes: sizes.clone(),
        },
        _ => node.clone(),
    }
}

/// Move an existing member pane to a new split location inside the same workspace (#4037).
pub fn move_pane_in_workspace(
    root: &WorkspaceNode,
    member_session_id: &str,
    hint: &SplitHint,
) -> WorkspaceNode {
    let ids = collect_session_ids(root);
    if ids.len() <= 1 || !ids.iter().any(|id| id == member_session_id) {
        return root.clone();
    }
    if hint.target_session_id.as_deref() == Some(member_session_id) {
        return root.clone();
    }
    if let Some(ref target) = hint.target_session_id {
        if !ids.iter().any(|id| id == target) {
            return root.clone();
        }
    }

    let Some(pruned) = prune_workspace_node(root, member_session_id) else {
        return root.clone();
    };
    insert_pane_into_workspace(&pruned, member_session_id.to_string(), hint)
}

/// Update normalized child ratios for a specific split node ID (clamping each ratio >= `min_ratio`).
pub fn resize_workspace_split(
    node: &WorkspaceNode,
    split_id: &str,
    new_sizes: &[f32],
    min_ratio: f32,
) -> WorkspaceNode {
    match node {
        WorkspaceNode::Pane { .. } => node.clone(),
        WorkspaceNode::Split {
            id,
            direction,
            children,
            sizes,
        } => {
            if id == split_id && new_sizes.len() == children.len() && !children.is_empty() {
                let floor = min_ratio.clamp(0.02, 1.0 / children.len() as f32);
                let clamped: Vec<f32> = new_sizes.iter().map(|s| s.max(floor)).collect();
                let sum: f32 = clamped.iter().sum();
                let norm = clamped.into_iter().map(|s| s / sum).collect();
                WorkspaceNode::Split {
                    id: id.clone(),
                    direction: *direction,
                    children: children.clone(),
                    sizes: norm,
                }
            } else {
                WorkspaceNode::Split {
                    id: id.clone(),
                    direction: *direction,
                    children: children
                        .iter()
                        .map(|c| resize_workspace_split(c, split_id, new_sizes, min_ratio))
                        .collect(),
                    sizes: sizes.clone(),
                }
            }
        }
    }
}

impl Workspace {
    /// Toggle explicit pane magnification without ever binding bare `Esc`.
    pub fn toggle_magnify(&mut self, session_id: &str) {
        if self.magnified_session_id.as_deref() == Some(session_id) {
            self.magnified_session_id = None;
        } else if collect_session_ids(&self.root).iter().any(|id| id == session_id) {
            self.magnified_session_id = Some(session_id.to_string());
            self.focused_session_id = Some(session_id.to_string());
        }
    }
}
