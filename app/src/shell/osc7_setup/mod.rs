//! Explicitly confirmed directory tracking, scoped to the original SSH shell.
use super::*;
use crate::runtime::terminal_runtime::TerminalLaunchSpec;
use gpui_kit::{AsyncApp, EntityId, WeakEntity};
use netcatty_terminal::{SessionStatus as LiveStatus, TerminalSessionEntity};
use netcatty_transport::{
    script_runner::ScriptOutputBuffer,
    ssh::{
        bounded_exec::{BoundedExecOptions, BoundedExecOutput},
        SshClientConnection,
    },
};
use std::time::Duration;

mod foreground;
#[cfg(test)]
mod install_tests;
mod result;
#[cfg(test)]
mod tests;

const INSTALL: &str = include_str!("install.sh");
const FAILED: &str = "Directory tracking setup failed";
const IDLE: &str = "Configure directory tracking needs an idle shell prompt with empty input. Clear pending input and try again, or configure OSC 7 manually.";
const LOST: &str = "The original terminal session is no longer available.";

struct Action {
    id: String,
    source: EntityId,
    attempt: u64,
    input_version: u64,
    owner: WeakEntity<NetcattyShell>,
    connection: Arc<SshClientConnection>,
    runtime: tokio::runtime::Handle,
    output: Arc<ScriptOutputBuffer>,
}

enum Outcome {
    Configured,
    Sent,
}

fn cwd(s: &TerminalSessionEntity) -> Option<&str> {
    s.renderer_cwd_for_files()
        .or(s.live_cwd())
        .or(s.cwd.as_deref())
        .filter(|path| {
            path.starts_with('/') && path.len() <= 4096 && !path.chars().any(char::is_control)
        })
}

fn idle(s: &TerminalSessionEntity) -> bool {
    s.ready_for_context_command()
        && s.engine.detect_prompt(None).user_input.is_empty()
        && s.compose.draft.is_empty()
        && s.osc7337_confirm.is_none()
        && s.osc52_read_prompt.is_none()
        && s.osc8_link_confirm.is_none()
        && s.file_upload.is_none()
        && s.script_banner.is_none()
        && s.zmodem_overwrite.is_none()
}

impl NetcattyShell {
    pub(super) fn configure_osc7(&mut self, id: &str, cx: &mut Context<Self>) {
        let sessions = &self.workspace_controller.sessions;
        let Some(entity) = sessions.get_session(id) else {
            return;
        };
        let s = entity.read(cx);
        if !s.osc7_setup_running {
            return;
        }
        let directory = cwd(s).map(str::to_owned);
        let ready = !self.app_locked
            && matches!(s.protocol.as_str(), "ssh" | "mosh" | "et")
            && !s.is_network_device
            && s.status == LiveStatus::Connected
            && matches!(
                sessions.session_launch_spec(id),
                Some(
                    TerminalLaunchSpec::Ssh(_)
                        | TerminalLaunchSpec::Mosh(_)
                        | TerminalLaunchSpec::EternalTerminal(_)
                )
            );
        let connection = sessions
            .get_ssh_connection(id)
            .filter(|c| ready && !c.is_disconnected() && !c.is_single_channel());
        let output = sessions.get_script_output_buffer(id);
        let (Some(connection), Some(output), Some(directory)) = (connection, output, directory)
        else {
            entity.update(cx, |s, cx| {
                s.osc7_setup_running = false;
                if !ready {
                    s.osc7_setup_open = false;
                }
                cx.notify();
            });
            if !self.app_locked {
                toast_error(
                    netcatty_ui::i18n::Messages::current(cx).text("terminal.osc7Setup.failed"),
                    None,
                );
            }
            return;
        };
        let job = Action {
            id: id.to_owned(),
            source: entity.entity_id(),
            attempt: s.connection_attempt,
            input_version: s.sink.input_version(),
            owner: cx.weak_entity(),
            connection,
            runtime: crate::tokio_bridge::TokioRuntime::handle(cx),
            output,
        };
        cx.spawn(async move |owner, cx| {
            let outcome = job.run(&directory, cx).await;
            let _ = owner.update(cx, |shell, cx| {
                let Some(current) = shell.workspace_controller.sessions.get_session(&job.id) else {
                    return;
                };
                let s = current.read(cx);
                if current.entity_id() != job.source
                    || s.connection_attempt != job.attempt
                    || !s.osc7_setup_running
                {
                    return;
                }
                current.update(cx, |s, cx| {
                    s.osc7_setup_running = false;
                    s.osc7_setup_open = false;
                    cx.notify();
                });
                if shell.app_locked {
                    return;
                }
                let m = netcatty_ui::i18n::Messages::current(cx);
                match outcome {
                    Ok(Outcome::Configured) => {
                        toast_success(m.text("terminal.osc7Setup.configured"), None)
                    }
                    Ok(Outcome::Sent) => toast_success(m.text("terminal.osc7Setup.sent"), None),
                    Err(e) if e == FAILED => toast_error(m.text("terminal.osc7Setup.failed"), None),
                    Err(e) => toast_error(e, None),
                };
            });
        })
        .detach();
    }
}

