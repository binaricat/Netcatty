//! The settings window and every worker use the same policy for this profile.
use super::*;
use netcatty_domain::plugin_permission_panel::{Access, PermissionSnapshot, PluginPermissionPanel};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Policy {
    pub(super) panel: RwLock<PluginPermissionPanel>,
    preferences: RwLock<BTreeMap<String, String>>,
}

impl Policy {
    pub(super) fn uninstall(&self, id: &str, clear_private: bool) {
        self.panel.write().uninstall(id, clear_private);
        if clear_private {
            let prefix = format!("{id}:");
            self.preferences
                .write()
                .retain(|key, _| !key.starts_with(&prefix));
        }
    }

    pub(super) fn load_modes(
        &self,
        root: &Path,
        id: &str,
        source: &netcatty_domain::plugin_market::InstalledPluginSource,
    ) -> Result<(), TransportError> {
        let modes = permission_db::read(root, id, source).map_err(TransportError::Io)?;
        let prefix = format!("{id}:");
        let mut preferences = self.preferences.write();
        preferences.retain(|key, _| !key.starts_with(&prefix));
        preferences.extend(modes);
        Ok(())
    }

    pub(super) fn sync(&self, id: &str, version: &str, enabled: bool, declarations: &Value) {
        self.panel.write().sync_declarations(
            id,
            version,
            enabled,
            declarations,
            &self.preferences.read(),
        );
    }
    pub(super) fn access(&self, id: &str, version: &str, permission: &str) -> Access {
        self.panel.read().access(id, version, permission, "*")
    }
    /// Host-side security events that carry their own bounded details, such as
    /// the terminal input a plugin sent. Never store credentials or screen text.
    pub(super) fn record_security_audit(
        &self,
        plugins_root: &Path,
        logger: Option<&audit_log::PluginLogWriter>,
        plugin_id: &str,
        action: &str,
        details: serde_json::Value,
    ) {
        {
            let mut panel = self.panel.write();
            panel.set_clock(audit_log::unix_millis_now());
            panel.record_audit(plugin_id, action, details);
            if !plugins_root.as_os_str().is_empty() {
                let _ = audit_log::save_plugin_audit(plugins_root, plugin_id, &panel);
            }
        }
        if let Some(log) = logger {
            log.write_host_audit(plugin_id, action, None, None, None);
        }
    }

    pub(super) fn record_rpc_decision(
        &self,
        plugins_root: &Path,
        logger: Option<&audit_log::PluginLogWriter>,
        plugin_id: &str,
        permission: &str,
        method: &str,
        allowed: bool,
    ) {
        let event = if allowed { "rpc.allow" } else { "rpc.deny" };
        {
            let mut panel = self.panel.write();
            panel.set_clock(audit_log::unix_millis_now());
            panel.record_audit(
                plugin_id,
                event,
                json!({ "permission": permission, "method": method }),
            );
            if !plugins_root.as_os_str().is_empty() {
                let _ = audit_log::save_plugin_audit(plugins_root, plugin_id, &panel);
            }
        }
        if let Some(log) = logger {
            log.write_host_audit(plugin_id, event, Some(permission), None, Some(method));
        }
    }
}

impl DefaultPluginHostService {
    pub fn update_plugin_environment(
        &self,
        locale: &str,
        dark: bool,
        reduced_motion: bool,
        theme_tokens: BTreeMap<&str, String>,
    ) {
        self.workers.set_environment(json!({
            "locale": locale,
            "theme": if dark { "dark" } else { "light" },
            "reducedMotion": reduced_motion,
            "highContrast": false,
            "themeTokens": theme_tokens,
        }));
    }

    pub fn plugin_requests(&self) -> tokio::sync::mpsc::Receiver<PluginRequest> {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        *self.workers.sink.lock() = Some(tx);
        rx
    }
    #[cfg(test)]
    pub fn restore_permission_modes(&self, modes: BTreeMap<String, String>) {
        *self.workers.policy.preferences.write() = modes;
    }

    pub fn permission_snapshot(
        &self,
        id: &str,
        version: &str,
    ) -> Result<PermissionSnapshot, String> {
        self.workers.policy.panel.read().snapshot(id, Some(version))
    }
    pub fn set_permission_mode(
        &self,
        id: &str,
        permission: &str,
        mode: &str,
        revision: &str,
    ) -> Result<(), String> {
        let mut state = self.generation.write();
        {
            let entries = self.plugins.read();
            let mut panel = self.workers.policy.panel.write();
            let mut updated = panel.clone();
            updated.set_clock(audit_log::unix_millis_now());
            updated.set_mode(id, permission, mode, revision)?;
            if let Some(entry) = entries.get(id) {
                let source = serde_json::from_value(entry.manifest.extras["installSource"].clone())
                    .map_err(|e| e.to_string())?;
                permission_db::save(&self.plugins_root, id, &source, permission, mode)?;
                self.workers.policy.preferences.write().insert(format!("{id}:{permission}"), mode.to_owned());
            } else {
                #[cfg(not(test))]
                return Err("Plugin is no longer installed".into());
            }
            *panel = updated;
            if !self.plugins_root.as_os_str().is_empty() {
                let _ = audit_log::save_plugin_audit(&self.plugins_root, id, &panel);
            }
        }
        self.logger.write_host_audit(
            id,
            "permission.mode",
            Some(permission),
            Some(mode),
            None,
        );
        self.advance_generation(&mut state);
        self.workers.stop(id);
        Ok(())
    }
    pub(super) fn advance_generation(&self, state: &mut (u64, bool)) {
        state.0 += 1;
        let previous = std::mem::take(&mut *self.invalidated.write());
        previous.cancel();
    }

