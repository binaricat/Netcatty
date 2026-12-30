//! In-memory closed-tab history (`domain/closedTabHistory.ts`).
//!
//! Snapshots never persist to disk and never carry credentials, one-shot startup
//! scripts, or live transport reuse handles. GPUI records panes as
//! [`SessionRestoreTab`] values (the same shape used by session restore).

use std::collections::{BTreeMap, HashSet};

use uuid::Uuid;

use crate::models::settings::SessionRestoreTab;
use crate::workspace::{collect_session_ids, WorkspaceNode, WorkspaceViewMode};

pub const DEFAULT_CLOSED_TAB_HISTORY_LIMIT: usize = 20;
pub const LOCAL_TERMINAL_HOST_ID: &str = "local-terminal";

/// Non-secret snapshot of one closed terminal pane.
pub type ClosedTerminalSessionSnapshot = SessionRestoreTab;

#[derive(Debug, Clone, PartialEq)]
pub struct ClosedSessionTabEntry {
    pub source_id: String,
    pub closed_at_ms: i64,
    pub session: ClosedTerminalSessionSnapshot,
    pub font_size: Option<f32>,
    pub charset: Option<String>,
    pub custom_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClosedWorkspaceTabEntry {
    pub source_id: String,
    pub closed_at_ms: i64,
    pub title: String,
    pub auto_title: Option<bool>,
    pub generated_title: Option<bool>,
    pub view_mode: WorkspaceViewMode,
    pub snippet_id: Option<String>,
    pub root: WorkspaceNode,
    pub focused_session_id: Option<String>,
    pub focus_session_order: Vec<String>,
    pub sessions: Vec<ClosedTerminalSessionSnapshot>,
    pub session_font_sizes: BTreeMap<String, f32>,
    pub session_names: BTreeMap<String, String>,
    pub session_charsets: BTreeMap<String, String>,
    pub explicit_workspace: bool,
    pub anchor_chat_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClosedTabEntry {
    Session(ClosedSessionTabEntry),
    Workspace(ClosedWorkspaceTabEntry),
}

impl ClosedTabEntry {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::Session(_) => "session",
            Self::Workspace(_) => "workspace",
        }
    }

    pub fn source_id(&self) -> &str {
        match self {
            Self::Session(entry) => entry.source_id.as_str(),
            Self::Workspace(entry) => entry.source_id.as_str(),
        }
    }

