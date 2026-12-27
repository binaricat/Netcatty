//! Async marketplace catalog fetching, README loading, real update checking,
//! two-step GitHub download-and-inspect review flow, source provenance tracking,
//! and local plugin log controls.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use gpui_kit::*;
use netcatty_domain::plugin_market::{
    CatalogEntry, GitHubInstallPreview, InstalledPluginSource,
    OFFICIAL_SOURCE_ID, PluginUpdateCandidate, PluginUpdateCheckSummary,
    compute_plugin_updates, official_catalog,
};
use netcatty_transport::plugin_host::audit_log::PluginLogStatus;
use netcatty_transport::plugin_host::download::{
    RemoteCatalogResult, RemoteCatalogSource, download_package_file, fetch_catalog_readme, fetch_remote_catalog,
    prepare_github_install_review,
};

use super::{LocalPluginItem, PluginsSubView, SettingsWindowView};
use crate::tokio_bridge::TokioRuntime;

#[derive(Clone, Debug)]
pub struct RemoteCatalogState {
    pub entries: Vec<CatalogEntry>,
    pub loading: bool,
    pub loaded_once: bool,
    pub source: RemoteCatalogSource,
    pub error: Option<String>,
}

impl Default for RemoteCatalogState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            loading: false,
            loaded_once: false,
            source: RemoteCatalogSource::OfflineFallback,
            error: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadmeFetchState {
    Loading,
    Loaded(String),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingThirdPartyInstall {
    pub entry: Box<CatalogEntry>,
    pub source_id: String,
    pub source_name: String,
    pub source_origin: String,
    pub is_update: bool,
}

#[derive(Clone, Debug)]
pub struct PluginMarketUiState {
    pub official_catalog: RemoteCatalogState,
    pub third_party_catalogs: BTreeMap<String, RemoteCatalogState>,
    pub selected_installed_plugin_id: Option<String>,
    pub installed_source_filter: String,
    pub status_info_open: bool,
    pub selected_third_party_source_id: Option<String>,
    pub third_party_manager_open: bool,
    pub third_party_add_error: Option<String>,
    pub third_party_removing_idx: Option<usize>,
    pub third_party_disable_on_remove: bool,
    pub detail_source_id: String,
    pub readme_cache: BTreeMap<String, ReadmeFetchState>,
    pub confirm_third_party_install: Option<PendingThirdPartyInstall>,
    pub installing_plugin_id: Option<String>,
    pub update_check_busy: bool,
    pub update_check_summary: Option<PluginUpdateCheckSummary>,
    pub update_check_error: Option<String>,
    pub expanded_audit_plugins: BTreeSet<String>,
    pub github_preview: Option<GitHubInstallPreview>,
    pub github_preparing: bool,
    pub log_status: Option<PluginLogStatus>,
}

impl Default for PluginMarketUiState {
    fn default() -> Self {
        Self {
            official_catalog: RemoteCatalogState {
                entries: official_catalog().unwrap_or_default(),
                loading: false,
                loaded_once: false,
                source: RemoteCatalogSource::OfflineFallback,
                error: None,
            },
            third_party_catalogs: BTreeMap::new(),
            selected_installed_plugin_id: None,
            installed_source_filter: String::new(),
            status_info_open: false,
            selected_third_party_source_id: None,
            third_party_manager_open: false,
            third_party_add_error: None,
            third_party_removing_idx: None,
            third_party_disable_on_remove: false,
            detail_source_id: OFFICIAL_SOURCE_ID.to_owned(),
            readme_cache: BTreeMap::new(),
            confirm_third_party_install: None,
            installing_plugin_id: None,
            update_check_busy: false,
            update_check_summary: None,
            update_check_error: None,
            expanded_audit_plugins: BTreeSet::new(),
            github_preview: None,
            github_preparing: false,
            log_status: None,
        }
    }
}

pub(super) fn readme_key(source_id: &str, entry: &CatalogEntry) -> String {
    let digest = entry
        .delivery_readme
        .as_ref()
        .map(|r| r.sha256.as_str())
        .unwrap_or_default();
    format!(
        "{source_id}:{}@{}:{}:{}:{digest}",
        entry.id, entry.version, entry.repository, entry.commit
    )
}

impl SettingsWindowView {
    pub(crate) fn refresh_plugin_logs(&mut self) {
        let Some(sp) = self.sidepanel_controller.clone() else {
            return;
        };
        let service = sp.plugin_host_service();
        let debug_logs = self.state.plugin_debug_logs;
        let log_level = self.state.plugin_log_level;
        service.configure_logging(debug_logs, log_level);
        self.state.plugin_market.log_status = Some(service.log_status());
    }

    pub(crate) fn apply_plugin_logging_config(&mut self, cx: &mut Context<Self>) {
        self.refresh_plugin_logs();
        self.persist_settings(&*cx);
        cx.notify();
    }

    pub(crate) fn clear_plugin_logs(&mut self, cx: &mut Context<Self>) {
        let Some(sp) = self.sidepanel_controller.clone() else {
            return;
        };
        let service = sp.plugin_host_service();
        let job = TokioRuntime::spawn(cx, async move { service.clear_plugin_logs() });
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let res = job.await;
            let _ = view.update(cx, |this, cx| {
                match res {
                    Ok(Ok(status)) => {
                        this.state.plugin_market.log_status = Some(status);
                        this.state.plugin_import_status =
                            Some("Cleared local plugin log files.".into());
                    }
                    Ok(Err(err)) => {
                        this.state.plugin_import_status =
                            Some(format!("Failed to clear plugin logs: {err}"));
                    }
                    Err(err) => {
                        this.state.plugin_import_status =
                            Some(format!("Failed to clear plugin logs: {err}"));
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn open_plugin_logs_folder(&mut self, cx: &mut Context<Self>) {
        let Some(sp) = &self.sidepanel_controller else {
            return;
        };
        let dir = sp.plugin_host_service().log_status().directory;
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(&dir).spawn();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
        cx.notify();
    }

    pub(crate) fn ensure_catalog_loaded(
        &mut self,
        source_id: &str,
        origin: &str,
        is_official: bool,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let state = if is_official {
            &mut self.state.plugin_market.official_catalog
        } else {
            self.state
                .plugin_market
                .third_party_catalogs
                .entry(source_id.to_owned())
                .or_default()
        };
        if state.loading || (state.loaded_once && !force) {
            return;
        }
        state.loading = true;
        state.error = None;
        cx.notify();

        let sid = source_id.to_owned();
        let origin_owned = origin.to_owned();
        let job =
            TokioRuntime::spawn(cx, async move { fetch_remote_catalog(&origin_owned, is_official).await });
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let res = job.await;
            let _ = view.update(cx, |this, cx| {
                let target = if is_official {
                    &mut this.state.plugin_market.official_catalog
                } else {
                    this.state
                        .plugin_market
                        .third_party_catalogs
                        .entry(sid.clone())
                        .or_default()
                };
                target.loading = false;
                target.loaded_once = true;
                match res {
                    Ok(fetched) => {
                        target.entries = fetched.entries;
                        target.source = fetched.source;
                        target.error = fetched.error;
                    }
                    Err(err) => {
                        target.source = RemoteCatalogSource::OfflineFallback;
                        target.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn fetch_readme_for_entry(
        &mut self,
        entry: CatalogEntry,
        source_id: String,
        origin: String,
        is_official: bool,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let cache_key = readme_key(&source_id, &entry);
        if !force {
            if let Some(existing) = self.state.plugin_market.readme_cache.get(&cache_key) {
                if matches!(existing, ReadmeFetchState::Loading | ReadmeFetchState::Loaded(_)) {
                    return;
                }
            }
        }
        // Only one detail pane exists. Discard its old README and ignore late
        // responses instead of retaining every document for the window lifetime.
        self.state.plugin_market.readme_cache.clear();
        self.state
            .plugin_market
            .readme_cache
            .insert(cache_key.clone(), ReadmeFetchState::Loading);
        cx.notify();

        let job = TokioRuntime::spawn(cx, async move {
            fetch_catalog_readme(&entry, &origin, is_official).await
        });
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let res = job.await;
            let _ = view.update(cx, |this, cx| {
                let next = match res {
                    Ok(Ok(md)) => ReadmeFetchState::Loaded(md),
                    Ok(Err(err)) => ReadmeFetchState::Error(err),
                    Err(err) => ReadmeFetchState::Error(err.to_string()),
                };
                if let Some(current) = this.state.plugin_market.readme_cache.get_mut(&cache_key) {
                    *current = next;
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn active_catalog_entry(
        &self,
        source: &InstalledPluginSource,
        plugin_id: &str,
    ) -> Option<&CatalogEntry> {
        if !source.active_catalog(&self.state.plugin_sources) {
            return None;
        }
        let market = &self.state.plugin_market;
        let catalog = if source.id == OFFICIAL_SOURCE_ID {
            &market.official_catalog
        } else {
            market.third_party_catalogs.get(&source.id)?
        };
        if catalog.source != RemoteCatalogSource::Registry
            || catalog.error.is_some()
            || catalog.loading
        {
            return None;
        }
        catalog.entries.iter().find(|e| e.id == plugin_id)
    }

    pub(super) fn current_plugin_update(
        &self,
        plugin: &LocalPluginItem,
    ) -> Option<&PluginUpdateCandidate> {
        let market = &self.state.plugin_market;
        let source = &plugin.source;
        let entry = self.active_catalog_entry(source, &plugin.id)?;
        market
            .update_check_summary
            .as_ref()?
            .updates
            .iter()
            .find(|candidate| candidate.matches(entry, &plugin.version, source))
    }

    pub(crate) fn install_catalog_entry(
        &mut self,
        entry: CatalogEntry,
        source: InstalledPluginSource,
        was_enabled: bool,
        cx: &mut Context<Self>,
    ) {
        // Recheck a previously rendered button or confirmation against the
        // current package, catalog and enabled sources before downloading.
        let installed = self.state.plugins.iter().find(|p| p.id == entry.id);
        if self.active_catalog_entry(&source, &entry.id) != Some(&entry)
            || installed.is_some_and(|p| {
                p.source.catalog_id() != Some(source.id.as_str())
                    || !netcatty_domain::plugin_market::semver_gt(&entry.version, &p.version)
            })
        {
            return;
        }
        let Some(allowed_origin) = source.origin.clone() else {
            return;
        };
        let Some(artifact) = entry.artifact.clone() else {
            return;
        };
        let Some(sp) = self.sidepanel_controller.clone() else {
            self.state.plugin_import_status = Some("Plugin host runtime is unavailable.".into());
            cx.notify();
            return;
        };
        if self.state.plugin_market.installing_plugin_id.is_some() {
            return;
        }
        let previous = installed.map(|p| p.archive_sha256.clone());
        self.state.plugin_market.installing_plugin_id = Some(entry.id.clone());
        self.state.plugin_import_status = Some(format!("Downloading {} v{}…", entry.name, entry.version));
        cx.notify();

        let progress = Arc::new(AtomicU8::new(0));
        let job = TokioRuntime::spawn(cx, async move {
            // A published release may have been withdrawn or replaced since
            // opening the details pane or checking for updates.
            let catalog =
                fetch_remote_catalog(&allowed_origin, source.id == OFFICIAL_SOURCE_ID).await;
            if !allows_install(&catalog, &entry) {
                return Err(
                    "The catalog changed or is offline. Refresh and review the package again."
                        .to_string(),
                );
            }
            drop(catalog);
            let host = sp.plugin_host_service();
            std::fs::create_dir_all(host.plugins_root()).map_err(|e| e.to_string())?;
            let stage = tempfile::Builder::new()
                .prefix(".catalog-")
                .tempdir_in(host.plugins_root())
                .map_err(|e| e.to_string())?;
            let dest = stage.path().join("package.ncpkg");
            download_package_file(
                artifact.url,
                dest.clone(),
                0,
                Some(artifact.sha256),
                true,
                Some(allowed_origin),
                progress,
            )
            .await?;
            Ok::<_, String>((stage, sp, source, entry))
        });

        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let res = async {
                let (stage, sp, source, entry) = job.await.map_err(|err| err.to_string())??;
                // A pending download cannot override a later uninstall, source
                // removal, disabled source or replacement from another window.
                let publish = view
                    .update(cx, |this, cx| {
                        let current = this.state.plugins.iter().find(|p| p.id == entry.id);
                        if this.active_catalog_entry(&source, &entry.id) != Some(&entry)
                            || current.map(|p| &p.archive_sha256) != previous.as_ref()
                            || this.pending_plugin_ids.contains(&entry.id)
                        {
                            return None;
                        }
                        let enable = was_enabled && current.is_some_and(|p| p.enabled);
                        Some(TokioRuntime::spawn(cx, async move {
                            let manifest = sp
                                .plugin_host_service()
                                .install_catalog_package(
                                    &stage.path().join("package.ncpkg"),
                                    source,
                                    entry,
                                )
                                .await
                                .map_err(|err| err.to_string())?;
                            if enable {
                                sp.set_plugin_enabled(&manifest.id, true)
                                    .await
                                    .map_err(|err| err.to_string())?;
                            }
                            Ok::<_, String>(manifest)
                        }))
                    })
                    .map_err(|err| err.to_string())?
                    .ok_or_else(|| {
                        "The source or installation changed while downloading.".to_string()
                    })?;
                publish.await.map_err(|err| err.to_string())?
            }
            .await;
            let _ = view.update(cx, |this, cx| {
                this.state.plugin_market.installing_plugin_id = None;
                this.state.plugin_market.confirm_third_party_install = None;
                match res {
                    Ok(manifest) => {
                        this.state.plugin_import_status =
                            Some(format!("Installed {} v{}", manifest.name, manifest.version));
                        if let Some(summary) = &mut this.state.plugin_market.update_check_summary {
                            summary.updates.retain(|u| u.plugin_id != manifest.id);
                        }
                        this.refresh_installed_plugins(cx);
                    }
                    Err(err) => {
                        this.state.plugin_import_status =
                            Some(format!("Install failed: {err}"));
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn check_for_plugin_updates(&mut self, cx: &mut Context<Self>) {
        if self.state.plugin_market.update_check_busy {
            return;
        }
        self.state.plugin_market.update_check_busy = true;
        self.state.plugin_market.update_check_error = None;
        cx.notify();

        let mut installations = BTreeMap::new();
        let mut targets = BTreeMap::new();
        for plugin in &self.state.plugins {
            let Some((id, origin)) = plugin
                .source
                .update_target(&plugin.version, &self.state.plugin_sources)
            else {
                continue;
            };
            targets.insert(id, origin);
            installations.insert(
                plugin.id.clone(),
                (
                    plugin.version.clone(),
                    plugin.archive_sha256.clone(),
                    plugin.source.clone(),
                ),
            );
        }

        let job = TokioRuntime::spawn(cx, async move {
            let mut results = BTreeMap::new();
            for (id, origin) in targets {
                let fetched = fetch_remote_catalog(&origin, id == OFFICIAL_SOURCE_ID).await;
                results.insert(id, fetched);
            }
            results
        });

        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let res = job.await;
            let _ = view.update(cx, |this, cx| {
                this.state.plugin_market.update_check_busy = false;
                match res {
                    Ok(results) => {
                        // A source may have been revoked or a package replaced while offline.
                        let current: Vec<_> = this
                            .state
                            .plugins
                            .iter()
                            .map(|p| {
                                let source = installations
                                    .remove(&p.id)
                                    .filter(|(version, digest, source)| {
                                        version == &p.version
                                            && digest == &p.archive_sha256
                                            && source == &p.source
                                            && source.active_catalog(&this.state.plugin_sources)
                                    })
                                    .map(|(_, _, source)| source);
                                (p.id.clone(), p.version.clone(), source)
                            })
                            .collect();
                        let mut catalogs = BTreeMap::new();
                        let mut failed_sources = 0;
                        for (sid, fetched) in results {
                            if !current
                                .iter()
                                .any(|(_, _, s)| s.as_ref().is_some_and(|src| src.id == sid))
                            {
                                continue;
                            }
                            if fetched.source == RemoteCatalogSource::Registry
                                && fetched.error.is_none()
                            {
                                catalogs.insert(sid.clone(), fetched.entries.clone());
                            } else {
                                failed_sources += 1;
                            }
                            let market = &mut this.state.plugin_market;
                            let entry = if sid == OFFICIAL_SOURCE_ID {
                                &mut market.official_catalog
                            } else {
                                market.third_party_catalogs.entry(sid).or_default()
                            };
                            entry.entries = fetched.entries;
                            entry.source = fetched.source;
                            entry.error = fetched.error;
                            entry.loaded_once = true;
                        }
                        this.state.plugin_market.update_check_summary =
                            Some(compute_plugin_updates(&current, &catalogs, failed_sources));
                    }
                    Err(err) => {
                        this.state.plugin_market.update_check_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn install_plugin_update(
        &mut self,
        candidate: PluginUpdateCandidate,
        was_enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(plugin) = self
            .state
            .plugins
            .iter()
            .find(|p| p.id == candidate.plugin_id)
        else {
            return;
        };
        if self.current_plugin_update(plugin) != Some(&candidate) {
            return;
        }
        let source = &plugin.source;
        if let Some(entry) = self.active_catalog_entry(source, &plugin.id) {
            self.install_catalog_entry(entry.clone(), source.clone(), was_enabled, cx);
        }
    }

    /// Step 1 of two-step GitHub install: download & inspect manifest + permissions
    /// WITHOUT installing.
    pub(crate) fn prepare_github_review(&mut self, raw_repo: String, cx: &mut Context<Self>) {
        if self.state.plugin_market.github_preparing {
            return;
        }
        self.discard_github_review_file_only();
        self.state.github_install_input = raw_repo.clone();
        self.state.github_install_error = None;
        self.state.github_install_accepted = false;
        self.state.plugin_market.github_preparing = true;
        self.state.github_download_percent = Some(0);
        self.state.github_download_epoch = self.state.github_download_epoch.wrapping_add(1);
        let epoch = self.state.github_download_epoch;
        cx.notify();

        let progress = Arc::new(AtomicU8::new(0));
        let progress_worker = progress.clone();
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let finished_worker = finished.clone();
        let staging_dir = std::env::temp_dir().join("netcatty-github-review");

        let worker = TokioRuntime::spawn(cx, async move {
            let res =
                prepare_github_install_review(&raw_repo, staging_dir, progress_worker).await;
            finished_worker.store(true, Ordering::Release);
            res
        });

        let bridge = cx.spawn(async move |view, cx| {
            while !finished.load(Ordering::Acquire) {
                let pct = progress.load(Ordering::Relaxed);
                let _ = view.update(cx, |this, cx| {
                    if this.state.github_download_epoch == epoch {
                        this.state.github_download_percent = Some(pct);
                        cx.notify();
                    }
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
            }
            let joined = worker.await;
            let _ = view.update(cx, |this, cx| {
                if this.state.github_download_epoch != epoch {
                    if let Ok(Ok(preview)) = joined {
                        let _ = std::fs::remove_file(&preview.staged_path);
                    }
                    return;
                }
                this.state.plugin_market.github_preparing = false;
                this.state.github_download_percent = None;
                match joined {
                    Ok(Ok(preview)) => {
                        this.state.plugin_market.github_preview = Some(preview);
                        this.state.github_install_error = None;
                    }
                    Ok(Err(err)) => {
                        this.state.github_install_error = Some(err);
                    }
                    Err(err) => {
                        this.state.github_install_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        });
        self.github_download_task = Some(bridge);
    }

    /// Step 2 of two-step GitHub install: user reviewed manifest & permissions and clicked Install.
    pub(crate) fn confirm_github_review_install(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.state.plugin_market.github_preview.clone() else {
            return;
        };
        if !self.state.github_install_accepted {
            return;
        }
        let Some(sp) = self.sidepanel_controller.clone() else {
            self.state.github_install_error = Some("Plugin host runtime is unavailable.".into());
            cx.notify();
            return;
        };
        self.state.plugin_market.github_preparing = true;
        self.state.github_install_error = None;
        cx.notify();

        let staged = PathBuf::from(&preview.staged_path);
        let job = TokioRuntime::spawn(cx, async move {
            let res = sp
                .plugin_host_service()
                .install_reviewed_github_package(&preview)
                .await
                .map_err(|e| e.to_string());
            let _ = std::fs::remove_file(&staged);
            res
        });

        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let res = job.await;
            let _ = view.update(cx, |this, cx| {
                this.state.plugin_market.github_preparing = false;
                this.state.plugin_market.github_preview = None;
                this.state.github_install_accepted = false;
                match res {
                    Ok(Ok(manifest)) => {
                        this.state.github_install_open = false;
                        this.state.plugin_import_status =
                            Some(format!("Installed {} v{} from GitHub", manifest.name, manifest.version));
                        this.state.plugins_view = PluginsSubView::Installed;
                        this.refresh_installed_plugins(cx);
                    }
                    Ok(Err(err)) => {
                        this.state.github_install_error = Some(format!("Install failed: {err}"));
                    }
                    Err(err) => {
                        this.state.github_install_error = Some(format!("Install task failed: {err}"));
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn discard_github_review_file_only(&mut self) {
        if let Some(preview) = self.state.plugin_market.github_preview.take() {
            let _ = std::fs::remove_file(&preview.staged_path);
        }
    }

    pub(crate) fn disable_plugins_from_source(&mut self, source_id: &str, cx: &mut Context<Self>) {
        let ids: Vec<String> = self
            .state
            .plugins
            .iter()
            .filter(|p| p.enabled && p.source.id == source_id)
            .map(|p| p.id.clone())
            .collect();
        for id in ids {
            self.change_installed_plugin(id, Some(false), cx);
        }
    }
}

pub(crate) fn format_unix_millis(ms: i64) -> String {
    if ms <= 0 {
        return "—".into();
    }
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| ms.to_string())
}

pub(crate) fn format_bytes_short(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn allows_install(catalog: &RemoteCatalogResult, entry: &CatalogEntry) -> bool {
    catalog.source == RemoteCatalogSource::Registry
        && catalog.error.is_none()
        && entry.artifact.is_some()
        && catalog.entries.contains(entry)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn only_an_unchanged_online_release_can_be_installed() {
    let mut catalog = RemoteCatalogResult {
        entries: official_catalog().unwrap(),
        source: RemoteCatalogSource::OfflineFallback,
        error: Some("offline".into()),
    };
    let selected = catalog.entries[0].clone();
    assert!(!allows_install(&catalog, &selected));
    catalog.source = RemoteCatalogSource::Registry;
    assert!(!allows_install(&catalog, &selected));
    catalog.error = None;
    assert!(allows_install(&catalog, &selected));
    catalog.entries[0].artifact.as_mut().unwrap().sha256 = "b".repeat(64);
    assert!(!allows_install(&catalog, &selected));
    catalog.entries.clear();
    assert!(!allows_install(&catalog, &selected));
}
