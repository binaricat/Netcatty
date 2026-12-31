use super::*;
use crate::chrome::settings::tab_ai::{self, AiProviderId, FetchedModel};
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    time::Duration,
};

#[derive(Default)]
struct Cache {
    resolved: HashMap<u64, (Instant, Vec<FetchedModel>)>,
    pending: HashMap<u64, Vec<(std::sync::Weak<Mutex<Catalog>>, Arc<()>)>>,
}
impl Global for Cache {}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn discovery_pending(cx: &App) -> bool {
    !cx.global::<Cache>().pending.is_empty()
}

#[derive(Default)]
pub(crate) struct Catalog {
    key: Option<u64>,
    request: Arc<()>,
    pub(crate) loading: bool,
    from_cache: bool,
    pub(super) error: Option<String>,
    pub(super) warning_dismissed: bool,
    rows: Vec<FetchedModel>,
}
impl Catalog {
    pub(super) fn window(&self, id: &str) -> Option<u64> {
        self.rows.iter().find(|m| m.id == id)?.context_window
    }
    pub(super) fn dismiss_warning(&mut self) {
        self.warning_dismissed = true;
    }
    fn apply(&mut self, key: u64, res: Result<Vec<FetchedModel>, String>) {
        if self.key != Some(key) {
            return;
        }
        self.loading = false;
        self.warning_dismissed = false;
        match res {
            Ok(rows) => {
                self.error = None;
                self.rows = rows;
            }
            Err(error) => {
                self.error = Some(error);
                self.rows.clear();
            }
        }
    }
}
fn fingerprint(p: &ProviderConfig, profile: Option<&std::path::Path>) -> u64 {
    let mut h = DefaultHasher::new();
    (
        profile,
        p.id.as_str(),
        p.provider_id,
        p.style,
        p.base_url.as_deref(),
        p.skip_tls_verify,
        p.api_key.as_deref(),
        &p.custom_headers,
    )
        .hash(&mut h);
    h.finish()
}
async fn fetch(
    config: ProviderConfig,
    url: String,
    style: ProviderStyle,
    base: String,
) -> Result<Vec<FetchedModel>, String> {
    let skip_tls = config.tls_exception_base().as_deref() == Some(base.as_str());
    let (api_key, headers) = tokio::task::spawn_blocking(move || {
        let decrypt = |raw: &str| {
            decrypt_secret_field(raw)
                .value
                .ok_or_else(|| "Could not read provider credentials.".to_owned())
        };
        let api_key = config.api_key.as_deref().map(decrypt).transpose()?;
        let mut headers = BTreeMap::new();
        for (k, v) in config.custom_headers.unwrap_or_default() {
            headers.insert(k, decrypt(&v)?);
        }
        Ok::<_, String>((api_key, headers))
    })
    .await
    .map_err(|e| e.to_string())??;
    let headers =
        tab_ai::build_model_discovery_headers(style, api_key.as_deref(), &headers, Some(&base));
    let mut rows = tab_ai::fetch_discovered_models(url, headers, style, skip_tls).await?;
    for row in &mut rows {
        if row.name.as_deref() == Some("") {
            row.name = None;
        }
    }
    rows.sort_by(|a, b| {
        netcatty_domain::collation::compare(
            a.name.as_deref().unwrap_or(&a.id),
            b.name.as_deref().unwrap_or(&b.id),
        )
    });
    let mut merged = Vec::new();
    merge_models(&mut merged, &rows);
    Ok(merged)
}
pub(crate) fn models(
    provider: &ConfiguredProvider,
    profile: Option<&std::path::Path>,
    catalog: &Arc<Mutex<Catalog>>,
    cx: &mut App,
) -> Vec<FetchedModel> {
    let key = fingerprint(&provider.config, profile);
    if !cx.has_global::<Cache>() {
        cx.set_global(Cache::default());
    }
    let start = catalog.lock().key != Some(key);
    if start {
        let cached = cx
            .global::<Cache>()
            .resolved
            .get(&key)
            .filter(|(time, _)| time.elapsed() < Duration::from_secs(300))
            .map(|(_, v)| v.clone());
        {
            *catalog.lock() = Catalog {
                key: Some(key),
                ..Default::default()
            };
        }
        if let Some(rows) = cached {
            let mut catalog = catalog.lock();
            catalog.from_cache = true;
            catalog.apply(key, Ok(rows));
        } else {
            let cfg = &provider.config;
            let preset = provider_preset(cfg.provider_id);
            let style = if preset.fixed_protocol {
                ProviderStyle::OpenAi
            } else {
                resolve_provider_style(cfg.provider_id, cfg.style, None)
            };
            let endpoint = tab_ai::resolve_models_discovery_endpoint(style, None);
            let mut base = cfg
                .base_url
                .clone()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| preset.default_base_url.into());
            if cfg.provider_id == AiProviderId::Ollama {
                base = tab_ai::normalize_ollama_sdk_base_url(&base);
            }
            if let Some(endpoint) = endpoint.filter(|_| {
                !base.is_empty()
                    && (cfg.provider_id == AiProviderId::Ollama
                        || cfg.api_key.as_ref().is_some_and(|s| !s.is_empty()))
            }) {
                let url = tab_ai::build_provider_probe_url(&base, endpoint);
                catalog.lock().loading = true;
                let request = catalog.lock().request.clone();
                let subscribers = cx.global_mut::<Cache>().pending.entry(key).or_default();
                let first = subscribers.is_empty();
                subscribers.push((Arc::downgrade(catalog), request));
                if first {
                    let result = crate::tokio_bridge::TokioRuntime::handle(cx).spawn(fetch(
                        cfg.clone(),
                        url,
                        style,
                        base,
                    ));
                    cx.spawn(async move |cx| {
                        let response = result.await.map_err(|e| e.to_string()).and_then(|r| r);
                        let _ = cx.update(|cx| {
                            let cache = cx.global_mut::<Cache>();
                            if let Ok(rows) = &response {
                                cache
                                    .resolved
                                    .retain(|_, (at, _)| at.elapsed() < Duration::from_secs(300));
                                cache.resolved.insert(key, (Instant::now(), rows.clone()));
                            }
                            for (weak, request) in cache.pending.remove(&key).unwrap_or_default() {
                                if let Some(catalog) = weak.upgrade() {
                                    let mut catalog = catalog.lock();
                                    if Arc::ptr_eq(&catalog.request, &request) {
                                        catalog.apply(key, response.clone());
                                    }
                                }
                            }
                            cx.refresh_windows();
                        });
                    })
                    .detach();
                }
            }
        }
    }
    let catalog = catalog.lock();
    let mut seed = provider.model_list();
    if catalog.from_cache && !catalog.rows.is_empty() {
        // On reopen the hook uses the provider's confirmed catalog. Legacy
        // profiles can also contain model IDs explicitly supplied by the user.
        seed.retain(|id| provider.models.iter().any(|saved| saved.trim() == id));
    } else {
        for id in provider.config.model_defaults() {
            if !seed.contains(&id) {
                seed.push(id);
            }
        }
    }
    let mut rows: Vec<_> = seed
        .into_iter()
        .map(|id| FetchedModel {
            id,
            name: None,
            context_window: None,
        })
        .collect();
    merge_models(&mut rows, &catalog.rows);
    rows
}

