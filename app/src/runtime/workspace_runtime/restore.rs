use super::*;
use netcatty_domain::models::settings::SessionRestoreTab;
use netcatty_terminal::workspace::SplitWorkspaceNode;
use netcatty_transport::ssh::SshClientConnection;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredWorkspace {
    pub root: SplitWorkspaceNode,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub focused_session_id: String,
    pub view_mode: WorkspaceViewMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_session_order: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_mount_order: Vec<String>,
    /// Imported panes have a layout, not permission to run startup commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub awaiting_reconnect: Vec<String>,
    #[serde(default)]
    pub explicit_workspace: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated_title: bool,
    pub panes: BTreeMap<String, SessionRestoreTab>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub custom_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_chat_id: Option<String>,
    #[serde(default, skip_serializing_if="BTreeMap::is_empty")]
    pub session_names: BTreeMap<String,String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub session_font_sizes: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub session_charsets: BTreeMap<String, String>,
}

impl RestoredWorkspace {
    /// Prune temporary sessions without changing the live layout used by split/copy/detach.
    /// An originally empty workspace keeps its identity; an all-temporary tree is discarded.
    pub(crate) fn prune_ephemeral_panes(&mut self) -> bool {
        let temporary: Vec<_> = self.panes.iter()
            .filter(|(_, pane)| pane.ephemeral_host)
            .map(|(id, _)| id.clone())
            .collect();
        self.prune_restore_panes(temporary)
    }

    pub(crate) fn prune_restore_panes(&mut self, temporary: Vec<String>) -> bool {
        if temporary.is_empty() {
            return true;
        }
        if temporary.len() == self.panes.len() {
            return false;
        }
        let mut root = self.root.clone();
        for id in temporary {
            let Some(remaining) = root.prune_restored_session(&id) else { return false };
            root = remaining;
            self.panes.remove(&id);
            self.session_names.remove(&id);
            self.session_charsets.remove(&id);
            self.session_font_sizes.remove(&id);
        }
        self.root = root;
        self.focus_session_order.retain(|id| self.panes.contains_key(id));
        self.local_mount_order.retain(|id| self.panes.contains_key(id));
        self.awaiting_reconnect.retain(|id| self.panes.contains_key(id));
        if !self.panes.contains_key(&self.focused_session_id) {
            self.focused_session_id = self.root.collect_session_ids().into_iter().next().unwrap_or_default();
        }
        true
    }

    /// An explicit workspace keeps its identity and anchor when every pane was external.
    pub(crate) fn clear_restore_panes(&mut self, workspace_id: &str) {
        self.root = SplitWorkspaceNode::Split {
            id: format!("empty-{workspace_id}"),
            direction: netcatty_terminal::SplitDirection::Vertical,
            children: Vec::new(),
            sizes: Vec::new(),
        };
        self.panes.clear();
        self.focused_session_id.clear();
        self.session_names.clear();
        self.session_charsets.clear();
        self.session_font_sizes.clear();
        self.local_mount_order.clear();
        self.awaiting_reconnect.clear();
        self.focus_session_order.clear();
    }

    pub fn from_single_tab(tab: &SessionRestoreTab) -> Self {
        let id = format!("sess-{}", tab.tab_id);
        let mut pane = tab.clone();
        pane.tab_id = id.clone();
        Self {
            root: SplitWorkspaceNode::pane(id.clone()),
            focused_session_id: id.clone(),
            view_mode: WorkspaceViewMode::Split,
            focus_session_order: Vec::new(),
            local_mount_order: Vec::new(),
            awaiting_reconnect: Vec::new(),
            explicit_workspace: false,
            generated_title: false,
            panes: BTreeMap::from([(id, pane)]),
            session_charsets: BTreeMap::new(),
            session_font_sizes: BTreeMap::new(),
            session_names: BTreeMap::new(),
            custom_name: None,
            anchor_chat_id: None,
        }
    }
}

impl LiveWorkspaceController {
    pub fn open_workspace_layout(
        &mut self,
        id: &str,
        saved: &RestoredWorkspace,
        specs: BTreeMap<String, TerminalLaunchSpec>,
        copy_connections: Option<&BTreeMap<String, Arc<SshClientConnection>>>,
        theme: TerminalTheme,
        cx: &mut App,
    ) -> Option<Entity<SplitWorkspaceView>> {
        self.open_mixed_layout(id, saved, specs, copy_connections, theme, HashMap::new(), cx)
    }

