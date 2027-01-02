//! External picker only. The Catty provider catalog and custom Codex allowlist
//! have their own lifecycles. Opening a picker never waits for a CLI.
use super::*;
use crate::chrome::settings::tab_ai::claude_config;
use netcatty_transport::external_agent::{ExternalAgentKind, probe_agent_models};
use std::{path::PathBuf, sync::Weak, time::UNIX_EPOCH};

mod store;
use store::*;
#[cfg(test)]
mod tests;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Scope {
    root: PathBuf,
    agent: String,
    backend: String,
    kind: ExternalAgentKind,
    runtime: String,
    command: String,
    version: String,
    cursor_cli: bool,
    revision: Option<uuid::Uuid>,
}

pub(super) fn scope(panel: &LiveAiPanelRuntime) -> Option<Scope> {
    let row = panel.external_agent_info.iter().find(|r| r["id"] == panel.model_pref_scope)?;
    if !panel.agent_eligible(AiAgentKind::Catty) {
        return None;
    }
    let launch = panel.resolve_external_agent_launch(AiAgentKind::Catty)?;
    let backend = row["sdkBackend"].as_str().or_else(||row["acpCommand"].as_str())?;
    let kind = launch.kind;
    if kind == ExternalAgentKind::Acp || (kind == ExternalAgentKind::Cursor && !launch.cursor_cli) {
        return None;
    }
    // Do not execute arbitrary ACP commands or pass configured agent arguments.
    let path = std::path::Path::new(&launch.command);
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    if stem != backend && !agent_discovery::matches_npm_entry(path, backend)
        && !matches!((backend,stem.as_str()),
        ("cursor","cursor-agent"|"agent") | ("mimo","mimocode") | ("agy","antigravity")) {
        return None;
    }
    let root = panel.settings_dir.clone()?;
    let revision = if kind == ExternalAgentKind::ClaudeCode {
        claude_config::for_launch(Some(&root), &launch.agent_id, &launch.command).ok()?.1
    } else {
        None
    };
    Some(Scope {
        root,
        revision,
        agent: launch.agent_id,
        backend: backend.to_owned(),
        kind,
        runtime: launch.runtime_id,
        command: launch.command,
        version: row["cliVersion"].as_str().unwrap_or_default().to_owned(),
        cursor_cli: launch.cursor_cli,
    })
}

#[derive(Default)]
pub(super) struct State {
    scope: Option<Scope>,
    request: Arc<()>,
    entry: Option<Entry>,
    read: bool,
    checked: bool,
    live: bool,
    failure: Option<u64>,
    pub(super) loading: bool,
    pub(super) force: bool,
}

impl State {
    pub(super) fn bind(&mut self, scope: Option<Scope>) {
        if self.scope != scope {
            let force = self.force && self.scope.as_ref().zip(scope.as_ref())
                .is_some_and(|(old, new)| old.agent == new.agent && old.command == new.command);
            *self = Self { scope, force, ..Default::default() };
        }
    }

    pub(super) fn rows(&self) -> &[String] {
        self.entry.as_ref().map(|e| e.models.as_slice()).unwrap_or_default()
    }

    pub(super) fn source(&self) -> &'static str {
        if self.live { "ai.chat.modelCatalogSourceLive" }
        else if self.entry.is_some() { "ai.chat.modelCatalogSourceCachedNoTime" }
        else { "ai.chat.modelCatalogSourcePresets" }
    }

    pub(super) fn enabled(&self) -> bool { self.scope.is_some() }
    pub(super) fn failed(&self) -> bool { self.failure.is_some() }

    fn needs_probe(&self, now: u64) -> bool {
        self.force || (!self.entry.as_ref().is_some_and(|e| e.fresh(now))
            && !self.failure.and_then(|t| now.checked_sub(t)).is_some_and(|age| age < RETRY))
    }

    fn finish(&mut self, probe: bool, entry: Option<Entry>, now: u64) {
        self.loading = false;
        self.read = true;
        if let Some(entry) = entry {
            self.entry = Some(entry);
            self.live = probe;
            self.failure = None;
        } else if probe {
            self.live = false;
            self.failure = Some(now);
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

async fn fetch(scope: Scope, probe: bool) -> Option<Entry> {
    let key = scope.key();
    let file = scope.root.join(CACHE);
    if !probe {
        return load(&file, &key);
    }
    let cwd = netcatty_transport::local_pty::netcatty_temp_dir().join("external-agent-cwd");
    std::fs::create_dir_all(&cwd).ok()?;
    let options = if scope.kind == ExternalAgentKind::ClaudeCode {
        let (options, revision) = claude_config::for_launch(Some(&scope.root), &scope.agent, &scope.command).ok()?;
        if revision != scope.revision { return None; }
        options
    } else {
        Default::default()
    };
    let mut models = probe_agent_models(scope.kind, &scope.command, &cwd, &options).await?;
    if !valid(&models) { return None; }
    let mut seen = std::collections::HashSet::new();
    models.retain(|id| seen.insert(id.clone()));
    let entry = Entry { models, fetched_at: now() };
    let _ = save(&file, &key, &entry);
    Some(entry)
}

type Listener = (Weak<Mutex<LiveAiPanelRuntime>>, Arc<()>);
#[derive(Default)]
struct Pending(HashMap<(Scope, bool), Vec<Listener>>);
impl Global for Pending {}

pub(super) fn sync(rt: &Arc<Mutex<LiveAiPanelRuntime>>, cx: &mut App) {
    let mut panel = rt.lock();
    let id = &panel.model_pref_scope;
    if panel.codex_model.pending_for(id) || panel.codex_model.restricts_picker(id) { return; }
    let open = panel.active_popover == Some(ActivePopover::Model);
    let state = &mut panel.harness_catalog;
    if !open { state.checked = false; }
    if state.loading || !state.enabled() || crate::upgrade_pending() { return; }
    // Hydrate before any probe so even a slow or failed CLI leaves a usable list.
    let probe = state.read;
    if probe {
        if !open || (state.checked && !state.force) { return; }
        state.checked = true;
        if !state.needs_probe(now()) { return; }
        state.force = false;
    }
    let Some(scope) = state.scope.clone() else { return; };
    state.loading = true;
    let listener = (Arc::downgrade(rt), state.request.clone());
    drop(panel);
    if !cx.has_global::<Pending>() { cx.set_global(Pending::default()); }
    let key = (scope.clone(), probe);
    let waiting = cx.global_mut::<Pending>().0.entry(key.clone()).or_default();
    waiting.push(listener);
    if waiting.len() > 1 { return; }
    let worker = crate::tokio_bridge::TokioRuntime::handle(cx).spawn(fetch(scope, probe));
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = worker.await.ok().flatten();
        let _ = cx.update(|cx| {
            let waiting = cx.global_mut::<Pending>().0.remove(&key).unwrap_or_default();
            for (weak, request) in waiting {
                let Some(rt) = weak.upgrade() else { continue; };
                let mut panel = rt.lock();
                if Arc::ptr_eq(&request, &panel.harness_catalog.request) {
                    panel.harness_catalog.finish(probe, result.clone(), now());
                    panel.settings_mtime = None;
                    panel.refresh_providers_from_settings();
                }
            }
            cx.refresh_windows();
        });
    }).detach();
}
