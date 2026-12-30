//! Host-side live terminal selection target tracking & bounded lifecycle event publisher.
//!
//! - Keeps `TerminalSelectionAuthority` synchronized with the main window's active live terminal.
//! - Emits bounded `api.terminals.onDidChange` lifecycle snapshots with zero raw command text/output.

use super::*;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::plugin_host::{
    ActiveTerminalTarget, CapturedTerminalTarget, TerminalSelectionAuthority,
};
use std::collections::HashMap;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::shell::plugin_requests) struct TerminalLifecycleSnapshot {
    pub(super) host_id: Option<String>,
    pub(super) workspace_id: Option<String>,
    pub(super) protocol: String,
    pub(super) status: &'static str,
    pub(super) cwd: Option<String>,
    pub(super) title: Option<String>,
    pub(super) cols: usize,
    pub(super) rows: usize,
    pub(super) alternate_screen: bool,
    pub(super) exit_code: Option<i32>,
    pub(super) connection_attempt: u64,
}

impl TerminalLifecycleSnapshot {
    fn to_session_json(&self, session_id: &str) -> Json {
        let mut session = json!({
            "sessionId": bounded_text(session_id, 256),
            "protocol": bounded_text(&self.protocol, 64),
            "status": self.status,
            "cols": self.cols.clamp(1, 16_384),
            "rows": self.rows.clamp(1, 16_384),
            "alternateScreen": self.alternate_screen,
        });
        if let Some(host_id) = self.host_id.as_deref().filter(|s| !s.is_empty()) {
            session["hostId"] = json!(bounded_text(host_id, 512));
        }
        if let Some(ws_id) = self.workspace_id.as_deref().filter(|s| !s.is_empty()) {
            session["workspaceId"] = json!(bounded_text(ws_id, 512));
        }
        if let Some(cwd) = self.cwd.as_deref().filter(|s| !s.is_empty()) {
            session["cwd"] = json!(bounded_text(cwd, 4096));
        }
        if let Some(title) = self.title.as_deref().filter(|s| !s.is_empty()) {
            session["title"] = json!(bounded_text(title, 1024));
        }
        session
    }
}

impl NetcattyShell {
    /// Resolve the active main-window live terminal session, if any.
    pub(in crate::shell::plugin_requests) fn active_live_terminal_session(
        &self,
        cx: &App,
    ) -> Option<(String, Entity<netcatty_terminal::TerminalSessionEntity>)> {
        if self.app_locked || self.window_role != ShellWindowRole::Primary {
            return None;
        }
        let active = self.active_tab_id.as_str();
        if active == VAULT_TAB_ID
            || active == SFTP_TAB_ID
            || active.starts_with(EDITOR_TAB_ID_PREFIX)
            || active.starts_with("plugin-view:")
        {
            return None;
        }
        let session_id = if let Some(workspace) = self.workspace_controller.get_workspace(active) {
            let sid = workspace.read(cx).focused_session_id.clone();
            if sid.is_empty() {
                None
            } else {
                Some(sid)
            }
        } else if self
            .workspace_controller
            .sessions
            .get_session(active)
            .is_some()
        {
            Some(active.to_owned())
        } else {
            let prefixed = format!("sess-{active}");
            self.workspace_controller
                .sessions
                .get_session(&prefixed)
                .map(|_| prefixed)
        }?;
        let entity = self
            .workspace_controller
            .sessions
            .get_session(&session_id)?;
        Some((session_id, entity))
    }

