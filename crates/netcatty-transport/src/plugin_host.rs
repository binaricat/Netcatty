//! Isolated `.ncpkg` Plugin Host runtime implementing `PluginHostService`:
//! - ZIP `.ncpkg` validation, private staging extraction, and atomic install publish
//! - Explicit `PluginPermission` enforcement per RPC method
//! - Per-RPC deadline (`tokio::time::timeout`) + `CancellationToken` propagation (#15 #15)
//! - HostViewSession owns validated frames and closes its stream on release

use std::collections::{HashMap, HashSet};
use std::future::Future;
pub mod ai_broker;
pub use qjs::{register_canvas_fonts, SidebarTools};
pub mod audit_log;
mod bindings;
mod file_handles;
pub use file_handles::{FilePicker, PluginFiles};
pub mod byte_streams;
pub mod context_keys;
mod commands;
mod providers;
mod leases;
pub use leases::CredentialLeases;
pub use providers::{HostImporter, HostProvider, PluginSyncSession, PluginSyncObject};
mod sync_credentials;
pub use sync_credentials::StagedSyncCredentials;
pub use commands::{HostCommandBinding, HostCommandContribution, HostContributions, HostMenus, CommandSelection};
pub mod download;
mod host_view;
use host_view::placement::{self, Placement};
mod package;
mod permission_db;
mod policy;
mod qjs;
pub use qjs::historical_tool_view;
mod store;
mod thumbnails;
mod artwork;
pub use artwork::rasterize_svg;
pub use bindings::{HostBindings, HostPicker};
pub mod host_sftp;
pub mod monitor;
pub use qjs::{
    ActiveTerminalTarget, CapturedTerminalTarget, MAX_SELECTION_TEXT_BYTES, PluginRequest,
    SELECTED_CONTEXT_CONTENT_BYTES, SELECTED_CONTEXT_TITLE_MAX_CHARS, SNIPPETS_REPLY_LIMIT,
    SelectedContextAuthority, SelectedContextCandidate, SettingsEditor, TerminalSelectionAuthority,
    validate_selected_context_text,
};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use parking_lot::RwLock;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::traits::PluginHostService;
use crate::types::{
    PluginManifestSummary, PluginPermission, TransportError,
};

pub use host_view::{
    HostViewContribution, HostViewLaunch, HostViewSession,
    HostViewUpdate,
};

pub type PluginRpcHandler = Arc<
    dyn Fn(
            String,
            Value,
            CancellationToken,
        ) -> Pin<Box<dyn Future<Output = Result<Value, TransportError>> + Send>>
        + Send
        + Sync,
>;

/// Commit a preference for an already-validated theme only while its exact package
/// generation is enabled. The callback must not re-enter the plugin store.
pub fn with_active_theme<T>(
    root: &Path,
    plugin_id: &str,
    version: &str,
    digest: &str,
    write: impl FnOnce() -> T,
) -> Result<T, TransportError> {
    let store = store::Store::open(root)?;
    if !store.active_generation(plugin_id, version, digest)? {
        return Err(TransportError::NotFound(
            "Theme is no longer available".into(),
        ));
    }
    Ok(write())
}

fn label<'a>(value: &'a Value, locale: &str) -> Option<&'a str> {
    let base = locale.split_once('-').map_or(locale, |(base, _)| base);
    value.as_str()
        .or_else(|| value[locale].as_str())
        .or_else(|| value[base].as_str())
        .or_else(|| value["en"].as_str())
        .or_else(|| value["default"].as_str())
        .or_else(|| value.as_object()?.values().find_map(Value::as_str))
}

struct InstalledPlugin {
    manifest: PluginManifestSummary,
    digest: String,
    handler: Option<PluginRpcHandler>,
}

/// Immutable declarations for one live UI listing.
pub struct ContributionSource(Vec<(PluginManifestSummary, String)>, thumbnails::MenuImages);