    pub(crate) fn open_mixed_layout(
        &mut self,
        id: &str,
        saved: &RestoredWorkspace,
        mut specs: BTreeMap<String, TerminalLaunchSpec>,
        copy_connections: Option<&BTreeMap<String, Arc<SshClientConnection>>>,
        theme: TerminalTheme,
        mut panes: HashMap<String, Entity<TerminalView>>,
        cx: &mut App,
    ) -> Option<Entity<SplitWorkspaceView>> {
        let mut root = Some(saved.root.clone());
        let ws_bus = BroadcastBus::new();
        let mut members = saved.root.collect_session_ids();
        if !saved.local_mount_order.is_empty() && copy_connections.is_none() {
            let order: HashMap<_, _> = saved.local_mount_order.iter().enumerate()
                .map(|(index, id)| (id, index)).collect();
            members.sort_by_key(|id| order.get(id).copied());
        }
        for sid in members {
            if panes.contains_key(&sid) { continue; }
            let Some((pane, spec)) = saved.panes.get(&sid).zip(specs.remove(&sid)) else {
                root = root.and_then(|node| node.prune_restored_session(&sid));
                continue;
            };
            let reuse = copy_connections.and_then(|connections| connections.get(&sid)).cloned();
            let network_target = pane.recorded_network_target().or_else(|| {
                pane.selected_port.and_then(|_| spec.network_target())
            });
            // Supported restored remote sessions start a new connection after Vault hydration,
            // even if their pane is hidden. Copy sources only apply to live clones.
            let wait_for_reconnect = copy_connections.is_none() && (saved.awaiting_reconnect.contains(&sid)
                || matches!(spec, TerminalLaunchSpec::Local(_)));
            let initial_config = cx
                .try_global::<crate::shell::terminal_appearance::DefaultHostTerminalConfig>()
                .map(|g| g.0.clone())
                .unwrap_or_default();
            let session = self.sessions.prepare_session(
                sid.clone(),
                pane.title.clone(),
                pane.address.clone().unwrap_or_default(),
                spec,
                Some(theme.clone()),
                initial_config,
                self.runtime_callbacks.clone(),
                reuse,
                wait_for_reconnect,
                cx,
            );
            session.update(cx, |s, _| {
                s.cwd = pane.last_cwd.clone();
                s.network_target = network_target;
                s.ssh_transport = pane.ssh_transport.clone();
                s.require_fresh_connection = pane.require_fresh_connection;
                s.ephemeral_host = pane.ephemeral_host;
                s.custom_name = saved.session_names.get(&sid).cloned();
                s.session_font_size = saved
                    .session_font_sizes
                    .get(&sid)
                    .copied()
                    .filter(|v| v.is_finite());
            });
            let callbacks = self.view_callbacks.clone();
            panes.insert(sid, cx.new(|cx| TerminalView::new(session, callbacks, cx)));
        }
        let root = root?;
        let id = id.to_owned();
        let focus = if panes.contains_key(&saved.focused_session_id) {
            saved.focused_session_id.clone()
        } else if saved.explicit_workspace && matches!(&saved.root, SplitWorkspaceNode::Split { children, .. } if children.is_empty()) {
            String::new()
        } else {
            root.collect_session_ids().into_iter().find(|sid| panes.contains_key(sid))?
        };
        let view = cx.new(|_| {
            let mut ws = SplitWorkspaceView::from_layout(id.clone(), root, focus, panes);
            ws.view_mode = saved.view_mode;
            ws.custom_name = saved.custom_name.clone();
            ws.generated_title = saved.generated_title && saved.custom_name.is_none();
            ws.anchor_chat_id = saved.anchor_chat_id.clone();
            ws.focus_session_order = saved.focus_session_order.clone();
            ws
        });
        self.workspaces.insert(
            id.clone(),
            ManagedWorkspace {
                moved_to_popup: false,
                silent: false,
                explicit_workspace: saved.explicit_workspace || saved.custom_name.is_some() || saved.root.pane_count() > 1,
                workspace_id: id.clone(),
                view: view.clone(),
                workspace_broadcast: ws_bus,
            },
        );
        self.refresh_broadcast_members(&id, cx);
        Some(view)
    }
}

#[cfg(test)]
mod snapshot_pruning_tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn pruning_uses_tree_order_and_normalizes_surviving_nested_split_sizes() {
        let leaf = |id: &str| json!({"type":"pane", "id": format!("node-{id}"), "sessionId":id});
        let mut workspace: RestoredWorkspace = serde_json::from_value(json!({
            "root":{"type":"split","direction":"horizontal","id":"root","children":[
                leaf("temp"), {
                    "type":"split","direction":"vertical","id":"inner","sizes":[0.2,0.3,0.5],
                    "children":[leaf("keep-b"),leaf("temp-2"),leaf("keep-a")]
                }],"sizes":[0.4,0.6]},
            "focusSessionOrder":["temp-2","keep-a","temp","keep-b"],"focusedSessionId":"temp",
            "explicitWorkspace":true,"viewMode":"focus","panes":{},
            "sessionNames":{"temp":"removed","keep-a":"retained"},"sessionFontSizes":{"temp-2":12,"keep-b":15}
        })).unwrap();
        for id in ["temp","temp-2","keep-a","keep-b"] {
            let mut pane: SessionRestoreTab = serde_json::from_value(json!({
                "tabId":id,"title":id,"protocol":"ssh"
            })).unwrap();
            pane.ephemeral_host = id.starts_with("temp");
            workspace.panes.insert(id.to_owned(), pane);
        }
        assert!(workspace.prune_ephemeral_panes());
        assert_eq!(workspace.root.collect_session_ids(), ["keep-b","keep-a"]);
        assert_eq!(workspace.focused_session_id, "keep-b");
        assert_eq!(workspace.focus_session_order, ["keep-a","keep-b"]);
        assert_eq!(workspace.session_names.len(), 1);
        assert_eq!(workspace.session_font_sizes.len(), 1);
        let row: Value = serde_json::to_value(&workspace.root).unwrap();
        assert_eq!(row["id"], "inner");
        assert!((row["sizes"][0].as_f64().unwrap() - 2.0/7.0).abs() < 0.00001);
        for pane in workspace.panes.values_mut() { pane.ephemeral_host = true; }
        assert!(!workspace.prune_ephemeral_panes());
    }
}
