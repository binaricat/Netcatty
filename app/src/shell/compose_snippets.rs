use super::*;
use crate::chrome::side_panel::state::AiPermissionMode;
use crate::chrome::vault::snippets::SnippetsState;
use netcatty_terminal::{
    ComposeSnippet,
    compose_snippets::{
        Library, PreferenceChange, RunOptions, VariableCache, normalize_pinned_snippet_ids,
    },
};
use std::rc::Rc;

const HEIGHT: &str = "netcatty_compose_bar_height_v1";

use netcatty_terminal::compose_height::restored_compose_height;

pub(super) fn install_compose_height(settings: &SettingsRuntime, cx: &mut App) {
    let pixels = restored_compose_height(settings.settings().extras.get(HEIGHT));
    let dir = settings.root_dir().to_owned();
    cx.set_global(netcatty_terminal::compose_height::ComposeHeight {
        pixels,
        save: Rc::new(move |height| {
            let mut settings = SettingsRuntime::open_in_dir(dir.clone()).map_err(|e|e.to_string())?;
            settings.update_settings(|s| {s.extras.insert(HEIGHT.into(), serde_json::json!(height));})
                .map(|_| ()).map_err(|e|e.to_string())
        }),
    });
}

const BROADCAST_PASSWORDS: &str = "netcatty_terminal_broadcast_password_bypass_v1";

fn install_broadcast_password_preference(settings: &SettingsRuntime, cx: &mut App) {
    let enabled = settings
        .settings()
        .extras
        .get(BROADCAST_PASSWORDS)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let dir = settings.root_dir().to_owned();
    cx.set_global(netcatty_terminal::backend::BroadcastPasswordPreference {
        enabled,
        save: Rc::new(move |allowed| {
            let result = SettingsRuntime::open_in_dir(dir.clone()).and_then(|mut settings| {
                settings
                    .update_settings(|s| {
                        s.extras.insert(BROADCAST_PASSWORDS.into(), allowed.into());
                    })
                    .map(|_| ())
            });
            result.map_err(|error| {
                let message = error.to_string();
                toast_error(
                    message.clone(),
                    Some("Could not save broadcast preference".into()),
                );
                message
            })
        }),
    });
}

const PINS: &str = "netcatty_compose_bar_pinned_snippets_v1";
const VARIABLES: &str = "netcatty_snippet_var_values_v1";