impl Action {
    fn with_session<T>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(Entity<TerminalSessionEntity>, &mut App) -> T,
    ) -> Result<T, String> {
        self.owner
            .update(cx, |shell, cx| {
                let sessions = &shell.workspace_controller.sessions;
                let session = sessions.get_session(&self.id)?;
                let s = session.read(cx);
                if shell.app_locked
                    || session.entity_id() != self.source
                    || s.connection_attempt != self.attempt
                    || !s.osc7_setup_running
                    || s.status != LiveStatus::Connected
                    || !matches!(s.protocol.as_str(), "ssh" | "mosh" | "et")
                    || s.is_network_device
                    || self.connection.is_disconnected()
                    || !Arc::ptr_eq(&sessions.get_ssh_connection(&self.id)?, &self.connection)
                    || s.sink.input_version() != self.input_version
                {
                    return None;
                }
                Some(f(session, cx))
            })
            .ok()
            .flatten()
            .ok_or_else(|| LOST.to_owned())
    }

    async fn exec(&self, script: String) -> Result<BoundedExecOutput, String> {
        let channel = self.connection.clone();
        let response = self
            .runtime
            .spawn(async move {
                channel
                    .exec_bounded(
                        "exec sh -s",
                        BoundedExecOptions {
                            stdin: Some(script.into_bytes()),
                            opening_timeout: Duration::from_secs(4),
                            run_timeout: Duration::from_secs(10),
                            max_output_bytes: 65536,
                            require_exit_status: true,
                            invalidate_on_open_timeout: false,
                            invalidate_transport_on_abort: false,
                            ..Default::default()
                        },
                    )
                    .await
            })
            .await
            .map_err(|_| FAILED)?
            .map_err(|e| e.to_string())?;
        if response.exit_signal.is_some() {
            return Err(FAILED.into());
        }
        Ok(response)
    }

    async fn write(&self, command: String, report: &str, cx: &mut AsyncApp) -> Result<(), String> {
        if command.len() > 4095
            || !command
                .strip_suffix('\r')
                .is_some_and(|line| !line.is_empty() && !line.chars().any(char::is_control))
        {
            return Err(FAILED.into());
        }
        let receipt = self
            .with_session(cx, |entity, cx| {
                if !idle(entity.read(cx)) {
                    return None;
                }
                if !report.is_empty() {
                    entity.update(cx, |s, cx| s.apply_osc7_setup_output(report, cx));
                }
                entity.read(cx).sink.send_programmatic_command(
                    bytes::Bytes::from(command.clone()),
                    command,
                    String::new(),
                )
            })?
            .ok_or(IDLE)?;
        if !receipt.recv().await.unwrap_or(false) {
            return Err(FAILED.into());
        }
        self.with_session(cx, |_, _| ())
    }

    async fn run(&self, directory: &str, cx: &mut AsyncApp) -> Result<Outcome, String> {
        self.with_session(cx, |_, _| ())?;
        // Feed a POSIX shell over stdin so login-shell quoting (notably fish)
        // cannot reinterpret the installer or the current directory.
        let command = format!(
            "export NETCATTY_OSC7_EXPECTED_CWD='{}'\n{INSTALL}\n",
            directory.replace('\'', "'\"'\"'")
        );
        let out = self.exec(command).await?;
        self.with_session(cx, |_, _| ())?;
        if out.exit_code == Some(5) {
            if let Some(shell @ ("bash" | "zsh" | "fish")) = result::other_user_shell(&out.stdout) {
                return self.foreground(Some(shell), cx).await;
            }
        }
        if result::identity_failure(&out.stderr, out.exit_code) {
            return self.foreground(None, cx).await;
        }
        let reload = result::parse(&out.stdout, &out.stderr, out.exit_code)?;
        self.write(reload.command, &reload.terminal_data, cx)
            .await?;
        Ok(Outcome::Configured)
    }
}