/// Host-isolated plugin runtime manager implementing `PluginHostService`.
pub struct DefaultPluginHostService {
    plugins_root: PathBuf,
    workers: qjs::Pool,
    logger: Arc<audit_log::PluginLogWriter>,
    generation: RwLock<(u64, bool)>,
    invalidated: RwLock<CancellationToken>,
    sync_sessions: parking_lot::Mutex<HashMap<(String, String), std::sync::Weak<tokio::sync::Mutex<()>>>>,
    connection_ids: Arc<parking_lot::Mutex<HashSet<String>>>,
    command_slots: Arc<tokio::sync::Semaphore>,
    rpc_deadline: Duration,
    plugins: Arc<RwLock<HashMap<String, InstalledPlugin>>>,
}

impl DefaultPluginHostService {
    pub fn new(plugins_root: PathBuf) -> Self {
        let logger = Arc::new(audit_log::PluginLogWriter::new(&plugins_root));
        let workers = qjs::Pool::default();
        *workers.plugins_root.lock() = plugins_root.clone();
        *workers.logger.lock() = Some(Arc::clone(&logger));
        if !plugins_root.as_os_str().is_empty() {
            audit_log::load_all_plugin_audits(&plugins_root, &mut workers.policy.panel.write());
        }
        Self {
            plugins_root,
            workers,
            logger,
            generation: RwLock::default(),
            invalidated: RwLock::default(),
            sync_sessions: Default::default(),
            connection_ids: Default::default(),
            command_slots: Arc::new(tokio::sync::Semaphore::new(16)),
            rpc_deadline: Duration::from_secs(15),
            plugins: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Missing or unavailable system protection disables secret access.
    pub fn with_device(mut self, device: Option<Arc<netcatty_domain::storage::Device>>) -> Self {
        self.workers.device = device;
        self
    }

    pub fn plugins_root(&self) -> &Path {
        &self.plugins_root
    }

    pub fn set_tokio_handle(&self, handle: tokio::runtime::Handle) {
        *self.workers.tokio.lock() = Some(handle);
    }

    pub fn byte_streams(&self) -> Arc<byte_streams::ByteStreamBroker> {
        Arc::clone(&self.workers.byte_streams)
    }

    pub fn ai_broker(&self) -> Arc<ai_broker::PluginAiBroker> {
        Arc::clone(&self.workers.ai_broker)
    }

    /// Record one host-side security event for an installed plugin.
    pub fn record_plugin_security_audit(&self, id: &str, action: &str, details: Value) {
        self.workers.policy.record_security_audit(
            &self.plugins_root,
            Some(&self.logger),
            id,
            action,
            details,
        );
    }

    pub fn configure_logging(&self, enabled: bool, level: &str) {
        self.logger.configure(enabled, level);
    }

    pub fn log_status(&self) -> audit_log::PluginLogStatus {
        self.logger.status()
    }

    pub fn clear_plugin_logs(&self) -> Result<audit_log::PluginLogStatus, String> {
        self.logger.clear()
    }

    async fn store_operation<T: Send + 'static>(
        &self,
        action: impl FnOnce(
            &store::Store,
            &mut HashMap<String, InstalledPlugin>,
        ) -> Result<T, TransportError>
        + Send
        + 'static,
    ) -> Result<T, TransportError> {
        let root = self.plugins_root.clone();
        let plugins = self.plugins.clone();
        let policy = self.workers.policy.clone();
        tokio::task::spawn_blocking(move || {
            let store = store::Store::open(&root)?;
            let mut entries = plugins.write();
            let result = action(&store, &mut entries)?;
            for entry in entries.values() {
                let m = &entry.manifest;
                let source = serde_json::from_value(m.extras["installSource"].clone()).map_err(package::invalid)?;
                policy.load_modes(&root, &m.id, &source)?;
                policy.sync(
                    &m.id,
                    &m.version,
                    m.enabled,
                    m.extras.get("declaredPermissions").unwrap_or(&Value::Null),
                );
            }
            Ok(result)
        })
        .await
        .map_err(|e| TransportError::Io(e.to_string()))?
    }

    fn update_entry(
        current: &mut HashMap<String, InstalledPlugin>,
        manifest: PluginManifestSummary,
        digest: String,
    ) {
        if let Some(existing) = current.get_mut(&manifest.id) {
            if existing.digest == digest {
                if !manifest.enabled {
                    existing.handler = None;
                }
                existing.manifest = manifest;
                return;
            }
        }
        current.insert(
            manifest.id.clone(),
            InstalledPlugin {
                manifest,
                digest,
                handler: None,
            },
        );
    }

    pub async fn uninstall_package(
        &self,
        plugin_id: &str,
        clear_private: bool,
    ) -> Result<(), TransportError> {
        let id = plugin_id.to_owned();
        // Cancel pending calls before removing their private directory. Revoke
        // the policy under the same install lock so a reinstall cannot inherit it.
        self.invalidate_plugin(plugin_id);
        let policy = self.workers.policy.clone();
        self.store_operation(move |store, current| {
            store.uninstall(&id, clear_private)?;
            policy.uninstall(&id, clear_private);
            current.remove(&id);
            Ok(())
        })
        .await?;
        self.invalidate_plugin(plugin_id);
        Ok(())
    }

    pub async fn install_official_package(
        &self,
        path: &Path,
    ) -> Result<PluginManifestSummary, TransportError> {
        self.install_package(path, store::Install::Local).await
    }

    pub async fn install_catalog_package(
        &self,
        path: &Path,
        source: netcatty_domain::plugin_market::InstalledPluginSource,
        entry: netcatty_domain::plugin_market::CatalogEntry,
    ) -> Result<PluginManifestSummary, TransportError> {
        self.install_package(path, store::Install::Catalog { source, entry: Box::new(entry) }).await
    }

    pub async fn install_reviewed_github_package(
        &self,
        preview: &netcatty_domain::plugin_market::GitHubInstallPreview,
    ) -> Result<PluginManifestSummary, TransportError> {
        if preview.official_catalog {
            let entry = download::recheck_catalog_review(preview)
                .await
                .map_err(TransportError::Protocol)?;
            return self.install_catalog_package(
                Path::new(&preview.staged_path),
                netcatty_domain::plugin_market::InstalledPluginSource::official(),
                entry,
            ).await;
        }
        self.install_package(Path::new(&preview.staged_path), store::Install::GitHub {
            origin: preview.origin.clone(),
            archive_sha256: preview.archive_sha256.clone(),
        }).await
    }

    async fn install_package(
        &self,
        path: &Path,
        install: store::Install,
    ) -> Result<PluginManifestSummary, TransportError> {
        let path = path.to_owned();
        let manifest = self
            .store_operation(move |store, current| {
                let (manifest, digest) = store.install(&path, &install)?;
                Self::update_entry(current, manifest.clone(), digest);
                Ok(manifest)
            })
            .await?;
        self.invalidate_plugin(&manifest.id);
        Ok(manifest)
    }

    fn runtime_root(&self, plugin_id: &str) -> Result<PathBuf, TransportError> {
        // Commands, views and providers can start before Settings lists packages.
        let store = store::Store::open(&self.plugins_root)?;
        let (digest, archive, source) = store
            .enabled_archive(plugin_id)?
            .ok_or_else(|| TransportError::Protocol("Plugin is not enabled".into()))?;
        self.workers.policy.load_modes(&self.plugins_root, plugin_id, &source)?;
        drop(store);
        let runtime = self.plugins_root.join("runtime-v1").join(plugin_id);
        let root = runtime.join(&digest);
        if !root.is_dir() {
            std::fs::create_dir_all(&runtime)?;
            let staging = tempfile::Builder::new()
                .prefix(".unpack-")
                .tempdir_in(&runtime)?;
            package::unpack(archive, staging.path(), &digest, package::Purpose::Admission)?;
            if let Err(error) = std::fs::rename(staging.path(), &root) {
                if !root.is_dir() {
                    return Err(error.into());
                }
            }
        }
        Ok(root)
    }

    /// Views that enabled browser plugins contribute to the Vault page location.
    pub fn vault_page_views(&self) -> Result<Vec<HostViewContribution>, TransportError> {
        self.host_view_contributions("en").map(|mut views| {
            views.retain(|v| v.location == "vault-page");
            views
        })
    }

    /// A single verified manifest listing feeds all supported surfaces.
    pub fn host_view_contributions(&self, locale: &str) -> Result<Vec<HostViewContribution>, TransportError> {
        Ok(self.host_views_and_palette(locale)?.0)
    }

    /// Evaluate each verified declaration independently for its default
    /// location and the command palette without reading the package twice.
    pub fn host_views_and_palette(
        &self,
        locale: &str,
    ) -> Result<(Vec<HostViewContribution>, Vec<HostViewContribution>), TransportError> {
        let catalog = self.host_contributions(locale)?;
        Ok((catalog.views, catalog.palette))
    }

    pub fn host_contributions(&self, locale: &str) -> Result<HostContributions, TransportError> {
        Ok(self.evaluate_contributions(&self.contribution_source()?, locale))
    }

    /// Keep only declarations, never the installed archive or guest, for a
    /// live UI listing. An explicit rescan always re-verifies the packages.
    pub fn contribution_source(&self) -> Result<ContributionSource, TransportError> {
        let mut images = thumbnails::MenuImages::default();
        let mut summaries = store::Store::open(&self.plugins_root)?.list_inspecting(|m,dir| {
            images.inspect(m,dir);
        })?;
        summaries.retain(|(s, _)| s.enabled && s.extras.get("runtime") == Some(&json!("browser")));
        for (s, _) in &mut summaries {
            s.extras.retain(|k, _| matches!(k.as_str(),
                "requiredFeatures" | "optionalFeatures" | "displayName" | "declaredViews" | "commandContributions"
            ));
        }
        Ok(ContributionSource(summaries, images))
    }

    pub fn evaluate_contributions(&self, source: &ContributionSource, locale: &str) -> HostContributions {
        let mut catalog = HostContributions::default();
        let mut contributions = Vec::new();
        let mut palette = Vec::new();
        let mut conditions = self.workers.conditions();
        for (summary, digest) in &source.0 {
            // Listing a sidebar entry must not provision a second runtime
            // extraction. This declaration came from the verified archive.
            let palette_start = palette.len();
            let plugin_name = summary.extras.get("displayName")
                .and_then(|name| label(name, locale))
                .unwrap_or(&summary.name);
            if let Some(items) = summary.extras.get("commandContributions") {
                catalog.append_commands(items, summary, digest, plugin_name, locale, &conditions, &source.1);
            }
            let Some(views) = summary.extras.get("declaredViews").and_then(Value::as_array) else {
                continue;
            };
            if !placement::valid_view_ids(&summary.id, views) {
                continue;
            }
            for view in views {
                let Some(location) = view["location"].as_str() else {
                    continue;
                };
                let Some(place) = Placement::resolve(location) else {
                    continue;
                };
                let declared = ["requiredFeatures", "optionalFeatures"].iter().any(|k| {
                    summary.extras.get(*k).and_then(Value::as_array)
                        .is_some_and(|features| features.iter().any(|item| item == place.feature()))
                });
                if !declared {
                    continue;
                }
                let visible = place.visible(&mut conditions, &view["when"]);
                let listed = placement::in_palette(&mut conditions, &view["when"]);
                if !visible && !listed {
                    continue;
                }
                let Some(view_id) = view["id"].as_str() else {
                    continue;
                };
                let title = label(&view["title"], locale).unwrap_or(view_id).to_owned();
                let contribution = HostViewContribution {
                    location: location.to_owned(),
                    order: view["order"].as_f64().unwrap_or_default(),
                    version: summary.version.clone(),
                    plugin_id: summary.id.clone(),
                    plugin_name: plugin_name.to_owned(),
                    view_id: view_id.to_owned(),
                    title,
                    icon: view["icon"]["name"].as_str().unwrap_or_default().to_owned(),
                };
                match (visible, listed) {
                    (true, true) => {
                        palette.push(contribution.clone());
                        contributions.push(contribution);
                    }
                    (true, false) => contributions.push(contribution),
                    (false, true) => palette.push(contribution),
                    _ => {}
                }
            }
            palette[palette_start..].sort_by(|a, b| {
                a.order.total_cmp(&b.order).then(a.view_id.cmp(&b.view_id))
            });
        }
        catalog.commands = catalog.menus.resolve(&json!({"netcatty.surface":"commandPalette"}));
        catalog.views = contributions;
        catalog.palette = palette;
        catalog.bindings.sort_by(|a,b| a.command.command_id.cmp(&b.command.command_id).then_with(||a.key.cmp(&b.key)));
        catalog
    }

    /// Open a host-drawn view of an enabled plugin. Its isolate runs on a dedicated thread
    /// and streams validated snapshots back through [`HostViewSession::updates`].
    pub fn open_host_view(
        &self,
        plugin_id: &str,
        view_id: &str,
        instance_id: &str,
        params: Value,
    ) -> Result<HostViewSession, TransportError> {
        let ticket = *self.generation.read();
        if ticket.1 {
            return Err(TransportError::Cancelled);
        }
        let root = self.runtime_root(plugin_id)?;
        let manifest: Value = serde_json::from_slice(&package::read_bounded(
            &root.join("netcatty.plugin.json"),
            1 << 20,
        )?)
        .map_err(package::invalid)?;
        // Recheck even when the extracted runtime predates this host.
        package::check_view_api(&manifest)?;
        let view = manifest["contributes"]["views"]
            .as_array()
            .and_then(|list| list.iter().find(|v| v["id"] == view_id))
            .filter(|_| manifest["id"] == plugin_id && placement::owned(plugin_id, view_id))
            .ok_or_else(|| package::invalid("View not contributed by plugin"))?;
        let place = view["location"].as_str().and_then(Placement::resolve)
            .filter(|place| placement::has_feature(&manifest["features"], place.feature()))
            .ok_or_else(|| package::invalid("View location not negotiated"))?;
        let mut conditions = self.workers.conditions();
        if !place.visible(&mut conditions, &view["when"])
            && !placement::in_palette(&mut conditions, &view["when"])
        {
            return Err(package::invalid("View is unavailable in this context"));
        }
        let entry = host_view_entry(&root, &manifest)?;
        let storage_dir = self.plugins_root.join("data").join(plugin_id);
        // Locking, disabling, or upgrading during archive extraction invalidates the open.
        let current = self.generation.read();
        if *current != ticket {
            return Err(TransportError::Cancelled);
        }
        std::fs::create_dir_all(&storage_dir)?;
        let launch = HostViewLaunch {
            root,
            entry,
            storage_dir,
            view_id: view_id.to_owned(),
            instance_id: instance_id.to_owned(),
            params,
        };
        HostViewSession::semantic(&self.workers, plugin_id, launch, manifest)
    }

    pub fn with_rpc_deadline(mut self, deadline: Duration) -> Self {
        self.rpc_deadline = deadline;
        self
    }

    /// Register a runtime RPC handler for an installed plugin (e.g. from a worker/WASM/process bridge).
    pub fn register_runtime_handler(
        &self,
        plugin_id: &str,
        handler: PluginRpcHandler,
    ) -> Result<(), TransportError> {
        let mut guard = self.plugins.write();
        let entry = guard
            .get_mut(plugin_id)
            .ok_or_else(|| TransportError::Io(format!("plugin '{plugin_id}' not installed")))?;
        entry.handler = Some(handler);
        Ok(())
    }

    /// Invoke an RPC method with an explicit caller-provided `CancellationToken` and deadline
    /// so hung SSH dials or I/O abort cleanly before timeout (#15 #4630, #4622).
    pub async fn invoke_rpc_with_cancel(
        &self,
        plugin_id: &str,
        method: &str,
        params: Value,
        caller_cancel: CancellationToken,
    ) -> Result<Value, TransportError> {
        let (enabled, permissions, handler) = {
            let guard = self.plugins.read();
            let plugin = guard
                .get(plugin_id)
                .ok_or_else(|| TransportError::Io(format!("plugin '{plugin_id}' not installed")))?;
            (
                plugin.manifest.enabled,
                plugin.manifest.permissions.clone(),
                plugin.handler.clone(),
            )
        };

        if !enabled {
            return Err(TransportError::PermissionDenied(format!(
                "plugin '{plugin_id}' is disabled"
            )));
        }

        enforce_method_permission(method, &permissions)?;

        let Some(handler) = handler else {
            // Built-in health/metadata response when no external runtime is attached
            if method == "plugin/ping" {
                return Ok(json!({ "ok": true, "pluginId": plugin_id }));
            }
            return Err(TransportError::Unsupported(format!(
                "no runtime handler attached for plugin '{plugin_id}'"
            )));
        };

        let rpc_cancel = caller_cancel.child_token();
        let fut = handler(method.to_string(), params, rpc_cancel.clone());
        let handle = tokio::spawn(fut);
        match tokio::time::timeout(self.rpc_deadline, handle).await {
            Ok(Ok(res)) => res,
            Ok(Err(join_err)) => Err(TransportError::Io(format!(
                "plugin '{plugin_id}' RPC '{method}' task panicked: {join_err}"
            ))),
            Err(_) => {
                // Propagate cancellation into hung dials/execs so cleanup runs and retries never wedge (#15 #4630)
                rpc_cancel.cancel();
                Err(TransportError::Timeout(format!(
                    "plugin '{plugin_id}' RPC '{method}' exceeded {:?} deadline",
                    self.rpc_deadline
                )))
            }
        }
    }
}

#[async_trait]
impl PluginHostService for DefaultPluginHostService {
    async fn list_installed(&self) -> Result<Vec<PluginManifestSummary>, TransportError> {
        self.list_with_thumbnails(false).await.map(|(list, _)| list)
    }

