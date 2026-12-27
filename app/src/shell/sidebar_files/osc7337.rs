//! Bind each remote-editor request to the SSH terminal and connection attempt that emitted it.
use super::*;
use crate::runtime::{
    settings_runtime::osc7337::{host_key, policy, Policy},
    terminal_runtime::TerminalLaunchSpec,
};
use gpui_kit::EntityId;
use netcatty_terminal::engine::{
    Osc7337Decision, Osc7337ExternalEditorRequest, Osc7337Origin, Osc7337Target,
};
use netcatty_transport::ssh::SshClientConnection;

struct Source {
    session: Entity<netcatty_terminal::TerminalSessionEntity>,
    connection: Arc<SshClientConnection>,
    host_key: String,
}

impl NetcattyShell {
    fn osc7337_source(
        &self,
        sid: &str,
        source: EntityId,
        attempt: u64,
        cx: &App,
    ) -> Option<Source> {
        let sessions = &self.workspace_controller.sessions;
        if self.app_locked
            || !matches!(
                sessions.session_launch_spec(sid),
                Some(TerminalLaunchSpec::Ssh(_))
            )
        {
            return None;
        }
        let session = sessions.get_session(sid)?;
        let s = session.read(cx);
        if session.entity_id() != source
            || s.connection_attempt != attempt
            || s.protocol != "ssh"
            || s.status != netcatty_terminal::SessionStatus::Connected
            || s.active_prompt.is_some()
            || s.osc7337_confirm.is_some()
        {
            return None;
        }
        let popup = self
            .terminal_popups
            .get_by_attach_session(sid)
            .and_then(|popup| popup.handle);
        if popup.is_none() {
            let tab = self.owning_tab_for_session(sid, cx)?;
            if tab != self.active_tab_id && self.terminal_popups.moved_tab_handle(&tab).is_none() {
                return None;
            }
            let workspace = self.workspace_controller.get_workspace(&tab)?;
            let ws = workspace.read(cx);
            if ws
                .magnified_session_id
                .as_deref()
                .is_some_and(|visible| visible != sid)
                || !ws.root.collect_session_ids().iter().any(|id| id == sid)
            {
                return None;
            }
        }
        let connection = sessions.get_ssh_connection(sid)?;
        if connection.is_disconnected() {
            return None;
        }
        let host_key = host_key(s.host_id.as_deref(), connection.peer_endpoint())?;
        Some(Source {
            session,
            connection,
            host_key,
        })
    }

    pub(in crate::shell) fn receive_osc7337(
        &mut self,
        sid: &str,
        source: EntityId,
        attempt: u64,
        target: Osc7337Target,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.osc7337_source(sid, source, attempt, cx) else {
            return;
        };
        let Some(cfg) = self
            .settings_runtime
            .as_ref()
            .and_then(|rt| rt.osc7337_config().ok())
        else {
            return;
        };
        let trust = policy(&cfg, &active.host_key);
        if trust == Policy::Deny {
            return;
        }
        let editor = target.editor.unwrap_or_else(|| {
            crate::external_editor::preset_id(cfg["defaultEditor"].as_str().unwrap_or_default())
        });
        let session = active.session.read(cx);
        let request = Osc7337ExternalEditorRequest {
            editor_label: crate::external_editor::menu_label(editor).into(),
            remote_path: target.path,
            host_label: if session.label.is_empty() {
                session.address.clone()
            } else {
                session.label.clone()
            },
            origin: Some(Osc7337Origin {
                source,
                attempt,
                host_key: active.host_key.clone(),
                editor: editor.into(),
                kind: target.kind,
            }),
        };
        if trust == Policy::Ask {
            active
                .session
                .update(cx, |s, cx| s.request_osc7337_confirm(request, cx));
        } else {
            self.launch_osc7337(active, request, cfg, cx);
        }
    }

    pub(in crate::shell) fn respond_to_osc7337(
        &mut self,
        sid: &str,
        request: Osc7337ExternalEditorRequest,
        decision: Osc7337Decision,
        cx: &mut Context<Self>,
    ) {
        if decision == Osc7337Decision::Deny {
            return;
        }
        let Some(origin) = request.origin.as_ref() else {
            return;
        };
        let Some(active) = self.osc7337_source(sid, origin.source, origin.attempt, cx) else {
            return;
        };
        if active.host_key != origin.host_key {
            return;
        }
        let Some(settings) = self.settings_runtime.as_mut() else {
            return;
        };
        let Ok(config) = settings.osc7337_config() else {
            return;
        };
        if policy(&config, &active.host_key) == Policy::Deny {
            return;
        }
        if decision == Osc7337Decision::AlwaysTrust {
            if let Err(error) = settings.trust_osc7337_host(&active.host_key) {
                toast_error(error.to_string(), Some("External Editor".into()));
                return;
            }
        }
        self.launch_osc7337(active, request, config, cx);
    }

    fn launch_osc7337(
        &self,
        active: Source,
        request: Osc7337ExternalEditorRequest,
        mut config: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let Some(origin) = request.origin else { return };
        config["defaultEditor"] = origin.editor.into();
        let host_id = active.session.read(cx).host_id.clone();
        let connection = active.connection;
        let runtime = TokioRuntime::handle(cx);
        cx.spawn(async move |_, cx| {
            let result = runtime
                .spawn_blocking(move || {
                    anyhow::ensure!(
                        !connection.is_disconnected(),
                        "The remote SSH connection has ended."
                    );
                    remote_editor::launch_connected_kind(
                        Some(&config),
                        &connection,
                        host_id.as_deref(),
                        &request.remote_path,
                        origin.kind,
                    )
                })
                .await;
            let error = match result {
                Ok(Ok(())) => return,
                Ok(Err(error)) => error.to_string(),
                Err(error) => error.to_string(),
            };
            cx.update(|_| {
                toast_error(error, Some("External Editor".into()));
            });
        })
        .detach();
    }
}