    /// Synchronize `TerminalSelectionAuthority` with the main window's active live terminal.
    /// Any tab switch, split focus change, reconnect, or lock invalidates handles immediately.
    pub(in crate::shell::plugin_requests) fn sync_plugin_terminal_target(&self, cx: &App) {
        let Some(controller) = views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            return;
        };
        let authority = controller.plugin_host_service().terminal_selection();
        let next = self.active_live_terminal_session(cx).map(|(session_id, entity)| {
            let session = entity.read(cx);
            let label = if !session.label.is_empty() {
                session.label.clone()
            } else if let Some(title) = session.title.as_deref().filter(|t| !t.is_empty()) {
                title.to_owned()
            } else {
                session_id.clone()
            };
            // Combine entity identity with connection_attempt so reconnects bump generation.
            let generation = entity
                .entity_id()
                .as_u64()
                .wrapping_mul(1_000_003)
                .wrapping_add(session.connection_attempt);
            let window_id = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                self.input_owner.hash(&mut hasher);
                hasher.finish()
            };
            ActiveTerminalTarget {
                window_id,
                session_id,
                generation,
                label: bounded_text(&label, 160),
            }
        });
        authority.set_target(next);
    }

    /// Read and validate the live terminal's current text selection for `terminal.selection.read`.
    pub(in crate::shell::plugin_requests) fn read_live_terminal_selection(
        &self,
        target: &CapturedTerminalTarget,
        cx: &App,
    ) -> Result<String, &'static str> {
        let Some(entity) = self
            .workspace_controller
            .sessions
            .get_session(&target.session_id)
        else {
            return Err("Selected terminal connection or tab changed");
        };
        let selected = entity
            .read(cx)
            .engine
            .copy_selection(true)
            .unwrap_or_default();
        TerminalSelectionAuthority::validate_selection_text(&selected)?;
        Ok(selected)
    }

    /// Diff live terminal session metadata and publish bounded `api.terminals.onDidChange` events.
    pub(in crate::shell::plugin_requests) fn sync_plugin_terminal_events(
        &self,
        previous: &mut HashMap<String, TerminalLifecycleSnapshot>,
        cx: &App,
    ) {
        if self.app_locked || self.window_role != ShellWindowRole::Primary {
            return;
        }
        let Some(controller) = views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            return;
        };
        let host = controller.plugin_host_service();
        let mut current = HashMap::new();
        for (id, entity) in self.workspace_controller.sessions.session_entities() {
            let session = entity.read(cx);
            let (cols, rows) = session.engine.dimensions();
            let (_, alternate_screen) = session.engine.session_log_seed();
            let workspace_id = self
                .workspace_controller
                .workspace_for_session(&id, cx)
                .filter(|ws| self.workspace_controller.is_explicit_workspace(ws))
                .map(str::to_owned);
            let snap = TerminalLifecycleSnapshot {
                host_id: session.host_id.clone(),
                workspace_id,
                protocol: session.protocol.clone(),
                status: live_status(session.status),
                cwd: session.cwd.clone(),
                title: session.title.clone().or_else(|| {
                    (!session.label.is_empty()).then(|| session.label.clone())
                }),
                cols: cols.max(1),
                rows: rows.max(1),
                alternate_screen,
                exit_code: session.exit_code,
                connection_attempt: session.connection_attempt,
            };
            current.insert(id, snap);
        }

        let emit = |event_type: &str, id: &str, snap: &TerminalLifecycleSnapshot, include_exit: bool| {
            let mut payload = json!({
                "type": event_type,
                "session": snap.to_session_json(id),
            });
            if include_exit {
                if let Some(code) = snap.exit_code {
                    payload["exitCode"] = json!(code);
                }
            }
            let _ = host.publish_terminal_event(payload);
        };

        for (id, snap) in &current {
            match previous.get(id) {
                None => {
                    emit("created", id, snap, false);
                    if snap.status == "connected" {
                        emit("connected", id, snap, false);
                    }
                }
                Some(old) if old == snap => {}
                Some(old) => {
                    if old.status != snap.status {
                        if snap.status == "connected" {
                            let kind = if snap.connection_attempt > old.connection_attempt
                                && old.connection_attempt > 0
                            {
                                "reconnected"
                            } else {
                                "connected"
                            };
                            emit(kind, id, snap, false);
                        } else if snap.status == "disconnected" {
                            emit("disconnected", id, snap, true);
                        }
                    }
                    if old.cwd != snap.cwd {
                        emit("cwdChanged", id, snap, false);
                    }
                    if old.title != snap.title {
                        emit("titleChanged", id, snap, false);
                    }
                    if old.cols != snap.cols || old.rows != snap.rows {
                        emit("resized", id, snap, false);
                    }
                    if old.alternate_screen != snap.alternate_screen {
                        emit("alternateScreenChanged", id, snap, false);
                    }
                }
            }
        }
        for (id, old) in previous.iter() {
            if !current.contains_key(id) {
                emit("disposed", id, old, true);
            }
        }
        *previous = current;
    }
}
