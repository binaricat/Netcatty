//! Desktop surfaces share the workspace tree, but never the PTY manager,
//! keyboard broadcast bus, terminal input handler or shell startup path.
use super::*;
use crate::chrome::remote_desktop_pane::render_remote_desktop_pane;
use crate::runtime::workspace_runtime::RestoredWorkspace;
use netcatty_domain::models::settings::{SessionNetworkTarget, SessionRestoreTab};
use netcatty_terminal::{TerminalSessionEntity, TerminalView};

struct DesktopSurface {
    owner: WeakEntity<NetcattyShell>,
    tab: WorkTabItem,
    width: f32,
}

impl Render for DesktopSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let shell = owner.read(cx);
        let snapshot = shell.rdp_vnc_controller.snapshot(&self.tab.id);
        let host = shell.desktop_hosts(&self.tab).map(|h| h.0);
        let base = shell.appearance.read(cx).tokens();
        // The workspace inherits the active terminal palette, including dialogs.
        // Keep the application security palette when a plugin theme is active.
        let tokens = if base.plugin_security_contrast().is_some() {
            base
        } else {
            shell
                .chrome_palette_cache
                .as_ref()
                .map_or(base, |(_, tokens)| *tokens)
        };
        let width = if self.width > 0. {
            self.width
        } else {
            f32::from(window.viewport_size().width)
        };
        let id = self.tab.id.clone();
        let weak = cx.weak_entity();
        let pane = render_remote_desktop_pane(
            shell.input_owner,
            &tokens,
            &self.tab,
            host.as_ref(),
            width,
            snapshot.as_ref(),
            crate::chrome::remote_desktop_pane::DesktopPaneHost::Main {
                focus_auth: shell.desktop_is_focused(&self.tab.id, cx),
            },
            |surface: &mut DesktopSurface, action, _, cx| {
                let tab = &surface.tab;
                let _ = surface.owner.update(cx, |shell, cx| {
                    if shell.app_locked
                        || shell
                            .workspace_controller
                            .workspace_for_session(&tab.id, cx)
                            != Some(shell.active_tab_id.as_str())
                    {
                        return;
                    }
                    if !shell.desktop_is_focused(&tab.id, cx)
                        && matches!(
                            action,
                            RemoteDesktopAction::KeyPress { pressed: true, .. }
                                | RemoteDesktopAction::LockKeys { .. }
                                | RemoteDesktopAction::SyncClipboardOnFocus
                                | RemoteDesktopAction::SendCtrlAltDel
                                | RemoteDesktopAction::SyncClipboard
                        )
                    {
                        return;
                    }
                    shell.handle_desktop_tab_action(tab, action, cx);
                });
            },
            cx,
        );
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .debug_selector(move || format!("workspace-desktop-{id}"))
            .child(pane)
            .child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, _, _, cx| {
                        let width = f32::from(bounds.size.width);
                        let _ = weak.update(cx, |surface, cx| {
                            if (surface.width - width).abs() > 0.5 {
                                surface.width = width;
                                cx.notify();
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

impl NetcattyShell {
    pub(super) fn desktop_workspace_record(
        entry: &HostEntry,
        host: &netcatty_domain::models::Host,
    ) -> SessionRestoreTab {
        let endpoint = remote_desktop_launch::endpoint(
            WorkTabKind::from_protocol(entry.protocol),
            entry,
            Some(host),
            &[],
            |_| None,
            || None,
        );
        SessionRestoreTab {
            tab_id: uuid::Uuid::new_v4().to_string(),
            title: entry.label.clone(),
            host_id: Some(entry.id.clone()),
            address: Some(entry.hostname.clone()),
            distro: Some(entry.distro.clone()),
            protocol: entry.protocol.as_str().into(),
            network_target: Some(SessionNetworkTarget {
                hostname: entry.hostname.clone(),
                username: endpoint.username,
                port: Some(endpoint.port),
            }),
            selected_port: Some(endpoint.port),
            desktop_companion: None,
            ephemeral_host: false,
            require_fresh_connection: false,
            last_cwd: None,
            local: Default::default(),
            ssh_transport: None,
            serial_config: None,
        }
    }

    pub(super) fn workspace_desktop_view(
        &self,
        pane: &SessionRestoreTab,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        let kind = match pane.protocol.as_str() {
            "vnc" => WorkTabKind::Vnc,
            "rdp" => WorkTabKind::Rdp,
            _ => return None,
        };
        let tab = WorkTabItem {
            id: pane.tab_id.clone(),
            title: pane.title.clone(),
            address: pane.address.clone(),
            host_id: pane.host_id.clone(),
            distro: pane.distro.clone(),
            kind,
            status: SessionStatus::Disconnected,
        };
        let owner = cx.entity();
        let surface = cx.new(|cx| {
            cx.observe(&owner, |_, _, cx| cx.notify()).detach();
            DesktopSurface {
                owner: owner.downgrade(),
                tab,
                width: 0.,
            }
        });
        // The workspace sidebar reads its label, status and focus from this
        // entity. Both sender queues are closed. Only the canvas can send input.
        let metadata = cx.new(|cx| {
            let mut s = TerminalSessionEntity::new(
                pane.tab_id.clone(),
                pane.title.clone(),
                pane.address.clone().unwrap_or_default(),
                pane.protocol.clone(),
                netcatty_terminal::backend::ChannelTerminalSink::pair(1).0,
                None,
                None,
                Default::default(),
                cx,
            );
            s.host_id = pane.host_id.clone();
            s.ephemeral_host = pane.ephemeral_host;
            s.distro = pane.distro.clone();
            s.custom_name = name;
            s.network_target = pane.network_target.clone();
            s.set_status(netcatty_terminal::SessionStatus::Disconnected, cx);
            s
        });
        Some(cx.new(|cx| {
            let mut view = TerminalView::new(metadata, Default::default(), cx);
            view.embedded = Some((surface.into(), Box::new(pane.clone())));
            view
        }))
    }

    pub(super) fn workspace_desktop_views(
        &self,
        layout: &RestoredWorkspace,
        cx: &mut Context<Self>,
    ) -> HashMap<String, Entity<TerminalView>> {
        layout
            .root
            .collect_session_ids()
            .into_iter()
            .filter_map(|id| {
                let pane = layout.panes.get(&id)?;
                if pane.tab_id != id
                    || self.desktop_targets.contains_key(&id)
                    || self.tabs.iter().any(|t| t.id == id)
                    || self
                        .workspace_controller
                        .workspace_for_session(&id, cx)
                        .is_some()
                {
                    return None;
                }
                let view =
                    self.workspace_desktop_view(pane, layout.session_names.get(&id).cloned(), cx)?;
                Some((id, view))
            })
            .collect()
    }

    pub(super) fn connect_workspace_desktop(
        &mut self,
        pane: &SessionRestoreTab,
        cx: &mut Context<Self>,
    ) {
        let kind = match pane.protocol.as_str() {
            "vnc" => WorkTabKind::Vnc,
            "rdp" => WorkTabKind::Rdp,
            _ => return,
        };
        if !pane.ephemeral_host {
            if let Some(target) = remote_desktop_launch::DesktopSessionTarget::restore_clone(pane) {
                self.desktop_targets.insert(pane.tab_id.clone(), target);
            }
        }
        let tab = WorkTabItem {
            id: pane.tab_id.clone(),
            title: pane.title.clone(),
            address: pane.address.clone(),
            host_id: pane.host_id.clone(),
            distro: pane.distro.clone(),
            kind,
            status: SessionStatus::Disconnected,
        };
        self.ensure_live_session_for_tab(&tab, cx);
        self.bind_workspace_canvas_focus(&tab.id, cx);
    }

    pub(super) fn bind_workspace_canvas_focus(&self, id: &str, cx: &mut App) {
        let Some(focus) = crate::chrome::remote_desktop_pane::desktop_canvas_focus(id, cx) else {
            return;
        };
        if let Some(view) = self
            .workspace_controller
            .workspace_for_session(id, cx)
            .and_then(|ws| self.workspace_controller.get_workspace(ws))
            .and_then(|ws| ws.read(cx).panes.get(id).cloned())
        {
            view.update(cx, |view, _| view.focus_handle = focus);
        }
    }

    pub(super) fn workspace_desktop_tab(&self, id: &str, cx: &App) -> Option<WorkTabItem> {
        let ws = self
            .workspace_controller
            .get_workspace(self.workspace_controller.workspace_for_session(id, cx)?)?;
        let view = ws.read(cx).panes.get(id)?.read(cx);
        let (_, pane) = view.embedded.as_ref()?;
        let kind = match pane.protocol.as_str() {
            "rdp" => WorkTabKind::Rdp,
            "vnc" => WorkTabKind::Vnc,
            _ => return None,
        };
        let session = view.session.read(cx);
        Some(WorkTabItem {
            id: id.to_owned(),
            title: session
                .custom_name
                .clone()
                .unwrap_or_else(|| pane.title.clone()),
            host_id: pane.host_id.clone(),
            address: pane.address.clone(),
            distro: pane.distro.clone(),
            kind,
            status: self
                .rdp_vnc_controller
                .snapshot(id)
                .map(|s| s.status)
                .unwrap_or(SessionStatus::Disconnected),
        })
    }

    pub(super) fn release_workspace_desktop(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.tabs.iter().any(|t| t.id == id) || self.desktop_targets.remove(id).is_none() {
            return;
        }
        if self.desktop_log_ids.contains_key(id) {
            self.close_desktop_log(id);
        }
        self.transient_hosts.remove(id);
        self.selected_protocol_ports.remove(id);
        self.release_desktop_session(id, cx);
    }

    pub(super) fn desktop_is_focused(&self, id: &str, cx: &App) -> bool {
        self.active_tab_id == id
            || self
                .workspace_controller
                .focused_session_id(&self.active_tab_id, cx)
                .as_deref()
                == Some(id)
    }

    pub(super) fn update_workspace_desktop_status(
        &self,
        id: &str,
        status: SessionStatus,
        cx: &mut App,
    ) {
        let Some(workspace) = self
            .workspace_controller
            .workspace_for_session(id, cx)
            .and_then(|ws| self.workspace_controller.get_workspace(ws))
        else {
            return;
        };
        if let Some(session) = workspace.read(cx).session(id, cx) {
            use netcatty_terminal::SessionStatus as State;
            let state = match status {
                SessionStatus::Connected => State::Connected,
                SessionStatus::Connecting => State::Connecting,
                SessionStatus::Disconnected => State::Disconnected,
            };
            if session.read(cx).status != state {
                session.update(cx, |s, cx| s.set_status(state, cx));
                workspace.update(cx, |_, cx| cx.notify());
            }
        }
    }
}

#[cfg(all(test, feature = "ui-tests", unix))]
#[path = "workspace_desktop_tests.rs"]
mod tests;

impl NetcattyShell {
    pub(super) fn sync_desktop_visibility(&self, all: bool, cx: &App) {
        if !all && self.desktop_targets.is_empty() {
            return;
        }
        self.rdp_vnc_controller.sync_visible_desktops(
            |sid| {
                if let Some(id) = self.workspace_controller.workspace_for_session(sid, cx) {
                    if id != self.active_tab_id {
                        return Some(false);
                    }
                    let ws = self.workspace_controller.get_workspace(id)?;
                    let ws = ws.read(cx);
                    if let Some(mag) = &ws.magnified_session_id {
                        return Some(mag == sid);
                    }
                    return Some(
                        ws.view_mode == netcatty_terminal::WorkspaceViewMode::Split
                            || ws.focused_session_id == sid,
                    );
                }
                all.then_some(self.active_tab_id == sid)
            },
            &TokioRuntime::handle(cx),
        );
    }

    pub(super) fn move_desktop_into_workspace(
        &mut self,
        id: &str,
        target: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.app_locked
            || self
                .workspace_controller
                .workspace_for_session(id, cx)
                .is_some()
        {
            return false;
        }
        let Some(workspace) = self.workspace_controller.get_workspace(target) else {
            return false;
        };
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return false;
        };
        let Some(record) = self.live_desktop_record(id) else {
            return false;
        };
        let tab = &self.tabs[index];
        let status = tab.status;
        let Some(view) = self.workspace_desktop_view(&record, None, cx) else {
            return false;
        };
        if !workspace.update(cx, |ws, cx| ws.commit_external_drop(id.into(), view, cx)) {
            return false;
        }
        self.workspace_controller.promote_to_workspace(target, cx);
        self.bind_workspace_canvas_focus(id, cx);
        self.update_workspace_desktop_status(id, status, cx);
        // Keep the controller and desktop log alive. This is a move, not a close.
        self.tabs.remove(index);
        true
    }

    fn live_desktop_record(&self, id: &str) -> Option<SessionRestoreTab> {
        let tab = self.tabs.iter().find(|t| t.id == id)?;
        let Some(protocol) = tab.kind.remote_desktop_protocol() else {
            return None;
        };
        // Keep any temporary launch and port override keyed by the live session.
        // Only a saved host may survive a restart, even if the tab is later detached.
        let ephemeral_host = tab.host_id.is_none();
        if ephemeral_host {
            if !self.transient_hosts.contains_key(id) {
                return None;
            }
        } else if !self.vault_runtime.as_ref().is_some_and(|vault| {
            tab.host_id
                .as_deref()
                .and_then(|host| vault.find_domain_host(host))
                .is_some()
        }) {
            return None;
        }
        let Some(source) = self.desktop_targets.get(id).map(|t| t.workspace_source()) else {
            return None;
        };
        Some(SessionRestoreTab {
            tab_id: id.to_owned(),
            title: tab.title.clone(),
            address: tab.address.clone(),
            distro: tab.distro.clone(),
            host_id: tab.host_id.clone(),
            protocol: protocol.as_str().to_owned(),
            selected_port: source.target.port,
            network_target: Some(source.target),
            desktop_companion: source.companion,
            require_fresh_connection: source.require_fresh_connection,
            ephemeral_host,
            ssh_transport: None,
            serial_config: None,
            last_cwd: None,
            local: Default::default(),
        })
    }

    /// Stage a new workspace without replacing the standalone tab until both
    /// panes have joined. No transport is started or stopped during the move.
    pub(super) fn stage_desktop_drop(
        &mut self,
        hint: netcatty_terminal::SplitDropHint,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let id = hint.target_session_id.clone();
        let record = self.live_desktop_record(&id)?;
        let surface = self.workspace_desktop_view(&record, None, cx)?;
        let mut layout = RestoredWorkspace::from_single_tab(&record);
        layout.root = netcatty_terminal::SplitWorkspaceNode::pane(id.clone());
        layout.focused_session_id = id.clone();
        layout.panes = [(id.clone(), record)].into();
        layout.explicit_workspace = true;
        layout.generated_title = true;
        let target = format!("ws-{}", uuid::Uuid::new_v4());
        let ws = self.workspace_controller.open_mixed_layout(
            &target,
            &layout,
            Default::default(),
            None,
            self.current_terminal_theme(cx),
            [(id, surface)].into(),
            cx,
        )?;
        ws.update(cx, |view, _| view.drop_hint = Some(hint));
        Some(target)
    }

    pub(super) fn finish_desktop_drop(&mut self, target: &str, cx: &mut Context<Self>) {
        let old = self.active_tab_id.clone();
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == old)
            .expect("active desktop");
        let status = tab.status;
        tab.id = target.to_owned();
        tab.kind = WorkTabKind::Ssh;
        tab.title = "Workspace".into();
        tab.address = None;
        tab.host_id = None;
        tab.distro = None;
        for id in &mut self.tab_order {
            if *id == old {
                *id = target.to_owned();
            }
        }
        self.bind_workspace_canvas_focus(&old, cx);
        self.update_workspace_desktop_status(&old, status, cx);
        let ws = self
            .workspace_controller
            .get_workspace(target)
            .expect("staged desktop");
        self.observe_terminal_workspace(target, &ws, cx);
        self.set_active_tab_id(target.to_owned());
    }
}
