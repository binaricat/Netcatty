//! Live split-pane workspace runtime coordinating `SplitWorkspaceView`, live `TerminalView`
//! panes, `TerminalSessionManager`, and workspace/global `BroadcastBus` fan-out.
//!
//! Enforces regression guards:
//! - #15 #11 (#4652): closing a pane or workspace cancels all child transport tokens so closed
//!   workspaces never restart sessions.
//! - #15 #12 (#4168): pane magnification toggles explicitly (never via bare `Esc`).

#![allow(dead_code)]

mod restore;
pub use restore::RestoredWorkspace;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, AppContext, Entity};

use netcatty_terminal::{
    BroadcastBus, BroadcastScope, SplitDirection, SplitWorkspaceView, TerminalConfig,
    TerminalTheme, TerminalView, TerminalViewCallbacks, WorkspaceFocusStyle, WorkspaceViewMode,
};

use super::terminal_runtime::{
    TerminalLaunchSpec, TerminalRuntimeCallbacks, TerminalSessionManager,
};

struct ManagedWorkspace {
    explicit_workspace: bool,
    moved_to_popup: bool,
    silent: bool,
    workspace_id: String,
    view: Entity<SplitWorkspaceView>,
    workspace_broadcast: Arc<BroadcastBus>,
}

/// Coordinates per-tab live `SplitWorkspaceView` entities, live `TerminalView` panes,
/// `TerminalSessionManager`, and workspace/global `BroadcastBus` routing.
pub struct LiveWorkspaceController {
    pub sessions: TerminalSessionManager,
    pub(crate) pending_active_tab_save: Option<gpui_kit::Task<()>>,
    workspaces: HashMap<String, ManagedWorkspace>,
    global_broadcast: Arc<BroadcastBus>,
    standalone_compose: Arc<BroadcastBus>,
    view_callbacks: TerminalViewCallbacks,
    runtime_callbacks: TerminalRuntimeCallbacks,
}

impl Default for LiveWorkspaceController {
    fn default() -> Self {
        Self::new(
            TerminalSessionManager::default(),
            TerminalViewCallbacks::default(),
            TerminalRuntimeCallbacks::default(),
        )
    }
}

impl LiveWorkspaceController {
    pub fn new(
        sessions: TerminalSessionManager,
        view_callbacks: TerminalViewCallbacks,
        runtime_callbacks: TerminalRuntimeCallbacks,
    ) -> Self {
        Self {
            sessions,
            pending_active_tab_save: None,
            workspaces: HashMap::new(),
            global_broadcast: BroadcastBus::new(),
            standalone_compose: BroadcastBus::new(),
            view_callbacks,
            runtime_callbacks,
        }
    }

    pub fn global_broadcast(&self) -> Arc<BroadcastBus> {
        Arc::clone(&self.global_broadcast)
    }

    pub fn promote_to_workspace(&mut self, id: &str, cx: &mut App) {
        if let Some(workspace) = self.workspaces.get_mut(id) {
            if !workspace.explicit_workspace {
                workspace.explicit_workspace = true;
                self.refresh_broadcast_members(id, cx);
            }
        }
    }

    pub fn set_moved_to_popup(&mut self, id: &str, moved: bool, cx: &mut App) {
        if let Some(workspace) = self.workspaces.get_mut(id) {
            workspace.moved_to_popup = moved;
            workspace.view.update(cx, |ws, cx| {
                for pane in ws.panes.values() {
                    pane.update(cx, |view, cx| view.set_popup_mode(moved, cx));
                }
            });
            self.refresh_broadcast_members(id, cx);
        }
    }

    pub(crate) fn mark_external_mcp_owned(&self, id: &str, cx: &mut App) {
        if let Some(session) = self.sessions.get_session(id) {
            session.update(cx, |s, _| s.mark_external_mcp_owned(&self.global_broadcast));
        }
    }