    async fn install_ncpkg(&self, path: &Path) -> Result<PluginManifestSummary, TransportError> {
        self.install_package(path, store::Install::Import).await
    }
    async fn set_enabled(&self, plugin_id: &str, enabled: bool) -> Result<(), TransportError> {
        let id = plugin_id.to_owned();
        self.store_operation(move |store, current| {
            let (manifest, digest) = store.enable(&id, enabled)?;
            Self::update_entry(current, manifest, digest);
            Ok(())
        })
        .await?;
        if enabled {
            self.advance_generation(&mut self.generation.write());
        } else {
            self.invalidate_plugin(plugin_id);
        }
        Ok(())
    }

    async fn uninstall(&self, plugin_id: &str) -> Result<(), TransportError> {
        self.uninstall_package(plugin_id, false).await
    }

    async fn invoke_rpc(
        &self,
        plugin_id: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, TransportError> {
        self.invoke_rpc_with_cancel(plugin_id, method, params, CancellationToken::new())
            .await
    }
}

fn validate_plugin_id(id: &str) -> Result<(), TransportError> {
    if id.is_empty()
        || id == "."
        || id == ".."
        || id.len() > 128
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(TransportError::Protocol(format!(
            "invalid plugin id '{id}'"
        )));
    }
    Ok(())
}

fn enforce_method_permission(
    method: &str,
    granted: &[PluginPermission],
) -> Result<(), TransportError> {
    let required = if method.starts_with("vault/read") || method.starts_with("vault/list") {
        Some(PluginPermission::VaultRead)
    } else if method.starts_with("vault/") {
        Some(PluginPermission::VaultWrite)
    } else if method.starts_with("terminal/exec") || method.starts_with("ssh/exec") {
        Some(PluginPermission::TerminalExec)
    } else if method.starts_with("terminal/") {
        Some(PluginPermission::TerminalRead)
    } else if method.starts_with("sftp/write") || method.starts_with("sftp/delete") {
        Some(PluginPermission::SftpWrite)
    } else if method.starts_with("sftp/") {
        Some(PluginPermission::SftpRead)
    } else if method.starts_with("net/") {
        Some(PluginPermission::NetworkHttp)
    } else {
        None
    };

    if let Some(req) = required {
        if !granted.contains(&req) {
            return Err(TransportError::PermissionDenied(format!(
                "RPC method '{method}' requires permission {req:?}"
            )));
        }
    }
    Ok(())
}

fn host_view_entry(root: &Path, manifest: &Value) -> Result<PathBuf, TransportError> {
    let browser = manifest
        .get("main")
        .and_then(|main| main.get("browser"))
        .and_then(Value::as_str)
        .ok_or_else(|| TransportError::Protocol("Plugin has no browser entry".into()))?;
    let relative = Path::new(browser);
    if relative
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(TransportError::Protocol("Invalid browser entry".into()));
    }
    Ok(root.join(relative))
}

