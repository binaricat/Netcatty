//! Only verified declarations from the currently enabled package can open this
//! host-side editor. It cannot start an isolate or grant a runtime permission.
use super::*;
use crate::plugin_host::{validate_plugin_id, DefaultPluginHostService};
use std::sync::Weak;
type Outcome<T> = std::result::Result<T, &'static str>;
const CLOSED: &str = "Plugin settings closed";

#[derive(Default)]
pub(in crate::plugin_host::qjs) struct Editors(Mutex<Vec<Weak<SettingsEditor>>>);

impl Editors {
    pub(in crate::plugin_host::qjs) fn invalidate(&self, plugin: Option<&str>) {
        self.0.lock().retain(|item| {
            let Some(entry) = item.upgrade() else {
                return false;
            };
            if plugin.is_some_and(|id| entry.plugin != id) {
                return true;
            }
            entry.stop.cancel();
            entry.changed.close();
            false
        });
    }
    pub(in crate::plugin_host::qjs) fn changed(
        &self,
        plugin: &str,
        origin: Option<&SettingsEditor>,
    ) {
        for entry in
            self.0.lock().iter().filter_map(Weak::upgrade).filter(|e| {
                e.plugin == plugin && !origin.is_some_and(|s| std::ptr::eq(s, e.as_ref()))
            })
        {
            let _ = entry.changed.try_send(());
        }
    }
}

pub struct SettingsEditor {
    host: Weak<DefaultPluginHostService>,
    plugin: String,
    declarations: Vec<Json>,
    stop: CancellationToken,
    changed: async_channel::Sender<()>,
}

impl DefaultPluginHostService {
    pub fn settings_editor(
        self: &Arc<Self>,
        plugin: &str,
        digest: &str,
    ) -> Outcome<(Arc<SettingsEditor>, async_channel::Receiver<()>)> {
        self.open_settings_editor(plugin, digest, false)
    }

    /// Keep declaration indices stable while the form watches contribution_changes.
    pub fn live_settings_editor(
        self: &Arc<Self>,
        plugin: &str,
        digest: &str,
    ) -> Outcome<(Arc<SettingsEditor>, async_channel::Receiver<()>)> {
        self.open_settings_editor(plugin, digest, true)
    }

    fn open_settings_editor(
        self: &Arc<Self>,
        plugin: &str,
        digest: &str,
        live: bool,
    ) -> Outcome<(Arc<SettingsEditor>, async_channel::Receiver<()>)> {
        validate_plugin_id(plugin).map_err(|_| BAD)?;
        let declarations = {
            let active = self.plugins.read();
            let entry = active
                .get(plugin)
                .filter(|p| p.manifest.enabled && p.digest == digest)
                .ok_or(CLOSED)?;
            entry
                .manifest
                .extras
                .get("declaredSettings")
                .and_then(Json::as_array)
                .cloned()
                .ok_or(BAD)?
        };
        let prefix = format!("{plugin}.");
        let context = json!({"netcatty.surface":"settings"});
        let mut seen = std::collections::HashSet::new();
        for decl in &declarations {
            let id = decl["id"].as_str().ok_or(BAD)?;
            if !id.starts_with(&prefix) || !seen.insert(id) {
                return Err(BAD);
            }
        }
        let mut evaluator = self.workers.conditions();
        let declarations: Vec<_> = declarations
            .into_iter()
            .filter(|decl| live || evaluator.evaluate(&decl["when"], &context))
            .collect();
        if declarations.is_empty() {
            return Err(BAD);
        }
        let current = self.generation.read();
        if current.1
            || !self
                .plugins
                .read()
                .get(plugin)
                .is_some_and(|p| p.manifest.enabled && p.digest == digest)
        {
            return Err(CLOSED);
        }
        let (changed, rx) = async_channel::bounded(1);
        let editor = Arc::new(SettingsEditor {
            host: Arc::downgrade(self),
            plugin: plugin.to_owned(),
            declarations,
            stop: CancellationToken::new(),
            changed,
        });
        let mut editors = self.workers.editors.0.lock();
        editors.retain(|e| e.strong_count() > 0);
        editors.push(Arc::downgrade(&editor));
        Ok((editor, rx))
    }
}