    fn refresh_broadcast_members(&self, id: &str, cx: &mut App) {
        if let Some(workspace) = self.workspaces.get(id) {
            let explicit = workspace.explicit_workspace;
            // Silent background sessions stay out of both visible standalone groups,
            // even when an attached terminal popup is closed again.
            let hidden = workspace.moved_to_popup || workspace.silent;
            for sid in workspace.view.read(cx).root.collect_session_ids() {
                if let Some(session) = self.sessions.get_session(&sid) {
                    let isolated = explicit || hidden;
                    let group = if isolated {
                        self.standalone_compose.unregister(&sid);
                        &workspace.workspace_broadcast
                    } else {
                        &self.standalone_compose
                    };
                    let input = if isolated { &workspace.workspace_broadcast } else { &self.global_broadcast };
                    session.update(cx, |s, cx| {
                        s.register_broadcast_peer(&self.global_broadcast);
                        s.attach_broadcast(input.clone());
                        s.set_compose_group(group.clone(), explicit);
                        let owner = explicit.then(|| id.to_owned());
                        self.global_broadcast.set_session_hidden(&sid, hidden);
                        self.global_broadcast.set_session_workspace(&sid, owner.clone());
                        input.set_session_workspace(&sid, owner);
                        cx.notify();
                    });
                }
            }
        }
        if !self.standalone_compose.has_multiple_members() {
            self.global_broadcast.set_scope(BroadcastScope::Off);
            self.standalone_compose.set_compose_target(false);
        }
        self.standalone_compose.notify_members(cx);
    }

