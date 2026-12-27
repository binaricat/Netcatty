use super::*;
use netcatty_terminal::workspace::SplitWorkspaceNode;
use std::collections::BTreeMap;

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn copy_node_ids(node: &mut SplitWorkspaceNode, session_ids: &BTreeMap<String, String>) {
    match node {
        SplitWorkspaceNode::Pane { id, session_id } => {
            *id = new_id();
            *session_id = session_ids[session_id].clone();
        }
        SplitWorkspaceNode::Split { id, children, .. } => {
            *id = new_id();
            for child in children {
                copy_node_ids(child, session_ids);
            }
        }
    }
}

impl NetcattyShell {
    pub(super) fn copy_workspace(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_index) = self.tabs.iter().position(|tab| tab.id == source) else {
            return;
        };
        let source_tab = self.tabs[tab_index].clone();
        if self.workspace_controller.get_workspace(source).is_none() {
            // A restored remote-only workspace can still be unmounted in the background.
            self.restore_terminal_workspace(&source_tab, cx);
        }
        let Some(layout) = self.snapshot_terminal_workspace(source, cx) else {
            return;
        };
        let source = source.to_owned();
        let capture = self.capture_ssh_directories(&layout.root.collect_session_ids(), cx);
        capture.in_window(self, window, cx, move |shell, dirs, window, cx| {
            let Some(current) = shell.snapshot_terminal_workspace(&source, cx) else {
                return;
            };
            // Focus, layout or order may change while one of the probes is in flight.
            if current.root != layout.root
                || current.anchor_chat_id != layout.anchor_chat_id
                || current.custom_name != layout.custom_name
                || current.view_mode != layout.view_mode
                || current.focus_session_order != layout.focus_session_order
                || current.focused_session_id != layout.focused_session_id
            {
                return;
            }
            shell.finish_workspace_copy(&source, current, dirs, window, cx);
        });
    }

    fn finish_workspace_copy(
        &mut self,
        source: &str,
        mut layout: crate::runtime::workspace_runtime::RestoredWorkspace,
        directories: super::ssh_cwd::CapturedDirectories,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_fresh_shell_hosts();
        let Some(source_tab) = self.tabs.iter().find(|tab| tab.id == source).cloned() else {
            return;
        };
        let mut copies = BTreeMap::new();
        let mut sources = BTreeMap::new();
        let mut connections = BTreeMap::new();
        let mut specs = BTreeMap::new();
        for sid in layout.root.collect_session_ids() {
            if layout.panes.get(&sid).is_some_and(|p|matches!(p.protocol.as_str(),"rdp"|"vnc")) {
                copies.insert(sid,new_id());
                continue;
            }
            if let Some(spec) =
                self.cloned_pane_for_workspace(source, &sid, TerminalCopyAction::Copy, cx)
            {
                let id = new_id();
                copies.insert(sid.clone(), id.clone());
                if let Some(connection) = self.workspace_controller.sessions.reusable_shell_connection(&sid, &spec) {
                    connections.insert(id.clone(), connection);
                }
                sources.insert(id.clone(), sid);
                specs.insert(id, spec);
            } else if let Some(pruned) = layout.root.clone().remove_session(&sid) {
                layout.root = pruned;
            } else {
                return;
            }
        }
        if copies.is_empty() {
            return;
        }
        copy_node_ids(&mut layout.root, &copies);
        layout.focused_session_id = copies
            .get(&layout.focused_session_id)
            .cloned()
            .unwrap_or_default();
        layout.panes = layout
            .panes
            .into_iter()
            .filter_map(|(sid, mut pane)| {
                let id = copies.get(&sid)?.clone();
                if let Some(name) = layout.session_names.get(&sid) {
                    pane.title = name.clone();
                }
                pane.tab_id = id.clone();
                // A copy learns its own cwd from the new process. The launch spec
                // and pending SSH cd carry any directory inherited from the source.
                pane.last_cwd = None;
                pane.require_fresh_connection = false;
                Some((id, pane))
            })
            .collect();
        layout.session_charsets = layout.session_charsets.into_iter()
            .filter_map(|(sid, charset)| Some((copies.get(&sid)?.clone(), charset))).collect();
        layout.session_font_sizes = layout
            .session_font_sizes
            .into_iter()
            .filter_map(|(sid, size)| Some((copies.get(&sid)?.clone(), size)))
            .collect();
        layout.focus_session_order = layout
            .focus_session_order
            .iter()
            .filter_map(|sid| copies.get(sid).cloned())
            .collect();
        layout.session_names.clear();
        layout.anchor_chat_id = None;
        let id = format!("ws-{}", new_id());
        let surfaces = self.workspace_desktop_views(&layout,cx);
        let Some(view) = self.workspace_controller.open_mixed_layout(
            &id,
            &layout,
            specs,
            Some(&connections),
            self.current_terminal_theme(cx),
            surfaces,
            cx,
        ) else {
            return;
        };
        view.update(cx, |ws, _| ws.custom_name = layout.custom_name);
        let new_tab = WorkTabItem {
            id: id.clone(),
            ..source_tab
        };
        if let Some(host) = self.transient_hosts.get(source).cloned() {
            self.transient_hosts.insert(id.clone(), host);
        }
        for (original, copy) in &copies {
            if layout.panes.get(copy).is_some_and(|pane| {
                pane.ephemeral_host && matches!(pane.protocol.as_str(), "rdp" | "vnc")
            }) {
                if let Some(host) = self.transient_hosts.get(original).cloned() {
                    self.transient_hosts.insert(copy.clone(), host);
                }
            }
        }
        for (sid, pane) in &layout.panes {
            if matches!(pane.protocol.as_str(),"rdp"|"vnc") {
                self.connect_workspace_desktop(pane,cx);
                continue;
            }
            let mut tab = new_tab.clone();
            tab.host_id = pane.host_id.clone();
            tab.distro = pane.distro.clone();
            let host = tab
                .host_id
                .as_deref()
                .and_then(|host| self.resolved_session_host(source, host));
            if let Some(entity) = self.workspace_controller.sessions.get_session(sid) {
                self.apply_host_appearance(&entity, host.as_ref(), cx);
                if pane.protocol == "ssh" && matches!(entity.read(cx).protocol.as_str(), "ssh" | "local") {
                    let cwd = directories.get(&sources[sid]).cloned();
                    entity.update(cx, |s, _| s.pending_initial_cwd = cwd);
                }
            }
            self.bind_terminal_tab(&tab, sid, cx);
        }
        self.insert_copied_tab(source, new_tab);
        self.workspace_tab_ids.insert(id.clone());
        self.observe_terminal_workspace(&id, &view, cx);
        self.select_tab(id, window, cx);
        self.persist_session_tabs(cx);
    }
}