impl SettingsEditor {
    pub fn declarations(&self) -> &[Json] {
        &self.declarations
    }
    pub fn visible_fields(&self) -> Vec<bool> {
        let Some(host) = self.host.upgrade().filter(|_| !self.closed()) else {
            return vec![false; self.declarations.len()];
        };
        let mut evaluator = host.workers.conditions();
        let surface = json!({"netcatty.surface":"settings"});
        self.declarations
            .iter()
            .map(|decl| evaluator.evaluate(&decl["when"], &surface))
            .collect()
    }

    pub fn closed(&self) -> bool {
        self.stop.is_cancelled()
    }
    pub fn close(&self) {
        self.stop.cancel();
        self.changed.close();
    }
    pub fn read(&self, id: &str, scope: Option<&str>) -> rpc::Outcome {
        self.read_for_edit(id, scope).map(|(value, _)| value)
    }
    /// Return the display value and, for secret controls only, an opaque
    /// revision from the same read. Do not forward the revision to plugins.
    pub fn read_for_edit(
        &self,
        id: &str,
        scope: Option<&str>,
    ) -> Outcome<(Option<Json>, Option<Json>)> {
        let value = self.access(id, scope, Action::Get, None)?;
        if self.declarations.iter().any(|d| d["id"] == id && d["secret"] == true) {
            let revision = match &value {
                Some(record) => json!(record["id"].as_str().ok_or(BAD)?),
                None => Json::Null,
            };
            Ok((Some(json!(value.is_some())), Some(revision)))
        } else {
            Ok((value, None))
        }
    }
    /// None resets the value. Secret reads return presence only.
    pub fn change(&self, id: &str, scope: Option<&str>, value: Option<&Json>) -> Outcome<bool> {
        self.access(id, scope, value.map_or(Action::Reset, Action::Set), None)
            .map(|reply| reply.is_some_and(|v| v["restartRequired"] == true))
    }
    pub const CONFLICT: &'static str = storage::CONFLICT;

    /// Host-only optimistic write. The caller supplies the value used to build
    /// the visible controls or the opaque revision returned by read_for_edit.
    pub fn change_if_unchanged(
        &self,
        id: &str,
        scope: Option<&str>,
        value: Option<&Json>,
        expected: &Json,
    ) -> Outcome<bool> {
        self.access(
            id,
            scope,
            value.map_or(Action::Reset, Action::Set),
            Some(expected),
        )
        .map(|reply| reply.is_some_and(|v| v["restartRequired"] == true))
    }

    fn access(
        &self,
        id: &str,
        scope: Option<&str>,
        action: Action<'_>,
        expected: Option<&Json>,
    ) -> rpc::Outcome {
        let host = self.host.upgrade().ok_or(CLOSED)?;
        let decl = self
            .declarations
            .iter()
            .find(|d| d["id"] == id)
            .ok_or(BAD)?;
        // A delayed blur or picker reply can outlive its visibility snapshot.
        if !decl["when"].is_null()
            && !host
                .workers
                .conditions()
                .evaluate(&decl["when"], &json!({"netcatty.surface":"settings"}))
        {
            return Err(BAD);
        }
        let dir = host.plugins_root.join("data").join(&self.plugin);
        {
            let active = host.generation.read();
            if active.1 || self.closed() {
                return Err(CLOSED);
            }
            std::fs::create_dir_all(&dir).map_err(|_| BAD)?;
        }
        let store = SettingsStore {
            directory: &dir,
            plugin: &self.plugin,
            device: host.workers.device.as_deref(),
            stop: &self.stop,
            expected,
        };
        let result = store.access(decl, &json!(scope), action, |event| {
            let _active = host.generation.read();
            if self.closed() {
                return;
            }
            if let Some(worker) = host
                .workers
                .workers
                .lock()
                .get(&self.plugin)
                .and_then(Weak::upgrade)
            {
                let _ = worker.tx.try_send(Command::SettingChanged(event));
            }
            host.workers.editors.changed(&self.plugin, Some(self));
        })?;
        if self.closed() {
            return Err(CLOSED);
        }
        Ok(result)
    }
}
