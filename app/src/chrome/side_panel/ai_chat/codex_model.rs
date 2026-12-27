//! Model-only projection of electron/bridges/ai/codexHelpers.cjs. Auth fields
//! have no role in the picker and never leave the background reader.
use super::*;
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Probe {
    key: Option<(String, PathBuf)>,
    request: Arc<()>,
    pub pending: bool,
    pub locked: Option<String>,
}

impl Probe {
    pub(super) fn locked_for(&self, agent: &str) -> Option<&str> {
        self.key
            .as_ref()
            .filter(|(id, _)| id == agent)
            .and(self.locked.as_deref())
    }
}

#[cfg(test)]
pub(crate) struct FixtureHome(pub PathBuf);
#[cfg(test)]
impl Global for FixtureHome {}

fn config_path(agent: &serde_json::Value, _cx: &App) -> Option<PathBuf> {
    let agent_path = |key: &str| {
        agent["env"][key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    #[cfg(test)]
    if let Some(home) = _cx.try_global::<FixtureHome>() {
        return Some(
            agent_path("CODEX_HOME")
                .or_else(|| agent_path("HOME").map(|p| p.join(".codex")))
                .unwrap_or_else(|| home.0.clone())
                .join("config.toml"),
        );
    }
    let codex = agent_path("CODEX_HOME").or_else(|| {
        std::env::var_os("CODEX_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    });
    let home = codex.or_else(|| {
        agent_path("HOME")
            .or_else(|| agent_path("USERPROFILE"))
            .or_else(dirs::home_dir)
            .map(|p| p.join(".codex"))
    })?;
    Some(home.join("config.toml"))
}

fn model(text: &str) -> Option<String> {
    let mut root = true;
    let mut selected = "";
    let mut name = "";
    let mut tables = Vec::new();
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let mut quote = None;
        let mut escaped = false;
        let mut stop = raw.len();
        for (at, c) in raw.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match quote {
                Some('"') if c == '\\' => escaped = true,
                Some(q) if c == q => quote = None,
                None if c == '\'' || c == '"' => quote = Some(c),
                None if c == '#' => {
                    stop = at;
                    break;
                }
                _ => {}
            }
        }
        let line = raw[..stop].trim();
        if let Some(table) = line.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            root = false;
            if let Some(provider) = table.trim().strip_prefix("model_providers.") {
                tables.push(provider);
            }
        } else if root {
            let Some((key, raw)) = line.split_once('=') else {
                continue;
            };
            let raw = raw.trim();
            let val = raw
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(raw)
                .trim();
            match key.trim() {
                "model" => name = val,
                "model_provider" => selected = val,
                _ => {}
            }
        }
    }
    (!name.is_empty() && !selected.is_empty() && selected != "openai" && tables.contains(&selected))
        .then(|| name.to_owned())
}

pub(super) fn sync(rt: &Arc<Mutex<LiveAiPanelRuntime>>, cx: &mut App) {
    let mut state = rt.lock();
    let id = state.model_pref_scope.clone();
    let cfg = state.external_agent_info.iter().find(|a| a["id"] == id);
    let key = cfg
        .filter(|agent| {
            let field = |k: &str| agent[k].as_str().unwrap_or_default();
            let basename = field("command")
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_lowercase();
            id == "discovered_codex"
                || field("sdkBackend") == "codex"
                || (field("sdkBackend").is_empty() && field("acpCommand") == "codex")
                || basename == "codex"
                || basename.starts_with("codex.")
        })
        .and_then(|agent| config_path(agent, cx))
        .map(|path| (id, path));
    if state.codex_model.key == key {
        return;
    }
    state.codex_model = Probe {
        key: key.clone(),
        ..Default::default()
    };
    let Some((_, path)) = key else { return };
    state.codex_model.pending = true;
    let request = state.codex_model.request.clone();
    drop(state);
    let weak = Arc::downgrade(rt);
    let read = cx.background_executor().spawn(async move {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| model(&text))
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let locked = read.await;
        let _ = cx.update(|cx| {
            if let Some(rt) = weak.upgrade() {
                let mut panel = rt.lock();
                if Arc::ptr_eq(&panel.codex_model.request, &request) {
                    panel.codex_model.pending = false;
                    panel.codex_model.locked = locked;
                    panel.settings_mtime = None;
                    cx.refresh_windows();
                }
            }
        });
    })
    .detach();
}
