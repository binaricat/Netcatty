//! A submitted command can trigger one debounced directory lookup. Local shells
//! without OSC 7 can also refresh their process directory when the prompt returns.

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
use super::*;

/// Only shell reports can satisfy a request for the renderer's current path.
/// An ordinary Compose sample must not displace an active-shell probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CwdSource {
    Backend,
    BackendStrict,
    Osc7,
}

#[derive(Default)]
pub(super) struct LocalCwdProbe {
    enabled: Option<std::rc::Rc<dyn Fn(&gpui_kit::App) -> Option<bool>>>,
    pub(super) source: Option<CwdSource>,
    observation_revision: u64,
    pub(super) report_revision: u64,
    report_at_command: u64,
    pub(super) skip_initial: bool,
    task: Option<Task<()>>,
    prompt_after_revision: Option<u64>,
}

impl LocalCwdProbe {
    pub(super) fn advance(&mut self) {
        self.observation_revision = self.observation_revision.wrapping_add(1);
    }

    pub(super) fn reset_protocol(&mut self) {
        let revision = self.observation_revision.wrapping_add(1);
        *self = Self { observation_revision: revision, ..Default::default() };
    }

    pub(super) fn cancel(&mut self) {
        self.advance();
        self.task = None;
        self.prompt_after_revision = None;
    }
}

impl TerminalSessionEntity {
    /// Compare only within one session entity. Commands, reports (even for the
    /// same path), changed samples and transport boundaries invalidate lookups.
    pub fn cwd_observation_revision(&self) -> u64 {
        self.local_cwd_probe.observation_revision
    }

    /// A shell-reported or post-command sample, excluding boot and restore hints.
    pub fn live_cwd(&self) -> Option<&str> {
        self.cwd.as_deref().filter(|_| self.local_cwd_probe.source.is_some())
    }

    /// Compose may sample a login shell rather than the focused shell.
    /// Only shell reports and strict command probes can drive SFTP navigation.
    pub fn trusted_cwd_for_files(&self) -> Option<&str> {
        self.live_cwd().filter(|_| {
            matches!(self.local_cwd_probe.source, Some(CwdSource::Osc7 | CwdSource::BackendStrict))
        })
    }

    /// A live shell report takes precedence over even a fresh backend request.
    pub fn renderer_cwd_for_files(&self) -> Option<&str> {
        self.live_cwd().filter(|_| self.local_cwd_probe.source == Some(CwdSource::Osc7))
    }

    pub fn enable_local_cwd_probe(&mut self, enabled: impl Fn(&gpui_kit::App) -> bool + 'static) {
        self.local_cwd_probe.enabled = Some(std::rc::Rc::new(move |cx|Some(enabled(cx))));
    }

    /// None preserves path hints on remote devices that restrict extra channels.
    /// Some(false) invalidates a submitted command's old cwd without opening any channel.
    pub fn set_remote_cwd_probe_policy(&mut self, policy: impl Fn(&gpui_kit::App) -> Option<bool> + 'static) {
        self.local_cwd_probe.enabled = Some(std::rc::Rc::new(policy));
    }

    /// Both directory lookup and toolbar cd depend on the current shell,
    /// which can change after launch or be resolved from the system default.
    pub fn local_shell_uses_windows_commands(&self) -> bool {
        use crate::file_path::Dialect;
        self.protocol == "local"
            && matches!(self.file_path_shell, Some(Dialect::PowerShell | Dialect::Cmd))
    }

    fn cwd_probe_policy(&self, cx: &gpui_kit::App) -> Option<bool> {
        if self.is_network_device || self.display_status() != SessionStatus::Connected {
            return None;
        }
        if self.local_shell_uses_windows_commands() {
            return None;
        }
        self.local_cwd_probe.enabled.as_ref().and_then(|policy| policy(cx))
    }

    pub(super) fn local_command_submitted(&mut self, cx: &mut Context<Self>) {
        if self.active_prompt.is_some()
            || self.engine.sensitive_input.load(Ordering::Acquire)
            || self.engine.mode().contains(TermMode::ALT_SCREEN)
        {
            return;
        }
        // Supersede the old command even if the new one cannot probe this host.
        self.local_cwd_probe.cancel();
        let Some(probe_enabled) = self.cwd_probe_policy(cx) else {
            return;
        };
        self.local_cwd_probe.report_at_command = self.local_cwd_probe.report_revision;
        // A real submission invalidates an observed directory even when neither
        // restore nor SFTP requests a new probe. A restored-only snapshot has
        // never been published as live cwd, so keep it until an observation.
        self.local_cwd_probe.skip_initial = true;
        if self.local_cwd_probe.source.is_some() {
            self.set_observed_cwd(None);
            cx.notify();
        } else {
            // Even with no live path, a Compose lookup from before Enter can
            // still be in flight. Do not let it seed this command's directory.
            self.invalidate_directory_context();
        }
        if !probe_enabled {
            return;
        }
        // Only local PTYs get a second sample for slow commands. Treating remote
        // prompt-shaped output as a new request repeatedly opens SSH exec channels.
        if self.protocol == "local" {
            self.local_cwd_probe.prompt_after_revision =
                Some(self.engine.output_revision.load(Ordering::Acquire));
        }
        self.schedule_local_cwd_probe(cx);
    }

    pub(super) fn local_command_finished(&mut self, cx: &mut Context<Self>) {
        if self.local_cwd_probe.prompt_after_revision.take().is_some() {
            self.schedule_local_cwd_probe(cx);
        }
    }

    pub(super) fn observe_local_prompt(&mut self, cx: &mut Context<Self>) {
        let revision = self.engine.output_revision.load(Ordering::Acquire);
        if self.local_cwd_probe.prompt_after_revision.is_some_and(|seen| seen != revision)
            && self.engine.idle_prompt_visible()
        {
            // A partially echoed long command can briefly resemble an idle prompt.
            // Keep watching later output so the actual post-command prompt can refresh cwd.
            self.local_cwd_probe.prompt_after_revision = Some(revision);
            self.schedule_local_cwd_probe(cx);
        }
    }

    fn schedule_local_cwd_probe(&mut self, cx: &mut Context<Self>) {
        // Replacing the task coalesces later commands and prompt returns. OSC 7
        // and a change of transport cancel even an in-flight process lookup.
        let observed = self.local_cwd_probe.report_at_command;
        self.local_cwd_probe.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let Ok(Some(result)) = this.update(cx, |session, cx| {
                if session.local_cwd_probe.report_revision != observed {return None;}
                if session.cwd_probe_policy(cx) != Some(true) {
                    session.local_cwd_probe.prompt_after_revision = None;
                    return None;
                }
                session.sink.request_local_shell_cwd()
            }) else {
                return;
            };
            if let Ok(Some(cwd)) = result.recv().await {
                let _ = this.update(cx, |session, cx| {
                    if session.local_cwd_probe.report_revision == observed
                        && session.cwd_probe_policy(cx) == Some(true)
                        && crate::compose_context::valid_posix_path(&cwd)
                        && (session.local_cwd_probe.source != Some(CwdSource::BackendStrict)
                            || session.cwd.as_deref() != Some(&cwd))
                    {
                        session.apply_cwd_sample(Some(cwd), Some(CwdSource::BackendStrict));
                        cx.notify();
                    }
                });
            }
        }));
    }
}