impl NetcattyShell {
    pub(super) fn install_compose_snippets(
        settings: Option<&SettingsRuntime>,
        snippets: &SnippetsState,
        cx: &mut Context<Self>,
    ) {
        let mut lib = Library::default();
        if let Some(rt) = settings {
            install_compose_height(rt, cx);
            install_broadcast_password_preference(rt, cx);
            let extras = &rt.settings().extras;
            lib.pins = extras.get(PINS).filter(|value| !value.is_null()).map(|value| {
                normalize_pinned_snippet_ids(
                    value.as_array().into_iter().flatten()
                        .filter_map(|id| id.as_str().map(str::to_owned)),
                )
            });
            lib.variables = extras
                .get(VARIABLES)
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let path = rt.root_dir().to_owned();
            lib.save = Some(Rc::new(move |change| {
                let mut rt =
                    SettingsRuntime::open_in_dir(path.clone()).map_err(|e| e.to_string())?;
                rt.update_settings(|s| match change {
                    PreferenceChange::Pins(ids) => {
                        s.extras.insert(PINS.into(), serde_json::json!(ids));
                    }
                    PreferenceChange::Variables(id, values) => {
                        let mut cache: VariableCache = s
                            .extras
                            .get(VARIABLES)
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .unwrap_or_default();
                        cache
                            .entry(id.to_owned())
                            .or_default()
                            .extend(values.clone());
                        s.extras.insert(VARIABLES.into(), serde_json::json!(cache));
                    }
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
            }));
        }
        cx.set_global(lib);
        Self::refresh_compose_snippets(snippets, cx);
    }

    pub(super) fn refresh_compose_snippets(snippets: &SnippetsState, cx: &mut App) {
        let lib = cx.global_mut::<Library>();
        let catalog = snippets
            .items
            .iter()
            .map(|s| ComposeSnippet {
                id: s.id.clone(),
                label: s.name.clone(),
                command: s.code.clone(),
                package: Some(s.package_path.clone()),
            })
            .collect();
        let options = snippets
            .items
            .iter()
            .map(|s| {
                let opt = snippets.item_options.get(&s.id);
                (
                    s.id.clone(),
                    RunOptions {
                        shortkey: opt.and_then(|options| options.shortkey.clone()),
                        target_ids:opt.map(|o|o.target_ids.clone()).unwrap_or_default(),
                        target_groups:opt.and_then(|o|o.target_groups.clone()),
                        all_hosts:opt.is_some_and(|o|o.targets_all_hosts),
                        automation: s.kind != SnippetKind::Snippet,
                        no_auto_run: opt.is_some_and(|o| o.no_auto_run),
                        line_delay: opt.is_some_and(|o| o.line_by_line),
                    },
                )
            })
            .collect();
        if let Err(err) = lib.replace_catalog(catalog, options) {
            eprintln!("Could not save quick snippets: {err}");
        }
    }

    pub(super) fn run_compose_script(
        &mut self,
        sid: &str,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let snippet=self.vault_runtime.as_ref().and_then(|v|v.payload().snippets.iter().find(|s|s.id==id)).cloned().ok_or("Script removed")?;
        self.run_scoped_script(sid,&snippet,cx)
    }

    pub(super) fn run_scoped_script(&mut self,sid:&str,snippet:&netcatty_domain::models::Snippet,cx:&mut Context<Self>) -> Result<(),String> {
        self.start_scoped_script(sid,snippet,cx).map(|_| ())
    }

    pub(super) fn start_scoped_script(&mut self,sid:&str,snippet:&netcatty_domain::models::Snippet,cx:&mut Context<Self>) -> Result<ScriptRunHandle,String> {
        self.start_scoped_script_as(sid, snippet, netcatty_domain::script_permission::ScriptInitiator::User, cx)
    }

    pub(super) fn start_automatic_script(&mut self, sid: &str, snippet: &netcatty_domain::models::Snippet, cx: &mut Context<Self>) -> Result<ScriptRunHandle, String> {
        self.start_scoped_script_as(sid, snippet, netcatty_domain::script_permission::ScriptInitiator::Automatic, cx)
    }

    pub(super) fn start_scoped_script_as(
        &mut self,
        sid: &str,
        snippet: &netcatty_domain::models::Snippet,
        initiator: netcatty_domain::script_permission::ScriptInitiator,
        cx: &mut Context<Self>,
    ) -> Result<ScriptRunHandle, String> {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let stored = match self.side_panel_state.ai.permission_mode {
            AiPermissionMode::Observer => netcatty_domain::script_permission::ScriptPermissionMode::Observer,
            AiPermissionMode::Confirm => netcatty_domain::script_permission::ScriptPermissionMode::Confirm,
            AiPermissionMode::Auto => netcatty_domain::script_permission::ScriptPermissionMode::Auto,
        };
        let effective = netcatty_domain::script_permission::authorize_snippet(initiator, stored, snippet)
            .map_err(|error| {
                if error == netcatty_domain::script_permission::OBSERVER_WRITE_BLOCKED {
                    messages.text("scripts.observer.blocked").to_owned()
                } else {
                    error.to_owned()
                }
            })?;
        let observer = effective == netcatty_domain::script_permission::ScriptPermissionMode::Observer;
        let session = self
            .workspace_controller
            .sessions
            .get_session(sid)
            .ok_or("Terminal closed")?;
        let (host_id, terminal_label, terminal_address, terminal_protocol) = {
            let terminal = session.read(cx);
            (
                terminal.host_id.clone(),
                terminal.label.clone(),
                terminal.address.clone(),
                terminal.protocol.clone(),
            )
        };
        let domain_host = self.session_domain_host(sid, cx);
        if !netcatty_domain::snippet_targets::can_run_in_terminal(
            host_id.as_deref(),
            domain_host.as_ref().and_then(|h| h.group.as_deref()),
            snippet.targets_all_hosts == Some(true),
            snippet.targets.as_deref().unwrap_or_default(),
            snippet.target_groups.as_deref(),
        ) {
            return Err(messages.text("scripts.targets.currentHostMismatch").into());
        }
        let host = self.build_script_host_metadata(
            sid,
            domain_host.as_ref(),
            &terminal_label,
            &terminal_address,
            &terminal_protocol,
            cx,
        );
        let req = ScriptRunRequest {
            script_id: snippet.id.clone(),
            script_label: snippet.label.clone(),
            language: ScriptLanguage::JavaScript,
            source: snippet.command.clone(),
            session_id: sid.into(),
            host,
        };
        let transport = self
            .workspace_controller
            .sessions
            .get_transport(sid)
            .ok_or("Terminal disconnected")?;
        let output = self
            .workspace_controller
            .sessions
            .get_script_output_buffer(sid)
            .unwrap_or_default();
        let runtime = TokioRuntime::handle(cx);
        let session_engine = self
            .workspace_controller
            .sessions
            .get_session(sid)
            .map(|e| e.read(cx).engine.clone());
        let session_log_attempt = self
            .workspace_controller
            .sessions
            .session_log_attempt(sid)
            .map(|(_, rec)| rec);
        let log_prefs = self
            .settings_runtime
            .as_ref()
            .map(|rt| rt.session_log_preferences())
            .unwrap_or_default();
        let host_label_for_log = if terminal_label.is_empty() {
            terminal_address.clone()
        } else {
            terminal_label.clone()
        };
        let hooks = netcatty_transport::script_runner::ScriptSessionHooks {
            app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            get_screen_snapshot: session_engine.clone().map(|eng| {
                std::sync::Arc::new(move |_sid: &str| {
                    let (lines, rows, cols, current_row) = eng.viewport_snapshot();
                    Some(netcatty_transport::script_runner::ScriptScreenSnapshot {
                        lines,
                        rows,
                        cols,
                        current_row,
                    })
                })
                    as std::sync::Arc<
                        dyn Fn(&str) -> Option<netcatty_transport::script_runner::ScriptScreenSnapshot>
                            + Send
                            + Sync,
                    >
            }),
            start_session_log: session_log_attempt.clone().map(|rec| {
                let rt = runtime.clone();
                let format = netcatty_domain::session_log::live::LogFormat::Raw;
                let prefs = log_prefs;
                let label = host_label_for_log.clone();
                std::sync::Arc::new(move |session_id: &str, custom_path: Option<String>| {
                    let target_path = if let Some(p) = custom_path {
                        std::path::PathBuf::from(p)
                    } else {
                        let time = chrono::Utc::now().timestamp_millis();
                        let mut p = prefs
                            .directory
                            .clone()
                            .or_else(dirs::home_dir)
                            .unwrap_or_default();
                        let mut name = std::path::PathBuf::from(
                            netcatty_domain::session_log::default_filename(&label, session_id, time),
                        );
                        name.set_extension(format.extension());
                        p.push(name);
                        p
                    };
                    let options = netcatty_domain::session_log::live::LogOptions {
                        format,
                        host_label: label.clone(),
                        start_ms: chrono::Utc::now().timestamp_millis(),
                        timestamps: false,
                        initial_line: String::new(),
                        alternate_screen: false,
                    };
                    let rec = rec.clone();
                    tokio::task::block_in_place(|| {
                        rt.block_on(rec.start_script(
                            netcatty_domain::session_log::live::LogTarget::Selected {
                                path: target_path,
                                overwrite_confirmed: true,
                            },
                            options,
                        ))
                    })
                    .map_err(|e| e.to_string())
                })
                    as std::sync::Arc<dyn Fn(&str, Option<String>) -> Result<u64, String> + Send + Sync>
            }),
            stop_session_log: session_log_attempt.clone().map(|rec| {
                let rt = runtime.clone();
                std::sync::Arc::new(move |_sid: &str, token: u64| {
                    let rec = rec.clone();
                    tokio::task::block_in_place(|| rt.block_on(rec.stop_script(token)))
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                    as std::sync::Arc<dyn Fn(&str, u64) -> Result<(), String> + Send + Sync>
            }),
            disconnect_session: Some({
                let tr = transport.clone();
                let rt = runtime.clone();
                std::sync::Arc::new(move |_sid: &str| {
                    let tr = tr.clone();
                    tokio::task::block_in_place(|| rt.block_on(tr.close()))
                        .map_err(|e| e.to_string())
                })
            }),
            on_sensitive_write: session_log_attempt.map(|rec| {
                let rt = runtime.clone();
                std::sync::Arc::new(move |_sid: &str, secret: &str| {
                    let rec = rec.clone();
                    let s = secret.to_string();
                    tokio::task::block_in_place(|| {
                        rt.block_on(rec.before_write(s.as_bytes(), Some((s.clone(), "******".into()))))
                    });
                })
                    as std::sync::Arc<dyn Fn(&str, &str) + Send + Sync>
            }),
        };
        let name = req.script_label.clone();
        let code = req.source.clone();
        let run = {
            let _entered = runtime.enter();
            self.script_runner
                .start_scoped(None, req, transport, output, hooks, observer)
                .map_err(|e| e.to_string())?
        };
        let run_id = run.run_id().to_owned();
        let summary0 = run.summary();
        let activity0 = run.activity();
        self.active_script_handles
            .insert(run_id.clone(), run.clone());
        self.side_panel_state.scripts.runs.insert(
            0,
            crate::chrome::side_panel::state::ScriptRunItem {
                id: run_id.clone(),
                session_id: sid.to_owned(),
                snippet_id: snippet.id.clone(),
                name,
                command: code,
                status: UiScriptRunStatus::Running,
                started_at: summary0.started_at,
                ended_at: summary0.ended_at,
                operations: activity0.operations,
                activity_label: activity0.label,
                progress: activity0
                    .progress
                    .map(|p| (p.label, p.current.round().max(0.) as u64, p.total.round().max(0.) as u64)),
                waiting_for: activity0.waiting_for,
                error: summary0.error,
                logs: summary0.logs.into_iter().map(|l| l.message).collect(),
                elapsed: "0s".into(),
                output_preview: String::new(),
            },
        );
        self.script_triggers.set_session_run_active(sid, true);
        script_banner::attach(&session, run.clone(), cx);

        let live_run = run.clone();
        let live_run_id = run_id.clone();
        let mut live_changes = run.subscribe();
        cx.spawn(async move |shell, cx| {
            loop {
                if live_changes.changed().await.is_err() {
                    break;
                }
                let summary = live_run.summary();
                let activity = live_run.activity();
                let finished = !matches!(
                    summary.status,
                    TransportScriptRunStatus::Running | TransportScriptRunStatus::Paused
                );
                let ok = shell
                    .update(cx, |shell, cx| {
                        if let Some(row) = shell
                            .side_panel_state
                            .scripts
                            .runs
                            .iter_mut()
                            .find(|r| r.id == live_run_id)
                        {
                            let status = UiScriptRunStatus::from_run(summary.status, &live_run);
                            sync_script_run_item(row, status, &summary, &activity);
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !ok || finished {
                    break;
                }
            }
        })
        .detach();

        let waiter = run.clone();
        let job_waiter = waiter.clone();
        let job = runtime.spawn(async move { job_waiter.wait().await });
        let session_for_queue = sid.to_string();
        cx.spawn(async move |shell, cx| {
            let summary = job.await;
            let activity = waiter.activity();
            let _ = shell.update(cx, |shell, cx| {
                shell.active_script_handles.remove(&run_id);
                let (status, error) = match &summary {
                    Ok(summary) => (UiScriptRunStatus::from_run(summary.status, &waiter), summary.error.clone()),
                    Err(error) => (UiScriptRunStatus::Failed, Some(error.to_string())),
                };
                shell.finish_script_run(&session_for_queue, &run_id, status, error, cx);
                let row = shell
                    .side_panel_state
                    .scripts
                    .runs
                    .iter_mut()
                    .find(|r| r.id == run_id);
                let Some(row) = row else {
                    return;
                };
                match summary {
                    Ok(summary) => {
                        sync_script_run_item(row, status, &summary, &activity);
                    }
                    Err(error) => {
                        row.status = UiScriptRunStatus::Failed;
                        let msg = error.to_string();
                        row.error = Some(msg.clone());
                        row.output_preview = msg;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(run)
    }

    pub(super) fn refresh_fresh_shell_hosts(&mut self) {
        let Some(vault) = self.vault_runtime.as_ref() else { return };
        let snippets = vault.payload().snippets.clone();
        let mut fresh = std::collections::HashSet::new();
        for host in &vault.payload().hosts {
            if netcatty_domain::host_connect_scripts::should_use_fresh_ssh_connection_for_automation(
                netcatty_domain::host_connect_scripts::FreshSshAutomation {
                    host,
                    snippets: &snippets,
                    vault_initialized: true,
                    has_pending_script: false,
                    connect_automation_consumed: false,
                },
            ) {
                fresh.insert(host.hostname.clone());
            }
        }
        self.workspace_controller.sessions.set_fresh_shell_hosts(fresh);
    }

    pub(super) fn run_connect_scripts_for_session(&mut self, session_id: &str, host_id: Option<&str>, cx: &mut Context<Self>) {
        let Some(host_id) = host_id else { return };
        let Some(vault) = self.vault_runtime.as_ref() else { return };
        let Some(host) = vault.find_domain_host(host_id).cloned() else { return };
        let snippets = vault.payload().snippets.clone();
        self.script_triggers.bind_output_triggers(session_id, output_trigger_bindings(&host, &snippets));
        if netcatty_domain::host_connect_scripts::has_unresolved_connect_script_bindings(&host, &snippets) {
            return;
        }
        let scripts = netcatty_domain::host_connect_scripts::resolve_connect_scripts_for_host(&host, &snippets);
        let ids: Vec<String> = scripts.iter().map(|script| script.id.clone()).collect();
        self.script_triggers.queue_connect_scripts(session_id, ids);
        self.continue_connect_scripts(session_id, cx);
        self.refresh_fresh_shell_hosts();
    }

    pub(super) fn continue_connect_scripts(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let Some(script_id) = self.script_triggers.pop_connect_script(session_id) else { return };
        let Some(vault) = self.vault_runtime.as_ref() else { return };
        let Some(script) = vault.payload().snippets.iter().find(|snippet| snippet.id == script_id).cloned() else { return };
        match self.start_automatic_script(session_id, &script, cx) {
            Ok(handle) => {
                self.connect_runs.insert(session_id.to_owned(), handle.run_id().to_owned());
            }
            Err(error) => {
                self.script_triggers.queue_connect_scripts(session_id, Vec::new());
                toast_error(error, None);
            }
        }
    }

    /// Stops the connect-script run this session owns and drops its pending queue. Other runs
    /// on the session and other sessions are left running.
    pub(super) fn stop_connect_run_for_session(&mut self, session_id: &str) {
        self.script_triggers.queue_connect_scripts(session_id, Vec::new());
        if let Some(run_id) = self.connect_runs.remove(session_id) {
            if let Some(handle) = self.active_script_handles.get(&run_id) {
                handle.stop();
            }
        }
    }

    fn finish_script_run(
        &mut self,
        session_id: &str,
        run_id: &str,
        status: UiScriptRunStatus,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let other_run_active = self.side_panel_state.scripts.runs.iter().any(|row| {
            row.session_id == session_id
                && row.id != run_id
                && matches!(row.status, UiScriptRunStatus::Running | UiScriptRunStatus::Paused)
        });
        self.script_triggers.set_session_run_active(session_id, other_run_active);
        if self.connect_runs.get(session_id).map(String::as_str) != Some(run_id) {
            return;
        }
        self.connect_runs.remove(session_id);
        match status {
            UiScriptRunStatus::Completed => self.continue_connect_scripts(session_id, cx),
            UiScriptRunStatus::Failed => {
                self.script_triggers.queue_connect_scripts(session_id, Vec::new());
                toast_error(error.unwrap_or_else(|| "Script failed".into()), None);
            }
            UiScriptRunStatus::Stopped | UiScriptRunStatus::Running | UiScriptRunStatus::Paused => {
                self.script_triggers.queue_connect_scripts(session_id, Vec::new());
            }
        }
    }

    /// One bounded flush of the session's deferred output scanner. Returns true when queued work
    /// remains and the caller must flush again after `OUTPUT_TRIGGER_SCAN_DELAY`.
    pub(super) fn flush_output_triggers(&mut self, session_id: &str, cx: &mut Context<Self>) -> bool {
        let flush = self.script_triggers.flush_output(session_id);
        if let Some(binding) = flush.binding {
            self.run_output_trigger(session_id, &binding.script_id, cx);
        }
        flush.more
    }

    pub(super) fn run_output_trigger(&mut self, session_id: &str, script_id: &str, cx: &mut Context<Self>) {
        let Some(script) = self
            .vault_runtime
            .as_ref()
            .and_then(|vault| vault.payload().snippets.iter().find(|snippet| snippet.id == script_id))
            .cloned()
        else {
            return;
        };
        let _ = self.start_automatic_script(session_id, &script, cx);
    }
}

/// `hasApplicableOutputTriggerSnippet` / `useOutputTriggers`: enabled `onOutput` scripts with a
/// pattern that apply to this host. Invalid patterns are dropped when the engine compiles them.
fn output_trigger_bindings(
    host: &netcatty_domain::models::Host,
    snippets: &[netcatty_domain::models::Snippet],
) -> Vec<netcatty_transport::script_runner::ScriptTriggerBinding> {
    use netcatty_domain::models::SnippetKind;
    use netcatty_transport::script_runner::{ScriptTriggerBinding, ScriptTriggerKind};
    snippets
        .iter()
        .filter(|snippet| snippet.kind == Some(SnippetKind::Script) && !snippet.id.is_empty())
        .filter_map(|snippet| {
            let pattern = snippet.trigger_pattern.as_deref().filter(|pattern| !pattern.is_empty())?;
            netcatty_domain::snippet_targets::snippet_applies_to_output_trigger(
                snippet,
                Some((host.id.as_str(), host.group.as_deref())),
            )
            .then(|| ScriptTriggerBinding {
                id: snippet.id.clone(),
                script_id: snippet.id.clone(),
                script_label: snippet.label.clone(),
                language: ScriptLanguage::JavaScript,
                source: String::new(),
                host_id: None,
                kind: ScriptTriggerKind::OnOutput { pattern: pattern.to_owned() },
                cooldown_ms: 0,
                enabled: true,
            })
        })
        .collect()
}

impl UiScriptRunStatus {
    pub(super) fn from_run(status: TransportScriptRunStatus, run: &ScriptRunHandle) -> Self {
        match status {
            TransportScriptRunStatus::Running => Self::Running,
            TransportScriptRunStatus::Paused => Self::Paused,
            TransportScriptRunStatus::Completed => Self::Completed,
            TransportScriptRunStatus::Failed if run.was_stopped() => Self::Stopped,
            TransportScriptRunStatus::Cancelled => Self::Stopped,
            TransportScriptRunStatus::Failed => Self::Failed,
        }
    }
}

fn sync_script_run_item(
    row: &mut crate::chrome::side_panel::state::ScriptRunItem,
    status: UiScriptRunStatus,
    summary: &netcatty_transport::script_runner::ScriptRunSummary,
    activity: &netcatty_transport::script_runner::ScriptActivity,
) {
    row.status = status;
    row.started_at = summary.started_at;
    row.ended_at = summary.ended_at;
    row.operations = activity.operations;
    row.activity_label = activity.label.clone();
    row.progress = activity.progress.as_ref().map(|p| {
        (
            p.label.clone(),
            p.current.round().max(0.) as u64,
            p.total.round().max(0.) as u64,
        )
    });
    row.waiting_for = activity.waiting_for.clone();
    row.error = summary.error.clone().filter(|_| status == UiScriptRunStatus::Failed);
    row.logs = summary.logs.iter().map(|l| l.message.clone()).collect();
    let end = summary.ended_at.unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    row.elapsed = format!(
        "{:.1}s",
        end.saturating_sub(summary.started_at) as f64 / 1000.
    );
    row.output_preview = summary
        .logs
        .iter()
        .rev()
        .take(8)
        .rev()
        .map(|l| l.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "compose_snippets_tests.rs"]
mod tests;
