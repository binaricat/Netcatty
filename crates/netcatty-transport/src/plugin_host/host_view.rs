//! A view holds a lease on a package worker and receives bounded, validated frames.
use crate::types::TransportError;
pub(super) mod placement;
use netcatty_domain::plugin_semantic::SemanticView;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub struct HostViewContribution {
    pub location: String,
    pub order: f64,
    pub version: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub view_id: String,
    pub title: String,
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostViewUpdate {
    Semantic(Arc<SemanticView>),
    Failed(String),
}

pub struct HostViewSession {
    worker: super::qjs::Handle,
    asset_root: PathBuf,
    updates: async_channel::Receiver<HostViewUpdate>,
}

pub struct HostViewLaunch {
    pub root: PathBuf,
    pub entry: PathBuf,
    pub storage_dir: PathBuf,
    pub view_id: String,
    pub instance_id: String,
    pub params: Value,
}

impl HostViewSession {
    pub(super) fn semantic(
        pool: &super::qjs::Pool,
        plugin: &str,
        launch: HostViewLaunch,
        manifest: Value,
    ) -> Result<Self, TransportError> {
        let asset_root = launch.root.canonicalize()?;
        let (tx, updates) = async_channel::bounded(2);
        let worker = pool.open(plugin, launch, manifest, tx)?;
        Ok(Self {
            worker,
            asset_root,
            updates,
        })
    }
    pub fn image_reader(&self, src: &str) -> impl FnOnce() -> Option<Vec<u8>> + Send + use<> {
        let root = self.asset_root.clone();
        let src = src.to_owned();
        move || {
            let path = src.strip_prefix("asset:")?;
            if !super::package::safe_name(path) {
                return None;
            }
            let path = root.join(path).canonicalize().ok()?;
            if !path.starts_with(&root) || !path.is_file() {
                return None;
            }
            super::package::read_bounded(&path, 512 * 1024).ok()
        }
    }

    pub fn sidebar_tools(&self) -> super::SidebarTools {
        self.worker.tools.clone()
    }

    pub fn updates(&self) -> async_channel::Receiver<HostViewUpdate> {
        self.updates.clone()
    }

    /// Notify opted-in views of their content area in logical pixels.
    pub fn set_viewport(&self, width: u16, height: u16) {
        self.worker.set_viewport(width, height);
    }

    /// Notify opted-in views on selection changes. False means retry next frame.
    pub fn set_visible(&self, visible: bool) -> bool {
        self.worker.set_visible(visible)
    }

    /// Queue activation on this exact instance, without remounting it. Omitted
    /// parameters and an explicit JSON null are distinct on the SDK wire.
    pub fn activate(&self, params: Option<Value>) -> bool {
        if params.as_ref().is_some_and(|p| p.to_string().len() > placement::MAX_PARAMS_BYTES) {
            return false;
        }
        self.worker.activate(params)
    }

    pub fn send_event(&self, event: Value) -> bool {
        self.worker.send(event)
    }
}

#[cfg(test)]
mod admission_tests;
#[cfg(test)]
mod placement_tests;

#[cfg(test)]
mod monitor_session_tests {
    use std::path::Path;

    use crate::plugin_host::DefaultPluginHostService;

    const MONITOR: &str = "com.binaricat.netcatty-monitor";
    const WORKBENCH: &str = "com.binaricat.netcatty-monitor.workbench";

    #[test]
    #[ignore = "requires the legacy Monitor package"]
    fn enabled_monitor_lists_its_vault_page_without_self_locking_the_store() {
        let package = std::env::var_os("NETCATTY_MONITOR_NCPKG").unwrap();
        let temp = tempfile::tempdir().unwrap();
        let service = DefaultPluginHostService::new(temp.path().to_path_buf());
        super::admission_tests::seed_enabled(temp.path(), Path::new(&package));
        let views = service.vault_page_views().unwrap();
        assert!(
            views
                .iter()
                .any(|view| view.plugin_id == MONITOR && view.view_id == WORKBENCH),
            "enabled monitor should list its vault-page view, got {views:?}"
        );

        // Keep installed metadata visible for upgrades without activating a legacy UI.
        let err = service
            .open_host_view(MONITOR, WORKBENCH, "test", serde_json::json!({}))
            .err()
            .unwrap();
        assert!(err.to_string().contains("0.2.0"));
    }
}

#[cfg(test)]
mod semantic_tests;

#[cfg(test)]
mod monitor_polling_tests;
