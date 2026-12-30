//! Per-shell external-editor setup. The exec channel installs helpers, only
//! the short, constant environment activation belongs on the interactive PTY.
use super::*;
use crate::{external_editor, runtime::terminal_runtime::TerminalLaunchSpec};
use netcatty_transport::ssh::bounded_exec::BoundedExecOptions;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Setup {
    source: Option<gpui_kit::EntityId>,
    attempt: u64,
    active: bool,
    installed: Vec<&'static str>,
    pending: Option<(&'static str, uuid::Uuid)>,
}

fn selected(raw: Option<&serde_json::Value>, host: Option<bool>) -> Option<&'static str> {
    let cfg = external_editor::normalize(raw);
    (cfg["terminalRequestsEnabled"] == true
        && host.unwrap_or(cfg["autoSetupShellIntegration"] == true))
    .then(|| external_editor::preset_id(cfg["defaultEditor"].as_str().unwrap_or_default()))
}

fn activation(output: &str) -> Option<&'static [u8]> {
    let mut shells = output
        .lines()
        .filter_map(|line| line.strip_prefix("__NETCATTY_EXT_EDITOR_SHELL__="));
    match (shells.next(), shells.next()) {
        (Some("posix"), None) => {
            Some(b" export PATH=\"$HOME/.netcatty/bin:$PATH\" NETCATTY_EXTERNAL_EDITOR=1\r")
        }
        (Some("fish"), None) => Some(
            b" set -gx PATH \"$HOME/.netcatty/bin\" $PATH; set -gx NETCATTY_EXTERNAL_EDITOR 1\r",
        ),
        _ => None,
    }
}

impl NetcattyShell {
    pub(super) fn refresh_editor_sessions(&mut self, cx: &mut Context<Self>) {
        let sessions = &self.workspace_controller.sessions;
        self.editor_sessions
            .retain(|id, _| sessions.get_session(id).is_some());
        for (id, _) in sessions.session_entities() {
            self.refresh_editor_session(&id, cx);
        }
    }

    pub(super) fn refresh_editor_session(&mut self, id: &str, cx: &mut Context<Self>) {
        let sessions = &self.workspace_controller.sessions;
        let Some(entity) = sessions.get_session(id) else {
            return;
        };
        let s = entity.read(cx);
        if s.status != netcatty_terminal::SessionStatus::Connected
            || s.protocol != "ssh"
            || s.is_network_device
            || !matches!(
                sessions.session_launch_spec(id),
                Some(TerminalLaunchSpec::Ssh(_))
            )
        {
            self.editor_sessions.remove(id);
            return;
        }
        let host = s
            .host_id
            .as_deref()
            .and_then(|key| self.vault_runtime.as_ref()?.find_domain_host(key))
            .and_then(|host| host.external_editor_shell_integration);
        let editor = self
            .settings_runtime
            .as_ref()
            .and_then(|rt| selected(rt.settings().extras.get("externalEditor"), host));
        let attempt = s.connection_attempt;
        if editor.is_none() && !self.editor_sessions.contains_key(id) {
            return;
        }
        let source = entity.entity_id();
        let state = self.editor_sessions.entry(id.into()).or_default();
        if state.attempt != attempt || state.source != Some(source) {
            *state = Setup {
                source: Some(source),
                attempt,
                ..Default::default()
            };
        }
        let Some(editor) = editor.filter(|_| !self.app_locked) else {
            state.pending = None;
            return;
        };
        if state.pending.map(|(e, _)| e) == Some(editor) {
            return;
        }
        state.pending = None;
        if state.active && state.installed.contains(&editor) {
            return;
        }
        let Some(connection) = sessions.get_ssh_connection(id) else {
            return;
        };
        if connection.is_single_channel() || connection.is_disconnected() {
            return;
        }
        let token = (editor, uuid::Uuid::new_v4());
        state.pending = Some(token);
        let id = id.to_owned();
        let channel = connection.clone();
        let job = crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
            channel
                .exec_bounded(
                    "sh -s",
                    BoundedExecOptions {
                        stdin: Some(
                            external_editor::provision::install_script(editor).into_bytes(),
                        ),
                        opening_timeout: Duration::from_secs(4),
                        run_timeout: Duration::from_secs(10),
                        max_output_bytes: 16384,
                        require_exit_status: true,
                        invalidate_on_open_timeout: false,
                        invalidate_transport_on_abort: false,
                        ..Default::default()
                    },
                )
                .await
        });
        cx.spawn(async move |owner, cx| {
            let output = job
                .await
                .ok()
                .and_then(Result::ok)
                .filter(|o| o.exit_code == Some(0) && o.exit_signal.is_none());
            let cmd = output.as_ref().and_then(|o| activation(&o.stdout));
            let updated = output.is_some_and(|o| {
                o.stdout
                    .lines()
                    .any(|l| l == "__NETCATTY_EXT_EDITOR_UPDATED__=1")
            });
            enum Step {
                Wait,
                Writing(async_channel::Receiver<bool>),
            }
            let mut written = None;
            for poll in 0..=60 {
                let next = owner.update(cx, |shell, cx| {
                    let state = shell.editor_sessions.get_mut(&id)?;
                    if state.pending != Some(token) {
                        return None;
                    }
                    state.pending = None;
                    let cmd = cmd?;
                    let sessions = &shell.workspace_controller.sessions;
                    let current = sessions.get_session(&id)?;
                    let s = current.read(cx);
                    if shell.app_locked
                        || current.entity_id() != source
                        || s.connection_attempt != attempt
                        || s.status != netcatty_terminal::SessionStatus::Connected
                        || s.is_network_device
                        || connection.is_disconnected()
                        || !Arc::ptr_eq(&sessions.get_ssh_connection(&id)?, &connection)
                    {
                        return None;
                    }
                    if !state.active {
                        match written {
                            Some(false) => return None,
                            Some(true) => state.active = true,
                            None => {
                                if !s.ready_for_context_command() || s.osc7337_confirm.is_some() {
                                    if poll >= 59 {
                                        return None;
                                    }
                                    state.pending = Some(token);
                                    return Some(Step::Wait);
                                }
                                state.pending = Some(token);
                                return Some(Step::Writing(s.sink.write_paced_automated_line(
                                    bytes::Bytes::from_static(cmd),
                                    false,
                                )));
                            }
                        }
                    }
                    state.installed.push(editor);
                    if updated {
                        toast_success(
                            netcatty_ui::i18n::Messages::current(cx)
                                .text("terminal.externalEditor.autoSetupConfigured")
                                .replace("{editor}", external_editor::label(editor)),
                            None,
                        );
                    }
                    None
                });
                match next {
                    Ok(Some(Step::Wait)) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await
                    }
                    Ok(Some(Step::Writing(receipt))) => {
                        written = Some(receipt.recv().await.unwrap_or(false))
                    }
                    _ => break,
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