/// Preserve the first meaningful display name and context metadata when the
/// provider returns duplicate ids, just like mergeComposerModels.
fn merge_models(rows: &mut Vec<FetchedModel>, extra: &[FetchedModel]) {
    for model in extra {
        let id = model.id.trim();
        if id.is_empty() {
            continue;
        }
        if let Some(existing) = rows.iter_mut().find(|row| row.id == id) {
            if existing
                .name
                .as_deref()
                .is_none_or(|name| name == id || name.is_empty())
            {
                existing.name = model.name.clone().filter(|name| !name.is_empty());
            }
            if existing.context_window.is_none() {
                existing.context_window = model.context_window;
            }
        } else {
            rows.push(FetchedModel {
                id: id.to_owned(),
                name: model.name.clone().filter(|name| !name.is_empty()),
                context_window: model.context_window,
            });
        }
    }
}

/// Clear cached model catalog for `provider` and force a fresh discovery fetch (`06a-049`).
pub(super) fn retry(
    provider: &ConfiguredProvider,
    profile: Option<&std::path::Path>,
    catalog: &Arc<Mutex<Catalog>>,
    cx: &mut App,
) {
    let key = fingerprint(&provider.config, profile);
    if cx.has_global::<Cache>() {
        cx.global_mut::<Cache>().resolved.remove(&key);
    }
    {
        let mut guard = catalog.lock();
        guard.key = None;
        guard.error = None;
        guard.warning_dismissed = false;
    }
    let _ = models(provider, profile, catalog, cx);
}