/// Package a manifest and asset files into a valid `.ncpkg` ZIP archive.
pub fn pack_ncpkg(
    manifest: &PluginManifestSummary,
    files: &[(&str, &[u8])],
    dest: &Path,
) -> Result<(), TransportError> {
    use std::io::Write;
    let file = std::fs::File::create(dest)?;
    let mut writer = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    writer
        .start_file("manifest.json", opts)
        .map_err(|e| TransportError::Io(e.to_string()))?;
    let json =
        serde_json::to_vec_pretty(manifest).map_err(|e| TransportError::Protocol(e.to_string()))?;
    writer.write_all(&json)?;
    for (name, content) in files {
        writer
            .start_file(*name, opts)
            .map_err(|e| TransportError::Io(e.to_string()))?;
        writer.write_all(content)?;
    }
    writer
        .finish()
        .map_err(|e| TransportError::Io(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn create_test_ncpkg(dir: &Path, manifest: &PluginManifestSummary) -> PathBuf {
        let pkg = dir.join("demo.ncpkg");
        let file = std::fs::File::create(&pkg).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", opts).unwrap();
        zip.write_all(serde_json::to_string(manifest).unwrap().as_bytes())
            .unwrap();
        zip.start_file("index.js", opts).unwrap();
        zip.write_all(b"// plugin entry").unwrap();
        zip.finish().unwrap();
        pkg
    }

    #[tokio::test]
    async fn ncpkg_install_permission_enforcement_ui_validation_and_deadline_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest = PluginManifestSummary {
            id: "com.netcatty.db".into(),
            name: "Database Explorer".into(),
            version: "1.0.0".into(),
            description: "Test DB plugin".into(),
            entry: "index.js".into(),
            enabled: true,
            permissions: vec![PluginPermission::UiRender, PluginPermission::TerminalExec],
            views: vec!["main".into()],
            extras: Default::default(),
        };
        let pkg_path = create_test_ncpkg(tmp.path(), &manifest);

        let host = DefaultPluginHostService::new(tmp.path().join("plugins"))
            .with_rpc_deadline(Duration::from_millis(80));
        let installed = host.install_ncpkg(&pkg_path).await.unwrap();
        assert_eq!(installed.id, "com.netcatty.db");

        // Permission check: vault/write is NOT granted -> denied!
        let err = host
            .invoke_rpc("com.netcatty.db", "vault/write", json!({}))
            .await
            .unwrap_err();
        assert!(matches!(err, TransportError::PermissionDenied(_)));

        // Hung RPC must time out AND cancel underlying token so subsequent retry succeeds (#15 #4630)
        let was_cancelled = Arc::new(AtomicBool::new(false));
        let was_cancelled_cb = Arc::clone(&was_cancelled);
        host.register_runtime_handler(
            "com.netcatty.db",
            Arc::new(move |method, _params, token| {
                let flag = Arc::clone(&was_cancelled_cb);
                Box::pin(async move {
                    if method == "terminal/exec-hang" {
                        token.cancelled().await;
                        flag.store(true, Ordering::SeqCst);
                        return Err(TransportError::Cancelled);
                    }
                    Ok(json!({ "ok": true }))
                })
            }),
        )
        .unwrap();

        let timeout_err = host
            .invoke_rpc("com.netcatty.db", "terminal/exec-hang", json!({}))
            .await
            .unwrap_err();
        assert!(matches!(timeout_err, TransportError::Timeout(_)));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(was_cancelled.load(Ordering::SeqCst));

        // Retry succeeds cleanly
        let ok = host
            .invoke_rpc("com.netcatty.db", "terminal/exec", json!({}))
            .await
            .unwrap();
        assert_eq!(ok["ok"], json!(true));

        // Exercise the validator used by actual JS worker frames. Rejected
        // updates must leave the sequence and last good tree untouched.
        let mut view = netcatty_domain::plugin_semantic::SemanticView::new("main".into());
        let frame = |kind: &str| serde_json::to_vec(&json!({
            "kind":"host-ui.v2.update","instanceId":"main","sequence":1,
            "ops":[{"op":"insert","parentId":"~","index":0,
                "node":{"kind":kind,"id":"root","text":"Tables"}}]
        })).unwrap();
        let now = std::time::Instant::now();
        assert!(view.apply(&frame("script"), now, 0).is_err());
        assert!(view.roots().is_empty());
        view.apply(&frame("text"), now, 0).unwrap();
        assert_eq!(view.node("root").unwrap().text, "Tables");
    }
}
