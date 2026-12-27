//! Model-only projection of electron/bridges/ai/codexHelpers.cjs. Auth fields
//! have no role in the picker and never leave the background reader.
use super::*;
use std::{
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Probe {
    key: Option<(String, PathBuf, Option<String>)>,
    request: Arc<()>,
    pub pending: bool,
    config: Option<CustomModelConfig>,
}

impl Probe {
    fn config_for(&self, agent: &str) -> Option<&CustomModelConfig> {
        self.key.as_ref().filter(|(id, _, _)| id == agent)?;
        self.config.as_ref()
    }

    pub(super) fn models_for(
        &self,
        agent: &str,
        saved: &str,
    ) -> Option<(Vec<external_models::Preset>, String)> {
        self.config_for(agent).map(|config| config.resolve(saved))
    }

    pub(super) fn restricts_picker(&self, agent: &str) -> bool {
        self.config_for(agent).is_some()
    }

    pub(super) fn permits(&self, agent: &str, model: &str) -> bool {
        if self.pending_for(agent) {
            return false;
        }
        self.config_for(agent)
            .is_none_or(|config| config.rows().contains(&model))
    }

    pub(super) fn pending_for(&self, agent: &str) -> bool {
        self.pending && self.key.as_ref().is_some_and(|(id, _, _)| id == agent)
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

#[derive(Debug, PartialEq, Eq)]
struct CustomModelConfig {
    default_model: String,
    catalog: Vec<String>,
}

impl CustomModelConfig {
    fn confirm_runtime(&mut self, runtime: Option<Vec<String>>) {
        self.catalog = runtime
            .filter(|rows| {
                !rows.is_empty() && rows.iter().all(|model| self.catalog.contains(model))
            })
            .unwrap_or_default();
    }
    fn rows(&self) -> Vec<&str> {
        if self.catalog.is_empty() {
            vec![&self.default_model]
        } else {
            self.catalog.iter().map(String::as_str).collect()
        }
    }

    // Native settings write agentModelMap only on explicit selection. This
    // map is already synced; accept a saved selection only if still visible.
    fn resolve(&self, saved: &str) -> (Vec<external_models::Preset>, String) {
        let rows = self.rows();
        let selected = if rows.contains(&saved) {
            saved
        } else if rows.contains(&self.default_model.as_str()) {
            &self.default_model
        } else {
            // The configured default may be hidden. Never display one model
            // and silently send another.
            rows[0]
        };
        (
            rows.iter()
                .map(|model| external_models::Preset::custom(model))
                .collect(),
            selected.into(),
        )
    }
}

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
const MAX_CATALOG_BYTES: u64 = 32 * 1024 * 1024;

fn read_bounded(path: &Path, limit: u64) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text).ok()?;
    ((text.len() as u64) <= limit).then_some(text)
}

fn visible_catalog(text: &str) -> Option<Vec<String>> {
    let catalog: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in catalog.get("models")?.as_array()? {
        match entry.get("visibility")?.as_str()? {
            "hide" | "none" => continue,
            "list" => {}
            _ => return None,
        }
        let slug = entry.get("slug")?.as_str()?.trim();
        if slug.is_empty() || slug.len() > 512 || slug.chars().any(char::is_control) {
            return None;
        }
        if seen.insert(slug) {
            if models.len() >= 800 {
                return None;
            }
            models.push(slug.to_owned());
        }
    }
    Some(models)
}

fn read_config(path: &Path) -> Option<CustomModelConfig> {
    let text = read_bounded(path, MAX_CONFIG_BYTES)?;
    let cfg = text
        .trim_start_matches('\u{feff}')
        .parse::<toml::Table>()
        .ok()?;
    let provider = cfg.get("model_provider")?.as_str()?.trim();
    let default_model = cfg.get("model")?.as_str()?.trim();
    if provider.is_empty()
        || provider == "openai"
        || default_model.is_empty()
        || !cfg
            .get("model_providers")?
            .as_table()?
            .get(provider)?
            .is_table()
    {
        return None;
    }
    // Codex resolves relative catalog paths against CODEX_HOME (the directory
    // containing config.toml). TOML literal strings retain Windows backslashes.
    let catalog = cfg
        .get("model_catalog_json")
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .and_then(|p| path.parent().map(|home| home.join(p)))
        .and_then(|p| read_bounded(&p, MAX_CATALOG_BYTES))
        .and_then(|raw| visible_catalog(&raw))
        .unwrap_or_default();
    Some(CustomModelConfig {
        default_model: default_model.into(),
        catalog,
    })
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
        .map(|path| {
            let command =
                state
                    .resolve_external_agent_launch(AiAgentKind::Catty)
                    .filter(|launch| {
                        matches!(launch.kind,
                    netcatty_transport::external_agent::ExternalAgentKind::CodexSdk |
                    netcatty_transport::external_agent::ExternalAgentKind::CodexAppServer)
                    })
                    .map(|launch| launch.command);
            (id, path, command)
        });
    if state.codex_model.key == key {
        return;
    }
    state.codex_model = Probe {
        key: key.clone(),
        ..Default::default()
    };
    let Some((_, path, command)) = key else {
        return;
    };
    state.codex_model.pending = true;
    let request = state.codex_model.request.clone();
    drop(state);
    let weak = Arc::downgrade(rt);
    let read = cx
        .background_executor()
        .spawn(async move { read_config(&path) });
    let tokio = crate::tokio_bridge::TokioRuntime::handle(cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut config = read.await;
        if let Some(config) = config.as_mut().filter(|cfg| !cfg.catalog.is_empty()) {
            let response = match command {
                Some(command) => tokio
                    .spawn(async move {
                        let cwd = netcatty_transport::local_pty::netcatty_temp_dir()
                            .join("external-agent-cwd");
                        std::fs::create_dir_all(&cwd).ok()?;
                        netcatty_transport::external_agent::probe_codex_models(&command, &cwd).await
                    })
                    .await
                    .ok()
                    .flatten(),
                None => None,
            };
            config.confirm_runtime(response);
        }
        let _ = cx.update(|cx| {
            if let Some(rt) = weak.upgrade() {
                let mut panel = rt.lock();
                if Arc::ptr_eq(&panel.codex_model.request, &request) {
                    panel.codex_model.pending = false;
                    panel.codex_model.config = config;
                    panel.settings_mtime = None;
                    panel.refresh_providers_from_settings();
                    cx.refresh_windows();
                }
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            r#"model = "deepseek-flash"
model_provider = "custom"
model_catalog_json = 'models.json'
[model_providers.custom]
name = "DeepSeek"
wire_api = "responses"
"#,
        )
        .unwrap();
        (dir, config)
    }

    #[::core::prelude::v1::test]
    fn codex_custom_catalog_preserves_visible_choices_and_send_model() {
        let (dir, config) = fixture();
        std::fs::write(
            dir.path().join("models.json"),
            r#"{"models":[
            {"slug":"deepseek-flash","visibility":"list"},
            {"slug":"deepseek-v4-pro","visibility":"list"},
            {"slug":"hidden","visibility":"hide"},
            {"slug":"deepseek-v4-pro","visibility":"list"}
        ]}"#,
        )
        .unwrap();
        let mut model = read_config(&config).unwrap();
        let runtime = Some(vec!["deepseek-flash".into(), "deepseek-v4-pro".into()]);
        model.confirm_runtime(runtime);
        assert_eq!(model.rows(), ["deepseek-flash", "deepseek-v4-pro"]);
        assert_eq!(model.resolve("").1, "deepseek-flash");
        assert_eq!(model.resolve("deepseek-v4-pro").1, "deepseek-v4-pro");
        assert_eq!(model.resolve("gpt-auto").1, "deepseek-flash");
        assert_eq!(model.resolve("hidden").1, "deepseek-flash");
        let probe = Probe {
            key: Some(("codex".into(), config, None)),
            config: Some(model),
            ..Default::default()
        };
        assert!(probe.permits("codex", "deepseek-v4-pro"));
        assert!(!probe.permits("codex", "gpt-auto"));
        assert!(probe.permits("other-agent", "gpt-auto"));
    }

    #[::core::prelude::v1::test]
    fn codex_catalog_invalid_missing_empty_or_nested_falls_back_to_default() {
        let (dir, config) = fixture();
        assert_eq!(read_config(&config).unwrap().rows(), ["deepseek-flash"]);
        for invalid in [
            "not json",
            r#"{"models":[]}"#,
            r#"{"models":[{"slug":"hidden","visibility":"hide"}]}"#,
            r#"{"models":[{"slug":"bad","visibility":"invalid"}]}"#,
            r#"{"models":[{"visibility":"list"}]}"#,
        ] {
            std::fs::write(dir.path().join("models.json"), invalid).unwrap();
            let model = read_config(&config).unwrap();
            assert_eq!(model.rows(), ["deepseek-flash"], "{invalid}");
            assert_eq!(model.resolve("deepseek-v4-pro").1, "deepseek-flash");
        }
        std::fs::write(
            dir.path().join("models.json"),
            r#"{"models":[{"slug":"other","visibility":"list"}]}"#,
        )
        .unwrap();
        std::fs::write(
            &config,
            r#"model="deepseek-flash"
model_provider="custom"
[model_providers.custom]
model_catalog_json='models.json'
"#,
        )
        .unwrap();
        assert_eq!(read_config(&config).unwrap().rows(), ["deepseek-flash"]);
    }

    #[::core::prelude::v1::test]
    fn codex_catalog_hidden_default_matches_display_and_send_and_reopen_refreshes() {
        let (dir, config) = fixture();
        let catalog = dir.path().join("models.json");
        std::fs::write(&catalog, r#"{"models":[{"slug":"deepseek-flash","visibility":"hide"},{"slug":"deepseek-v4-pro","visibility":"list"}]}"#).unwrap();
        let model = read_config(&config).unwrap();
        assert_eq!(model.resolve("").1, "deepseek-v4-pro");
        assert_eq!(model.resolve("deepseek-flash").1, "deepseek-v4-pro");
        std::fs::write(
            &catalog,
            r#"{"models":[{"slug":"new-model","visibility":"list"}]}"#,
        )
        .unwrap();
        assert_eq!(
            read_config(&config).unwrap().resolve("deepseek-v4-pro").1,
            "new-model"
        );
    }

    #[::core::prelude::v1::test]
    fn codex_catalog_runtime_fallback_cannot_unlock_custom_provider() {
        let (dir, config) = fixture();
        std::fs::write(dir.path().join("models.json"), r#"{"models":[{"slug":"deepseek-flash","visibility":"list"},{"slug":"deepseek-v4-pro","visibility":"list"}]}"#).unwrap();
        for runtime in [
            None,
            Some(vec![]),
            Some(vec!["gpt-5.4".into()]),
            Some(vec!["deepseek-v4-pro".into(), "gpt-5.4".into()]),
        ] {
            let mut model = read_config(&config).unwrap();
            model.confirm_runtime(runtime);
            assert_eq!(model.rows(), ["deepseek-flash"]);
        }
    }

    #[::core::prelude::v1::test]
    fn codex_catalog_real_composer_selection_persists_and_drives_send_model() {
        let (dir, config) = fixture();
        std::fs::write(dir.path().join("models.json"), r#"{"models":[{"slug":"deepseek-flash","visibility":"list"},{"slug":"deepseek-v4-pro","visibility":"list"}]}"#).unwrap();
        let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        settings
            .update_settings(|s| {
                s.ai.extras.insert(
                    "externalAgents".into(),
                    serde_json::json!([{"id":"codex","enabled":true,"sdkBackend":"codex"}]),
                );
                s.ai.extras
                    .insert("defaultAgentId".into(), serde_json::json!("codex"));
            })
            .unwrap();
        let open = || {
            let mut model = read_config(&config).unwrap();
            model.confirm_runtime(Some(vec![
                "deepseek-flash".into(),
                "deepseek-v4-pro".into(),
            ]));
            let mut panel = LiveAiPanelRuntime {
                selected_agent_id: Some("codex".into()),
                settings_dir: Some(dir.path().to_owned()),
                codex_model: Probe {
                    key: Some(("codex".into(), config.clone(), None)),
                    config: Some(model),
                    ..Default::default()
                },
                ..Default::default()
            };
            panel.refresh_providers_from_settings();
            panel
        };
        let mut panel = open();
        assert_eq!(panel.active_model_id(), "deepseek-flash");
        assert_eq!(
            panel
                .external_presets
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["deepseek-flash", "deepseek-v4-pro"]
        );
        panel.select_provider_model(String::new(), "deepseek-v4-pro".into());
        assert_eq!(panel.active_model_id(), "deepseek-v4-pro");
        assert_eq!(
            SettingsRuntime::open_in_dir(dir.path().into())
                .unwrap()
                .settings()
                .ai
                .extras["agentModelMap"]["codex"],
            "deepseek-v4-pro"
        );
        let mut panel = open();
        assert_eq!(panel.active_model_id(), "deepseek-v4-pro");
        panel.select_provider_model(String::new(), "gpt-5.4".into());
        assert_eq!(panel.active_model_id(), "deepseek-v4-pro");
    }
}