/// Build the pre-composer `steerWarning` / `modelCatalogWarning` / `modelCatalogLoading` banner
/// (`AIChatPanelContent.tsx:540-571`, `06a-049`).
pub(super) fn render_pre_composer_banner(
    is_catty: bool,
    rt_arc: &Arc<Mutex<LiveAiPanelRuntime>>,
    labels: netcatty_ui::i18n::Messages,
    tokens: &UiTokens,
) -> Option<AnyElement> {
    let (steer_warning, catalog, settings_dir, failed_provider) = {
        let rt = rt_arc.lock();
        // A preview can fail before Catty has any binding. Retry only the
        // configuration that produced the warning, even after the picker closes.
        let guard = rt.catalog.lock();
        let failed = guard.error.as_ref().and_then(|_| rt.providers.iter().find(|p| {
            p.enabled && guard.key == Some(fingerprint(&p.config, rt.settings_dir.as_deref()))
        }));
        (
            rt.reply.steer_warning.clone().map(SharedString::from),
            rt.catalog.clone(),
            rt.settings_dir.clone(),
            failed.cloned(),
        )
    };
    let (model_catalog_warning, model_catalog_warning_dismissed, model_catalog_loading) =
        if is_catty {
            let guard = catalog.lock();
            (
                failed_provider.as_ref().and(guard.error.clone()).map(SharedString::from),
                guard.warning_dismissed,
                guard.loading,
            )
        } else {
            (None, false, false)
        };
    let on_retry: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>> =
        failed_provider.map(|provider| {
            let catalog_retry = catalog.clone();
            let dir_retry = settings_dir.clone();
            let cb: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> =
                Box::new(move |_, _, cx| {
                    retry(&provider, dir_retry.as_deref(), &catalog_retry, cx);
                    cx.refresh_windows();
                });
            cb
        });
    let on_dismiss: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>> = Some({
        let catalog_dismiss = catalog.clone();
        Box::new(move |_, _, cx| {
            catalog_dismiss.lock().dismiss_warning();
            cx.refresh_windows();
        })
    });
    netcatty_chat_ui::ai::ai_pre_composer_banner(
        netcatty_chat_ui::ai::AiPreComposerBannerProps {
            steer_warning,
            model_catalog_warning,
            model_catalog_warning_dismissed,
            model_catalog_loading,
            labels,
            on_model_catalog_retry: on_retry,
            on_model_catalog_dismiss: on_dismiss,
        },
        tokens,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn catalog_warning_dismissal_resets_on_next_apply() {
        let mut catalog = Catalog {
            key: Some(7),
            ..Default::default()
        };
        catalog.apply(7, Err("HTTP 503".into()));
        assert_eq!(catalog.error.as_deref(), Some("HTTP 503"));
        assert!(!catalog.warning_dismissed);

        catalog.dismiss_warning();
        assert!(catalog.warning_dismissed);

        catalog.apply(7, Err("HTTP 502".into()));
        assert_eq!(catalog.error.as_deref(), Some("HTTP 502"));
        assert!(!catalog.warning_dismissed);

        catalog.apply(7, Ok(Vec::new()));
        assert!(catalog.error.is_none());
        assert!(!catalog.warning_dismissed);
    }
}