    /// Commit the decision only while the original prompt still belongs to
    /// this host. Revocation holds the generation write lock through worker
    /// cancellation, so a late confirmation cannot recreate a revoked grant.
    pub fn grant_session_permission(&self, request: &PluginRequest) -> bool {
        let state = self.generation.read();
        if state.1 || !request.ask || !request.allow_session_scope {
            return false;
        }
        let id = &request.plugin_id;
        let sink = self.workers.sink.lock();
        if !sink.as_ref().is_some_and(|s| !s.is_closed() && request.belongs_to(s)) {
            return false;
        }
        let mut panel = self.workers.policy.panel.write();
        if request.cancellation.is_cancelled()
            || panel.access(id, &request.version, request.permission, &request.resource) == Access::Deny
        {
            return false;
        }
        panel.set_clock(audit_log::unix_millis_now());
        panel.grant(
            id,
            request.permission,
            &request.resource,
            "session",
            Some(format!("runtime:{}", request.runtime_id)),
            Some(request.version.clone()),
        );
        drop(sink);
        if !self.plugins_root.as_os_str().is_empty() {
            let _ = audit_log::save_plugin_audit(&self.plugins_root, id, &panel);
        }
        drop(panel);
        self.logger.write_host_audit(
            id,
            "permission.grant",
            Some(request.permission),
            Some("session"),
            None,
        );
        true
    }

    pub fn revoke_grants(&self, id: &str) -> Result<(), String> {
        let mut state = self.generation.write();
        validate_plugin_id(id).map_err(|e| e.to_string())?;
        {
            let mut panel = self.workers.policy.panel.write();
            panel.set_clock(audit_log::unix_millis_now());
            panel.revoke(id)?;
            if !self.plugins_root.as_os_str().is_empty() {
                let _ = audit_log::save_plugin_audit(&self.plugins_root, id, &panel);
            }
        }
        self.logger
            .write_host_audit(id, "permission.revoke", None, None, Some("revoke_all"));
        self.advance_generation(&mut state);
        self.workers.stop(id);
        let data_dir = self.plugins_root.join("data").join(id);
        let files = file_handles::clear(&data_dir);
        bindings::clear(&data_dir).and(files)
    }
    pub fn set_plugins_locked(&self, locked: bool) {
        let mut state = self.generation.write();
        if state.1 != locked {
            state.1 = locked;
            self.advance_generation(&mut state);
            if locked {
                self.workers.clear();
            }
        }
    }
    pub(super) fn invalidate_plugin(&self, id: &str) {
        let mut state = self.generation.write();
        self.advance_generation(&mut state);
        self.workers.stop(id);
    }
}

#[cfg(test)]
#[tokio::test]
async fn uninstall_releases_activation_and_clear_forgets_only_this_packages_permissions() {
    let root = tempfile::tempdir().unwrap();
    let host = DefaultPluginHostService::new(root.path().into());
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/forest-theme-pack.ncpkg");
    let manifest = host.install_official_package(&fixture).await.unwrap();
    let id = manifest.id.as_str();
    let storage = format!("{id}:storage");
    let other = format!("{id}.other:storage");
    let spec = json!({"required":["storage"]});
    host.restore_permission_modes(BTreeMap::from([(other.clone(), "deny".to_owned())]));
    let policy = &host.workers.policy;
    policy.sync(id, "1", true, &spec);
    let revision = host.permission_snapshot(id, "1").unwrap().policy_revision;
    host.set_permission_mode(id, "storage", "ask", &revision).unwrap();
    assert_eq!(policy.access(id, "1", "storage"), Access::Ask);
    host.uninstall_package(id, false).await.unwrap();
    assert_eq!(policy.access(id, "1", "storage"), Access::Deny);
    assert_eq!(policy.preferences.read().get(&storage).unwrap(), "ask");
    host.install_official_package(&fixture).await.unwrap();
    policy.sync(id, "1", true, &spec);
    assert_eq!(policy.access(id, "1", "storage"), Access::Ask);
    host.revoke_grants(id).unwrap();
    let audit = root.path().join("audit").join(format!("{id}.json"));
    assert!(audit.is_file());
    host.uninstall_package(id, true).await.unwrap();
    assert!(host.permission_snapshot(id, "1").is_err());
    assert_eq!(policy.preferences.read().get(&other).unwrap(), "deny");
    assert!(!policy.preferences.read().contains_key(&storage));
    assert!(!audit.exists());
}