    /// Open a brand-new terminal tab backed by a live `SplitWorkspaceView` containing one pane.
    #[allow(clippy::too_many_arguments)]
    pub fn open_workspace_session(
        &mut self,
        workspace_id: impl Into<String>,
        session_id: impl Into<String>,
        label: impl Into<String>,
        address: impl Into<String>,
        spec: TerminalLaunchSpec,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        cx: &mut App,
    ) -> Entity<SplitWorkspaceView> {
        self.open_workspace_session_with_visibility(
            workspace_id, session_id, label, address, spec, theme, config, false, cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_workspace_session_with_visibility(
        &mut self,
        workspace_id: impl Into<String>,
        session_id: impl Into<String>,
        label: impl Into<String>,
        address: impl Into<String>,
        spec: TerminalLaunchSpec,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        silent: bool,
        cx: &mut App,
    ) -> Entity<SplitWorkspaceView> {
        let workspace_id = workspace_id.into();
        let session_id = session_id.into();
        let ws_bus = BroadcastBus::new();

        let session_entity = self.sessions.spawn_session(
            session_id.clone(),
            label,
            address,
            spec,
            theme,
            config,
            self.runtime_callbacks.clone(),
            cx,
        );

        let callbacks = self.view_callbacks.clone();
        let terminal_view = cx.new(|cx| TerminalView::new(session_entity, callbacks, cx));

        let ws_id_clone = workspace_id.clone();
        let ws_view =
            cx.new(|cx| {
                cx.observe_global::<WorkspaceFocusStyle>(|_,cx| cx.notify()).detach();
                SplitWorkspaceView::new(ws_id_clone, session_id, terminal_view)
            });

        self.workspaces.insert(
            workspace_id.clone(),
            ManagedWorkspace {
                explicit_workspace: false,
                moved_to_popup: false,
                silent,
                workspace_id: workspace_id.clone(),
                view: ws_view.clone(),
                workspace_broadcast: ws_bus,
            },
        );
        self.refresh_broadcast_members(&workspace_id, cx);
        ws_view
    }

    pub fn spawn_tmux_popup(&mut self, source: &str, id: &str, title:&str, command: String, cx: &mut App)
        -> Result<Entity<TerminalView>, String> {
        let source_terminal = self.sessions.get_session(source).ok_or("Parent terminal closed")?;
        let parent=source_terminal.read(cx);
        let address=parent.address.clone();
        let theme=parent.theme.clone();
        let config=parent.config.clone();
        let mut spec=self.sessions.session_launch_spec(source).cloned().ok_or("Parent connection unavailable")?;
        spec=match spec {
            TerminalLaunchSpec::Mosh(cfg)=>TerminalLaunchSpec::Ssh(*cfg.ssh.ok_or("Missing SSH connection settings")?),
            TerminalLaunchSpec::EternalTerminal(cfg)=>TerminalLaunchSpec::Ssh(*cfg.ssh.ok_or("Missing SSH connection settings")?),
            other=>other,
        };
        match &mut spec {
            TerminalLaunchSpec::Local(config)=>config.startup_command=Some(command),
            TerminalLaunchSpec::Ssh(config) => {
                config.startup_command = Some(command);
                config.startup_command_is_session_override = true;
            }
            _=>return Err("This terminal cannot open a separate tmux connection".into()),
        }
        let reuse = self.sessions.reusable_shell_connection(source, &spec);
        let session=self.sessions.spawn_session_reusing(id.to_owned(),title.to_owned(),address,spec,Some(theme),config,
            self.runtime_callbacks.clone(),reuse,cx);
        Ok(cx.new(|cx| {
            let mut view = TerminalView::new(session, self.view_callbacks.clone(), cx);
            view.standalone_popup = true;
            view
        }))
    }

    /// Split the focused pane of `workspace_id` in `direction`, spawning a live transport pane.
    #[allow(clippy::too_many_arguments)]
    pub fn split_focused_pane(
        &mut self,
        workspace_id: &str,
        new_session_id: impl Into<String>,
        label: impl Into<String>,
        address: impl Into<String>,
        spec: TerminalLaunchSpec,
        direction: SplitDirection,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        cx: &mut App,
    ) -> Option<String> {
        self.add_live_pane(workspace_id, new_session_id.into(), label, address, spec,
            Some(direction), theme, config, cx)
    }

    /// Open a fresh connection as the last root pane, independently of the focused host.
    #[allow(clippy::too_many_arguments)]
    pub fn append_root_pane(
        &mut self,
        workspace_id: &str,
        new_session_id: String,
        label: String,
        address: String,
        spec: TerminalLaunchSpec,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        cx: &mut App,
    ) -> Option<String> {
        self.add_live_pane(workspace_id, new_session_id, label, address, spec, None,
            theme, config, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_live_pane(
        &mut self,
        workspace_id: &str,
        new_session_id: String,
        label: impl Into<String>,
        address: impl Into<String>,
        spec: TerminalLaunchSpec,
        split_direction: Option<SplitDirection>,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        cx: &mut App,
    ) -> Option<String> {
        let workspace = self.workspaces.get(workspace_id)?;
        if self.sessions.get_session(&new_session_id).is_some() {
            return None;
        }
        // A newly created pane has not been selected as a broadcast recipient.
        workspace.workspace_broadcast.set_scope(BroadcastScope::Off);
        workspace.workspace_broadcast.set_compose_target(false);
        let ws_view = workspace.view.clone();
        let reuse = split_direction.and_then(|_| {
            self.sessions.reusable_shell_connection(&ws_view.read(cx).focused_session_id, &spec)
        });
        let session_entity = self.sessions.spawn_session_reusing(
            new_session_id.clone(),
            label,
            address,
            spec,
            theme,
            config,
            self.runtime_callbacks.clone(),
            reuse,
            cx,
        );

        let callbacks = self.view_callbacks.clone();
        let terminal_view = cx.new(|cx| TerminalView::new(session_entity, callbacks, cx));

        let sid_ret = new_session_id.clone();
        ws_view.update(cx, |ws, cx| {
            if let Some(direction) = split_direction {
                ws.split_focused(new_session_id, terminal_view, direction, cx);
            } else {
                ws.append_root_pane(new_session_id, terminal_view, cx);
            }
        });
        self.workspaces.get_mut(workspace_id)?.explicit_workspace = true;
        self.refresh_broadcast_members(workspace_id, cx);
        Some(sid_ret)
    }

    /// Close one pane inside `workspace_id`. Returns `false` if that was the last pane
    /// so the shell can preserve an explicit workspace or close a standalone tab.
    pub fn close_pane(&mut self, workspace_id: &str, session_id: &str, cx: &mut App) -> bool {
        self.standalone_compose.unregister(session_id);
        self.global_broadcast.unregister(session_id);
        if let Some(ws) = self.workspaces.get(workspace_id) {
            ws.workspace_broadcast.unregister(session_id);
            if !ws.workspace_broadcast.has_multiple_members() {
                ws.workspace_broadcast.set_scope(BroadcastScope::Off);
                ws.workspace_broadcast.set_compose_target(false);
            }
            let remaining = ws
                .view
                .update(cx, |view, cx| view.close_pane(session_id, cx));
            self.sessions.close_session(session_id);
            self.refresh_broadcast_members(workspace_id, cx);
            return remaining;
        }
        self.sessions.close_session(session_id);
        false
    }

    /// Close an entire workspace tab and cancel every child session transport (#4652).
    pub fn close_workspace(&mut self, workspace_id: &str, cx: &mut App) {
        let Some(ws) = self.workspaces.remove(workspace_id) else {
            return;
        };
        let session_ids = ws.view.read(cx).root.collect_session_ids();
        ws.view.update(cx, |view, cx| view.close_all(cx));
        for sid in session_ids {
            ws.workspace_broadcast.unregister(&sid);
            self.standalone_compose.unregister(&sid);
            self.global_broadcast.unregister(&sid);
            self.sessions.close_session(&sid);
        }
        self.refresh_broadcast_members(workspace_id, cx);
        crate::schedule_allocator_trim(cx);
    }

    /// Lookup a live workspace view by tab/workspace ID.
    /// Every live workspace id, ordered for stable listings.
    pub fn workspace_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.workspaces.keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn get_workspace(&self, workspace_id: &str) -> Option<Entity<SplitWorkspaceView>> {
        self.workspaces.get(workspace_id).map(|w| w.view.clone())
    }

    pub fn pane_count(&self, workspace_id: &str, cx: &App) -> usize {
        self.workspaces
            .get(workspace_id)
            .map(|w| w.view.read(cx).root.pane_count())
            .unwrap_or(1)
    }

    /// True when the tab's workspace was created explicitly (split / drag into a workspace)
    /// rather than being the implicit single-session workspace of a plain terminal tab.
    pub fn is_explicit_workspace(&self, workspace_id: &str) -> bool {
        self.workspaces
            .get(workspace_id)
            .is_some_and(|w| w.explicit_workspace)
    }

    /// Ordered `(session_id, label)` list for each pane inside `workspace_id`.
    pub fn workspace_sessions_summary(
        &self,
        workspace_id: &str,
        cx: &App,
    ) -> Vec<(String, String)> {
        let Some(ws) = self.workspaces.get(workspace_id) else {
            return Vec::new();
        };
        let ids = ws.view.read(cx).root.collect_session_ids();
        ids.into_iter()
            .map(|sid| {
                let label = self
                    .sessions
                    .get_session(&sid)
                    .map(|s| s.read(cx).label.clone())
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| sid.clone());
                (sid, label)
            })
            .collect()
    }

    /// True if any pane in `workspace_id` currently has live agent/terminal activity.
    pub fn has_any_activity(&self, workspace_id: &str, cx: &App) -> bool {
        let Some(ws) = self.workspaces.get(workspace_id) else {
            return false;
        };
        let ids = ws.view.read(cx).root.collect_session_ids();
        ids.into_iter().any(|sid| {
            self.sessions
                .get_session(&sid)
                .is_some_and(|s| s.read(cx).agent_icon(cx).is_some())
        })
    }

    /// Detach a single live pane from `workspace_id` into a new standalone workspace `new_workspace_id`
    /// WITHOUT closing its underlying transport. Returns `Some(remaining_in_old)` when detached.
    pub fn detach_pane(
        &mut self,
        workspace_id: &str,
        session_id: &str,
        new_workspace_id: String,
        cx: &mut App,
    ) -> Option<bool> {
        let old_ws_bus = self.workspaces.get(workspace_id)?.workspace_broadcast.clone();
        let old_view = self.workspaces.get(workspace_id)?.view.clone();

        let (detached_view, remaining) = old_view.update(cx, |view, cx| {
            let pane = view.take_pane(session_id, cx)?;
            Some((pane, view.root.pane_count() > 0))
        })?;

        old_ws_bus.unregister(session_id);
        if !old_ws_bus.has_multiple_members() {
            old_ws_bus.set_scope(BroadcastScope::Off);
            old_ws_bus.set_compose_target(false);
        }
        let new_bus = BroadcastBus::new();
        let ws_id_clone = new_workspace_id.clone();
        let sid_owned = session_id.to_owned();
        let new_view = cx.new(|cx| {
            cx.observe_global::<WorkspaceFocusStyle>(|_, cx| cx.notify()).detach();
            SplitWorkspaceView::new(ws_id_clone, sid_owned, detached_view)
        });
        self.workspaces.insert(
            new_workspace_id.clone(),
            ManagedWorkspace {
                explicit_workspace: false,
                moved_to_popup: false,
                silent: false,
                workspace_id: new_workspace_id.clone(),
                view: new_view,
                workspace_broadcast: new_bus,
            },
        );
        self.refresh_broadcast_members(workspace_id, cx);
        self.refresh_broadcast_members(&new_workspace_id, cx);
        Some(remaining)
    }

    /// Move one live pane from `source_workspace_id` into `target_workspace_id` at the drop
    /// hint the target already holds (set through `update_external_drag_hint`). The source
    /// workspace is dropped when it loses its last pane. Returns `Some(source_left_empty)`.
    pub fn move_pane_to_workspace(
        &mut self,
        source_workspace_id: &str,
        session_id: &str,
        target_workspace_id: &str,
        cx: &mut App,
    ) -> Option<bool> {
        if source_workspace_id == target_workspace_id {
            return None;
        }
        let src_view = self.workspaces.get(source_workspace_id)?.view.clone();
        let src_bus = self.workspaces.get(source_workspace_id)?.workspace_broadcast.clone();
        let dst_view = self.workspaces.get(target_workspace_id)?.view.clone();
        if dst_view.read(cx).drop_hint.is_none() {
            return None;
        }
        let pane = src_view.update(cx, |view, cx| view.take_pane(session_id, cx))?;
        src_bus.unregister(session_id);
        let inserted = dst_view.update(cx, |view, cx| {
            view.commit_external_drop(session_id.to_owned(), pane, cx)
        });
        if !inserted {
            return None;
        }
        if let Some(target) = self.workspaces.get_mut(target_workspace_id) {
            target.explicit_workspace = true;
            target.workspace_broadcast.set_scope(BroadcastScope::Off);
            target.workspace_broadcast.set_compose_target(false);
        }
        let source_left_empty = src_view.read(cx).root.pane_count() == 0;
        if source_left_empty {
            self.workspaces.remove(source_workspace_id);
        } else {
            if !src_bus.has_multiple_members() {
                src_bus.set_scope(BroadcastScope::Off);
                src_bus.set_compose_target(false);
            }
            self.refresh_broadcast_members(source_workspace_id, cx);
        }
        self.refresh_broadcast_members(target_workspace_id, cx);
        Some(source_left_empty)
    }

    pub fn workspace_for_session(&self, session_id: &str, cx: &App) -> Option<&str> {
        self.workspaces.iter().find_map(|(id, workspace)| {
            workspace.view.read(cx).has_session(session_id).then_some(id.as_str())
        })
    }

    pub fn focused_session_id(&self, workspace_id: &str, cx: &App) -> Option<String> {
        let ws = self.workspaces.get(workspace_id)?;
        let view = ws.view.read(cx);
        view.has_session(&view.focused_session_id).then(|| view.focused_session_id.clone())
    }

    pub fn toggle_magnify(&self, workspace_id: &str, cx: &mut App) {
        if let Some(ws) = self.workspaces.get(workspace_id) {
            ws.view
                .update(cx, |view, cx| view.toggle_magnify_focused(cx));
        }
    }

    pub fn toggle_view_mode(&self, workspace_id: &str, cx: &mut App) {
        if let Some(ws) = self.workspaces.get(workspace_id) {
            ws.view.update(cx, |view, cx| view.toggle_view_mode(cx));
        }
    }

    pub fn set_view_mode(&self, workspace_id: &str, mode: WorkspaceViewMode, cx: &mut App) {
        if let Some(ws) = self.workspaces.get(workspace_id) {
            ws.view.update(cx, |view, cx| {
                view.view_mode = mode;
                cx.notify();
            });
        }
    }

    /// Switch broadcast scope for a workspace (or globally across all tabs).
    pub fn set_broadcast_scope(&self, workspace_id: &str, scope: BroadcastScope, cx: &mut App) {
        let Some(workspace) = self.workspaces.get(workspace_id) else { return };
        let (input, compose, enabled) = if workspace.explicit_workspace {
            (&workspace.workspace_broadcast, &workspace.workspace_broadcast, BroadcastScope::Workspace)
        } else {
            (&self.global_broadcast, &self.standalone_compose, BroadcastScope::Global)
        };
        if workspace.moved_to_popup || workspace.silent { return; }
        let on = scope != BroadcastScope::Off
            && (workspace.explicit_workspace || compose.has_multiple_members());
        input.set_scope(if on { enabled } else { BroadcastScope::Off });
        compose.set_compose_target(on);
        compose.notify_members(cx);
    }

    pub fn toggle_broadcast(&self, workspace_id: &str, cx: &mut App) -> bool {
        let Some(workspace) = self.workspaces.get(workspace_id) else {
            return false;
        };
        if workspace.moved_to_popup || workspace.silent {
            return false;
        }
        let (input, compose, enabled) = if workspace.explicit_workspace {
            (
                &workspace.workspace_broadcast,
                &workspace.workspace_broadcast,
                BroadcastScope::Workspace,
            )
        } else {
            if !self.standalone_compose.has_multiple_members() {
                return false;
            }
            (
                &self.global_broadcast,
                &self.standalone_compose,
                BroadcastScope::Global,
            )
        };
        let next = if input.scope() == BroadcastScope::Off {
            enabled
        } else {
            BroadcastScope::Off
        };
        let on = next != BroadcastScope::Off
            && (workspace.explicit_workspace || compose.has_multiple_members());
        input.set_scope(if on { enabled } else { BroadcastScope::Off });
        compose.set_compose_target(on);
        compose.notify_members(cx);
        true
    }

    /// Reconnect the currently focused pane in `workspace_id`.
    pub fn reconnect_focused(&mut self, workspace_id: &str, cx: &mut App) -> bool {
        let Some(sid) = self.focused_session_id(workspace_id, cx) else {
            return false;
        };
        self.sessions.reconnect_session(&sid, cx)
    }

    /// Read screen text of the focused pane in `workspace_id` for AI/MCP `read_context`.
    pub fn screen_snapshot_for_workspace(
        &self,
        workspace_id: &str,
        max_rows: usize,
        cx: &App,
    ) -> Option<String> {
        let sid = self.focused_session_id(workspace_id, cx)?;
        self.sessions.screen_snapshot_text(&sid, max_rows, cx)
    }

    /// Close all workspaces and tear down all child sessions cleanly.
    pub fn close_all(&mut self, cx: &mut App) {
        let ids: Vec<String> = self.workspaces.keys().cloned().collect();
        for id in ids {
            self.close_workspace(&id, cx);
        }
        self.sessions.close_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use netcatty_terminal::{RecordingByteSink, SplitWorkspaceNode};

    #[test]
    fn workspace_broadcast_unregister_on_close_stops_fanout() {
        let bus = BroadcastBus::new();
        let s1 = RecordingByteSink::new();
        let s2 = RecordingByteSink::new();
        bus.register("s1", s1.clone());
        bus.register("s2", s2.clone());
        bus.set_scope(BroadcastScope::Workspace);

        assert_eq!(bus.fan_out_bytes("s1", &Bytes::from_static(b"ls\r")), 1);
        assert_eq!(s2.written_utf8(), "ls\r");

        // Closing s2 removes it from broadcast fanout cleanly (#4652).
        bus.unregister("s2");
        assert_eq!(bus.fan_out_bytes("s1", &Bytes::from_static(b"pwd\r")), 0);
        assert_eq!(s2.written_utf8(), "ls\r");
    }

    #[test]
    fn split_tree_remove_all_panes_collapses_cleanly() {
        let mut root = SplitWorkspaceNode::pane("p1");
        assert!(root.split_session("p1", "p2", SplitDirection::Horizontal, false));
        assert!(root.split_session("p2", "p3", SplitDirection::Vertical, false));
        let root = root.remove_session("p2").unwrap();
        assert_eq!(root.collect_session_ids(), vec!["p1", "p3"]);
        let root = root.remove_session("p1").unwrap();
        assert_eq!(root.collect_session_ids(), vec!["p3"]);
        assert!(root.remove_session("p3").is_none());
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod broadcast_tests;