    pub fn closed_at_ms(&self) -> i64 {
        match self {
            Self::Session(entry) => entry.closed_at_ms,
            Self::Workspace(entry) => entry.closed_at_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReopenClosedTabMaterialized {
    Session {
        tab_id: String,
        session: ClosedTerminalSessionSnapshot,
        font_size: Option<f32>,
        charset: Option<String>,
        custom_name: Option<String>,
    },
    Workspace {
        tab_id: String,
        entry: ClosedWorkspaceTabEntry,
    },
}

fn unique_strings(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut next = Vec::new();
    for value in values {
        if value.is_empty() || !seen.insert(value.clone()) {
            continue;
        }
        next.push(value);
    }
    next
}

/// Prune panes that are not in `valid_session_ids`, collapsing single-child splits
/// and renormalizing sibling sizes (parity with `pruneAndCloneWorkspaceRoot`).
pub fn prune_and_clone_workspace_root(
    node: &WorkspaceNode,
    valid_session_ids: &HashSet<String>,
) -> Option<WorkspaceNode> {
    match node {
        WorkspaceNode::Pane { id, session_id } => {
            if valid_session_ids.contains(session_id) {
                Some(WorkspaceNode::Pane {
                    id: id.clone(),
                    session_id: session_id.clone(),
                })
            } else {
                None
            }
        }
        WorkspaceNode::Split {
            id,
            direction,
            children,
            sizes,
        } => {
            let kept: Vec<(WorkspaceNode, usize)> = children
                .iter()
                .enumerate()
                .filter_map(|(original_index, child)| {
                    prune_and_clone_workspace_root(child, valid_session_ids)
                        .map(|child| (child, original_index))
                })
                .collect();
            if kept.is_empty() {
                return None;
            }
            if kept.len() == 1 {
                return Some(kept.into_iter().next().unwrap().0);
            }
            let can_reuse_sizes = sizes.len() == children.len()
                && sizes.iter().all(|size| size.is_finite() && *size > 0.0);
            let mut next_sizes: Vec<f32> = if can_reuse_sizes {
                kept.iter()
                    .map(|(_, original_index)| sizes[*original_index])
                    .collect()
            } else {
                vec![1.0 / kept.len() as f32; kept.len()]
            };
            let total: f32 = next_sizes.iter().sum();
            if total > 0.0 {
                for size in &mut next_sizes {
                    *size /= total;
                }
            } else {
                next_sizes = vec![1.0 / kept.len() as f32; kept.len()];
            }
            Some(WorkspaceNode::Split {
                id: id.clone(),
                direction: *direction,
                children: kept.into_iter().map(|(child, _)| child).collect(),
                sizes: next_sizes,
            })
        }
    }
}

/// Build a closed-session snapshot from a restore pane. Returns `None` for
/// ephemeral hosts (parity with excluding `ephemeralHost` / `hiddenFromTabs`).
pub fn create_closed_session_snapshot(
    session: &SessionRestoreTab,
    options: CreateClosedSessionOptions<'_>,
) -> Option<ClosedTerminalSessionSnapshot> {
    if session.ephemeral_host {
        return None;
    }
    let mut snapshot = session.clone();
    if let Some(last_cwd) = options
        .last_cwd
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        snapshot.last_cwd = Some(last_cwd.to_owned());
    } else if snapshot
        .last_cwd
        .as_deref()
        .is_some_and(|value| value.trim().is_empty())
    {
        snapshot.last_cwd = None;
    }
    if snapshot.protocol == "local" {
        if let Some(cwd) = snapshot.last_cwd.clone() {
            snapshot.local.local_start_dir = Some(cwd);
        }
    }
    Some(snapshot)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateClosedSessionOptions<'a> {
    pub last_cwd: Option<&'a str>,
}

pub fn create_closed_session_entry(
    session: &SessionRestoreTab,
    source_id: impl Into<String>,
    closed_at_ms: i64,
    options: CreateClosedSessionOptions<'_>,
) -> Option<ClosedSessionTabEntry> {
    let snapshot = create_closed_session_snapshot(session, options)?;
    Some(ClosedSessionTabEntry {
        source_id: source_id.into(),
        closed_at_ms,
        session: snapshot,
        font_size: None,
        charset: None,
        custom_name: None,
    })
}

#[derive(Debug, Clone, Default)]
pub struct CreateClosedWorkspaceOptions {
    pub closed_at_ms: i64,
    pub title: String,
    pub auto_title: Option<bool>,
    pub generated_title: Option<bool>,
    pub view_mode: WorkspaceViewMode,
    pub snippet_id: Option<String>,
    pub focused_session_id: Option<String>,
    pub focus_session_order: Vec<String>,
    pub session_font_sizes: BTreeMap<String, f32>,
    pub session_names: BTreeMap<String, String>,
    pub session_charsets: BTreeMap<String, String>,
    pub explicit_workspace: bool,
    pub anchor_chat_id: Option<String>,
}

pub fn create_closed_workspace_entry(
    root: &WorkspaceNode,
    sessions: impl IntoIterator<Item = SessionRestoreTab>,
    options: CreateClosedWorkspaceOptions,
) -> Option<ClosedWorkspaceTabEntry> {
    let mut snapshots_by_id = BTreeMap::new();
    for session in sessions {
        let source_session_id = session.tab_id.clone();
        if let Some(snapshot) =
            create_closed_session_snapshot(&session, CreateClosedSessionOptions {
                last_cwd: session.last_cwd.as_deref(),
            })
        {
            snapshots_by_id.insert(source_session_id, snapshot);
        }
    }
    if snapshots_by_id.is_empty() {
        return None;
    }
    let valid_session_ids: HashSet<String> = snapshots_by_id.keys().cloned().collect();
    let pruned_root = prune_and_clone_workspace_root(root, &valid_session_ids)?;
    let root_session_ids = collect_session_ids(&pruned_root);
    if root_session_ids.is_empty() {
        return None;
    }
    let root_session_id_set: HashSet<String> = root_session_ids.iter().cloned().collect();
    let ordered_snapshots: Vec<_> = root_session_ids
        .iter()
        .filter_map(|id| snapshots_by_id.get(id).cloned())
        .collect();
    let focused_session_id = options
        .focused_session_id
        .filter(|id| root_session_id_set.contains(id))
        .or_else(|| root_session_ids.first().cloned());
    let focus_session_order = unique_strings(options.focus_session_order)
        .into_iter()
        .filter(|id| root_session_id_set.contains(id))
        .collect::<Vec<_>>();
    let mut session_charsets = options.session_charsets;
    session_charsets.retain(|id, _| root_session_id_set.contains(id));
    let mut session_font_sizes = BTreeMap::new();
    let mut session_names = BTreeMap::new();
    for id in &root_session_ids {
        if let Some(size) = options.session_font_sizes.get(id) {
            session_font_sizes.insert(id.clone(), *size);
        }
        if let Some(name) = options.session_names.get(id) {
            session_names.insert(id.clone(), name.clone());
        }
    }
    Some(ClosedWorkspaceTabEntry {
        source_id: String::new(), // filled by caller
        closed_at_ms: options.closed_at_ms,
        title: options.title,
        auto_title: options.auto_title,
        generated_title: options.generated_title,
        view_mode: options.view_mode,
        snippet_id: options.snippet_id,
        root: pruned_root,
        focused_session_id,
        focus_session_order,
        sessions: ordered_snapshots,
        session_font_sizes,
        session_names,
        session_charsets,
        explicit_workspace: options.explicit_workspace,
        anchor_chat_id: options.anchor_chat_id,
    })
}

pub fn is_closed_session_snapshot_restorable(
    snapshot: &ClosedTerminalSessionSnapshot,
    available_host_ids: Option<&HashSet<String>>,
) -> bool {
    if snapshot.ephemeral_host {
        return false;
    }
    let Some(available) = available_host_ids else {
        return true;
    };
    if snapshot.protocol == "local"
        && snapshot
            .host_id
            .as_deref()
            .is_none_or(|id| id.is_empty() || id == LOCAL_TERMINAL_HOST_ID)
    {
        return true;
    }
    if snapshot.protocol == "serial"
        && snapshot
            .serial_config
            .as_ref()
            .is_some_and(|config| !config.path.is_empty())
        && snapshot
            .host_id
            .as_deref()
            .is_some_and(|id| id.starts_with("serial-"))
    {
        return true;
    }
    snapshot
        .host_id
        .as_deref()
        .is_some_and(|id| !id.is_empty() && available.contains(id))
}

fn prune_single_closed_tab_entry(
    entry: ClosedTabEntry,
    available_host_ids: Option<&HashSet<String>>,
) -> Option<ClosedTabEntry> {
    match entry {
        ClosedTabEntry::Session(entry) => {
            if is_closed_session_snapshot_restorable(&entry.session, available_host_ids) {
                Some(ClosedTabEntry::Session(entry))
            } else {
                None
            }
        }
        ClosedTabEntry::Workspace(mut entry) => {
            let surviving: Vec<_> = entry
                .sessions
                .iter()
                .filter(|snapshot| {
                    is_closed_session_snapshot_restorable(snapshot, available_host_ids)
                })
                .cloned()
                .collect();
            if surviving.is_empty() {
                return None;
            }
            let surviving_ids: HashSet<String> =
                surviving.iter().map(|snapshot| snapshot.tab_id.clone()).collect();
            let pruned_root = prune_and_clone_workspace_root(&entry.root, &surviving_ids)?;
            let root_session_ids = collect_session_ids(&pruned_root);
            if root_session_ids.is_empty() {
                return None;
            }
            let root_session_id_set: HashSet<String> = root_session_ids.iter().cloned().collect();
            let ordered_sessions: Vec<_> = root_session_ids
                .iter()
                .filter_map(|id| {
                    surviving
                        .iter()
                        .find(|snapshot| snapshot.tab_id == *id)
                        .cloned()
                })
                .collect();
            entry.focused_session_id = entry
                .focused_session_id
                .filter(|id| root_session_id_set.contains(id))
                .or_else(|| root_session_ids.first().cloned());
            entry.focus_session_order = unique_strings(entry.focus_session_order)
                .into_iter()
                .filter(|id| root_session_id_set.contains(id))
                .collect();
            entry.root = pruned_root;
            entry.sessions = ordered_sessions;
            entry
                .session_font_sizes
                .retain(|id, _| root_session_id_set.contains(id));
            entry.session_charsets.retain(|id, _| root_session_id_set.contains(id));
            entry
                .session_names
                .retain(|id, _| root_session_id_set.contains(id));
            Some(ClosedTabEntry::Workspace(entry))
        }
    }
}

pub fn push_closed_tab_entry(
    history: Vec<ClosedTabEntry>,
    entry: Option<ClosedTabEntry>,
    max_entries: usize,
) -> Vec<ClosedTabEntry> {
    let Some(entry) = entry else {
        return history;
    };
    if max_entries == 0 {
        return history;
    }
    if history.iter().any(|existing| {
        existing.kind_label() == entry.kind_label() && existing.source_id() == entry.source_id()
    }) {
        return history;
    }
    let mut next = history;
    next.push(entry);
    if next.len() > max_entries {
        let skip = next.len() - max_entries;
        next = next.into_iter().skip(skip).collect();
    }
    next
}

pub fn prune_closed_tab_entries(
    history: &[ClosedTabEntry],
    available_host_ids: Option<&HashSet<String>>,
) -> Vec<ClosedTabEntry> {
    history
        .iter()
        .cloned()
        .filter_map(|entry| prune_single_closed_tab_entry(entry, available_host_ids))
        .collect()
}

pub fn pop_closed_tab_entry(
    history: Vec<ClosedTabEntry>,
    available_host_ids: Option<&HashSet<String>>,
) -> (Option<ClosedTabEntry>, Vec<ClosedTabEntry>) {
    let mut remaining = history;
    while let Some(candidate) = remaining.pop() {
        if let Some(pruned) = prune_single_closed_tab_entry(candidate, available_host_ids) {
            return (Some(pruned), remaining);
        }
    }
    (None, Vec::new())
}

fn mint_id() -> String {
    Uuid::new_v4().to_string()
}

fn remap_workspace_node(
    node: &WorkspaceNode,
    session_id_map: &BTreeMap<String, String>,
) -> WorkspaceNode {
    match node {
        WorkspaceNode::Pane { session_id, .. } => {
            let new_session_id = session_id_map
                .get(session_id)
                .cloned()
                .unwrap_or_else(|| session_id.clone());
            WorkspaceNode::Pane {
                id: mint_id(),
                session_id: new_session_id,
            }
        }
        WorkspaceNode::Split {
            direction,
            children,
            sizes,
            ..
        } => WorkspaceNode::Split {
            id: mint_id(),
            direction: *direction,
            children: children
                .iter()
                .map(|child| remap_workspace_node(child, session_id_map))
                .collect(),
            sizes: sizes.clone(),
        },
    }
}

#[derive(Debug, Clone, Default)]
pub struct MaterializeClosedTabOptions<'a> {
    /// Live vault host labels/usernames/hostnames keyed by host id.
    pub hosts_by_id: Option<&'a BTreeMap<String, LiveHostRefresh>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveHostRefresh {
    pub label: String,
    pub hostname: String,
    pub username: String,
    pub port: Option<u16>,
}

fn refresh_session_from_live_host(
    mut snapshot: ClosedTerminalSessionSnapshot,
    hosts_by_id: Option<&BTreeMap<String, LiveHostRefresh>>,
) -> ClosedTerminalSessionSnapshot {
    if let Some(host_id) = snapshot.host_id.as_deref() {
        if let Some(live) = hosts_by_id.and_then(|hosts| hosts.get(host_id)) {
            snapshot.title = live.label.clone();
            if let Some(target) = snapshot.network_target.as_mut() {
                target.hostname = live.hostname.clone();
                if snapshot.protocol != "local" {
                    target.username = live.username.clone();
                }
                // A missing companion port inherits the desktop config, never the SSH port.
                if target.port.is_none() && snapshot.desktop_companion.is_none() {
                    target.port = live.port;
                }
            } else if matches!(snapshot.protocol.as_str(), "ssh" | "telnet" | "mosh" | "et") {
                snapshot.network_target = Some(crate::models::settings::SessionNetworkTarget {
                    hostname: live.hostname.clone(),
                    username: live.username.clone(),
                    port: live.port.or(snapshot.selected_port),
                });
            }
            snapshot.address = Some(if snapshot.protocol == "local" {
                "local".into()
            } else {
                format!("{}@{}", live.username, live.hostname)
            });
        }
    }
    if snapshot.protocol == "local" {
        if let Some(cwd) = snapshot.last_cwd.clone() {
            snapshot.local.local_start_dir = Some(cwd);
        }
    }
    snapshot
}

pub fn materialize_closed_tab_entry(
    entry: ClosedTabEntry,
    options: MaterializeClosedTabOptions<'_>,
) -> Option<ReopenClosedTabMaterialized> {
    match entry {
        ClosedTabEntry::Session(entry) => {
            let mut session =
                refresh_session_from_live_host(entry.session, options.hosts_by_id);
            let tab_id = format!("tab-reopen-{}", mint_id());
            let session_id = format!("sess-{tab_id}");
            session.tab_id = session_id;
            Some(ReopenClosedTabMaterialized::Session {
                tab_id,
                font_size: entry.font_size,
                charset: entry.charset,
                custom_name: entry.custom_name,
                session,
            })
        }
        ClosedTabEntry::Workspace(entry) => {
            let mut session_id_map = BTreeMap::new();
            for snapshot in &entry.sessions {
                session_id_map.insert(snapshot.tab_id.clone(), format!("sess-{}", mint_id()));
            }
            let tab_id = format!("tab-reopen-{}", mint_id());
            let remapped_root = remap_workspace_node(&entry.root, &session_id_map);
            let mut sessions = Vec::new();
            let mut session_font_sizes = BTreeMap::new();
            let mut session_names = BTreeMap::new();
            let mut session_charsets = BTreeMap::new();
            for snapshot in entry.sessions {
                let old_id = snapshot.tab_id.clone();
                let Some(new_id) = session_id_map.get(&old_id).cloned() else {
                    continue;
                };
                let mut refreshed =
                    refresh_session_from_live_host(snapshot, options.hosts_by_id);
                refreshed.tab_id = new_id.clone();
                if let Some(size) = entry.session_font_sizes.get(&old_id) {
                    session_font_sizes.insert(new_id.clone(), *size);
                }
                if let Some(charset) = entry.session_charsets.get(&old_id) {
                    session_charsets.insert(new_id.clone(), charset.clone());
                }
                if let Some(name) = entry.session_names.get(&old_id) {
                    session_names.insert(new_id.clone(), name.clone());
                }
                sessions.push(refreshed);
            }
            if sessions.is_empty() {
                return None;
            }
            let focused_session_id = entry
                .focused_session_id
                .as_ref()
                .and_then(|id| session_id_map.get(id).cloned())
                .or_else(|| sessions.first().map(|session| session.tab_id.clone()));
            let focus_session_order = entry
                .focus_session_order
                .iter()
                .filter_map(|id| session_id_map.get(id).cloned())
                .collect();
            Some(ReopenClosedTabMaterialized::Workspace {
                tab_id,
                entry: ClosedWorkspaceTabEntry {
                    source_id: entry.source_id,
                    closed_at_ms: entry.closed_at_ms,
                    title: entry.title,
                    auto_title: entry.auto_title,
                    generated_title: entry.generated_title,
                    view_mode: entry.view_mode,
                    snippet_id: entry.snippet_id,
                    root: remapped_root,
                    focused_session_id,
                    focus_session_order,
                    sessions,
                    session_font_sizes,
                    session_names,
                    session_charsets,
                    explicit_workspace: entry.explicit_workspace,
                    anchor_chat_id: entry.anchor_chat_id,
                },
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::settings::{RestoredLocalShell, SessionNetworkTarget};
    use crate::models::SerialConfig;
    use crate::workspace::SplitDirection;

    fn ssh_pane(id: &str, host_id: &str) -> SessionRestoreTab {
        SessionRestoreTab {
            desktop_companion: None,
            ephemeral_host: false,
            require_fresh_connection: false,
            network_target: Some(SessionNetworkTarget {
                hostname: format!("{id}.example.test"),
                username: "ops".into(),
                port: Some(22),
            }),
            ssh_transport: None,
            serial_config: None,
            local: RestoredLocalShell::default(),
            tab_id: id.into(),
            selected_port: Some(22),
            title: format!("Host {id}"),
            protocol: "ssh".into(),
            host_id: Some(host_id.into()),
            address: Some(format!("ops@{id}.example.test")),
            distro: None,
            last_cwd: None,
        }
    }

    fn local_pane(id: &str) -> SessionRestoreTab {
        SessionRestoreTab {
            desktop_companion: None,
            ephemeral_host: false,
            require_fresh_connection: false,
            network_target: None,
            ssh_transport: None,
            serial_config: None,
            local: RestoredLocalShell {
                local_shell: Some("/bin/zsh".into()),
                local_shell_args: Some(vec!["-l".into()]),
                local_start_dir: Some("/tmp".into()),
                ..Default::default()
            },
            tab_id: id.into(),
            selected_port: None,
            title: "Local".into(),
            protocol: "local".into(),
            host_id: Some(LOCAL_TERMINAL_HOST_ID.into()),
            address: Some("local".into()),
            distro: None,
            last_cwd: Some("/Users/dev/workspace".into()),
        }
    }

    #[test]
    fn create_closed_session_snapshot_skips_ephemeral_and_keeps_cwd() {
        let mut ephemeral = ssh_pane("s1", "host-s1");
        ephemeral.ephemeral_host = true;
        assert!(create_closed_session_snapshot(
            &ephemeral,
            CreateClosedSessionOptions::default()
        )
        .is_none());

        let snapshot = create_closed_session_snapshot(
            &local_pane("local-1"),
            CreateClosedSessionOptions {
                last_cwd: Some("/srv/app"),
            },
        )
        .expect("local snapshot");
        assert_eq!(snapshot.last_cwd.as_deref(), Some("/srv/app"));
        assert_eq!(snapshot.local.local_start_dir.as_deref(), Some("/srv/app"));
    }

    #[test]
    fn push_closed_tab_entry_enforces_lifo_limit_and_dedupes_source_id() {
        let mut history = Vec::new();
        for i in 1..=DEFAULT_CLOSED_TAB_HISTORY_LIMIT + 5 {
            let pane = ssh_pane(&format!("s-{i}"), &format!("host-s-{i}"));
            let entry = create_closed_session_entry(
                &pane,
                format!("s-{i}"),
                i as i64,
                CreateClosedSessionOptions::default(),
            )
            .map(ClosedTabEntry::Session);
            history = push_closed_tab_entry(history, entry, DEFAULT_CLOSED_TAB_HISTORY_LIMIT);
        }
        assert_eq!(history.len(), DEFAULT_CLOSED_TAB_HISTORY_LIMIT);
        assert_eq!(history[0].source_id(), "s-6");
        assert_eq!(history[history.len() - 1].source_id(), "s-25");

        let dup = create_closed_session_entry(
            &ssh_pane("s-25", "host-s-25"),
            "s-25",
            999,
            CreateClosedSessionOptions::default(),
        )
        .map(ClosedTabEntry::Session);
        let after_dup = push_closed_tab_entry(history, dup, DEFAULT_CLOSED_TAB_HISTORY_LIMIT);
        assert_eq!(after_dup.len(), DEFAULT_CLOSED_TAB_HISTORY_LIMIT);
        assert_eq!(after_dup[after_dup.len() - 1].closed_at_ms(), 25);

        let (first, next) = pop_closed_tab_entry(after_dup, None);
        assert_eq!(first.as_ref().map(ClosedTabEntry::source_id), Some("s-25"));
        let (second, _) = pop_closed_tab_entry(next, None);
        assert_eq!(second.as_ref().map(ClosedTabEntry::source_id), Some("s-24"));
    }

    #[test]
    fn restorable_rules_match_official_local_serial_and_vault_hosts() {
        let available = HashSet::from(["host-live".to_owned()]);
        assert!(is_closed_session_snapshot_restorable(
            &local_pane("local"),
            Some(&available)
        ));
        let mut serial = ssh_pane("serial-1", "serial-ttyUSB0");
        serial.protocol = "serial".into();
        serial.serial_config = Some(SerialConfig {
            path: "/dev/ttyUSB0".into(),
            baud_rate: 115200,
            data_bits: None,
            stop_bits: None,
            parity: None,
            flow_control: None,
            local_echo: None,
            line_mode: None,
            backspace_behavior: None,
            byte_oriented_backspace: None,
            extras: Default::default(),
        });
        serial.network_target = None;
        assert!(is_closed_session_snapshot_restorable(&serial, Some(&available)));

        assert!(!is_closed_session_snapshot_restorable(
            &ssh_pane("gone", "host-gone"),
            Some(&available)
        ));
        assert!(is_closed_session_snapshot_restorable(
            &ssh_pane("live", "host-live"),
            Some(&available)
        ));

        let mut ephemeral = ssh_pane("e", "host-live");
        ephemeral.ephemeral_host = true;
        assert!(!is_closed_session_snapshot_restorable(
            &ephemeral,
            Some(&available)
        ));
    }

    #[test]
    fn pop_skips_deleted_vault_hosts_but_keeps_local() {
        let mut history = Vec::new();
        let gone = create_closed_session_entry(
            &ssh_pane("gone", "host-gone"),
            "gone",
            1,
            CreateClosedSessionOptions::default(),
        )
        .map(ClosedTabEntry::Session);
        let local = create_closed_session_entry(
            &local_pane("local"),
            "local",
            2,
            CreateClosedSessionOptions::default(),
        )
        .map(ClosedTabEntry::Session);
        history = push_closed_tab_entry(history, gone, DEFAULT_CLOSED_TAB_HISTORY_LIMIT);
        history = push_closed_tab_entry(history, local, DEFAULT_CLOSED_TAB_HISTORY_LIMIT);
        let available = HashSet::from(["host-live".to_owned()]);
        let (entry, next) = pop_closed_tab_entry(history, Some(&available));
        assert_eq!(entry.as_ref().map(ClosedTabEntry::source_id), Some("local"));
        // Unrestorable older entries remain until a later pop encounters and discards them.
        assert_eq!(next.len(), 1);
        let (skipped, empty) = pop_closed_tab_entry(next, Some(&available));
        assert!(skipped.is_none());
        assert!(empty.is_empty());
    }

    #[test]
    fn materialize_workspace_mints_fresh_ids_and_refreshes_hosts() {
        let left = ssh_pane("sess-a", "host-a");
        let right = ssh_pane("sess-b", "host-b");
        let root = WorkspaceNode::Split {
            id: "split-1".into(),
            direction: SplitDirection::Horizontal,
            children: vec![
                WorkspaceNode::Pane {
                    id: "pane-a".into(),
                    session_id: "sess-a".into(),
                },
                WorkspaceNode::Pane {
                    id: "pane-b".into(),
                    session_id: "sess-b".into(),
                },
            ],
            sizes: vec![0.4, 0.6],
        };
        let mut entry = create_closed_workspace_entry(
            &root,
            [left, right],
            CreateClosedWorkspaceOptions {
                closed_at_ms: 10,
                title: "Ops".into(),
                session_charsets: BTreeMap::from([
                    ("sess-a".into(), "gb18030".into()),
                    ("sess-b".into(), "windows-1252".into()),
                    ("missing".into(), "utf-8".into()),
                ]),
                view_mode: WorkspaceViewMode::Split,
                focused_session_id: Some("sess-b".into()),
                focus_session_order: vec!["sess-b".into(), "sess-a".into()],
                explicit_workspace: true,
                ..Default::default()
            },
        )
        .expect("workspace entry");
        entry.source_id = "ws-1".into();
        assert_eq!(entry.session_charsets.len(), 2);
        let (pruned, _) = pop_closed_tab_entry(
            vec![ClosedTabEntry::Workspace(entry.clone())],
            Some(&HashSet::from(["host-b".to_owned()])),
        );
        let Some(ClosedTabEntry::Workspace(pruned)) = pruned else {
            panic!("expected the remaining workspace");
        };
        assert_eq!(pruned.session_charsets, BTreeMap::from([("sess-b".into(), "windows-1252".into())]));

        let hosts = BTreeMap::from([(
            "host-a".to_owned(),
            LiveHostRefresh {
                label: "App Server".into(),
                hostname: "app.live.test".into(),
                username: "deploy".into(),
                port: Some(2222),
            },
        )]);
        let materialized = materialize_closed_tab_entry(
            ClosedTabEntry::Workspace(entry),
            MaterializeClosedTabOptions {
                hosts_by_id: Some(&hosts),
            },
        )
        .expect("materialized");
        let ReopenClosedTabMaterialized::Workspace { tab_id, entry } = materialized else {
            panic!("expected workspace");
        };
        assert!(tab_id.starts_with("tab-reopen-"));
        assert_eq!(entry.sessions.len(), 2);
        assert_ne!(entry.sessions[0].tab_id, "sess-a");
        assert_ne!(entry.sessions[1].tab_id, "sess-b");
        assert_eq!(entry.session_charsets.len(), 2);
        assert_eq!(entry.session_charsets[&entry.sessions[0].tab_id], "gb18030");
        assert_eq!(entry.session_charsets[&entry.sessions[1].tab_id], "windows-1252");
        let refreshed = entry
            .sessions
            .iter()
            .find(|session| session.host_id.as_deref() == Some("host-a"))
            .expect("host-a pane");
        assert_eq!(refreshed.title, "App Server");
        assert_eq!(
            refreshed.network_target.as_ref().map(|t| t.hostname.as_str()),
            Some("app.live.test")
        );
        assert_eq!(
            refreshed.network_target.as_ref().map(|t| t.username.as_str()),
            Some("deploy")
        );
        let ids = collect_session_ids(&entry.root);
        assert_eq!(ids.len(), 2);
        assert!(entry
            .focused_session_id
            .as_ref()
            .is_some_and(|id| ids.contains(id)));
    }
}
