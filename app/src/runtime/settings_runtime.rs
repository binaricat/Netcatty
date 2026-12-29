//! Atomic Settings persistence (`settings.json`), PBKDF2-HMAC-SHA256 App Lock
//! password hashing/verification, and Session Restore snapshot persistence.

mod app_lock;
pub(crate) mod release_cache;
mod external_mcp;
pub(crate) mod osc7337;
#[cfg(target_os="macos")]
mod desktop_lock;
#[cfg(any(test, target_os = "macos"))]
mod desktop_session;
mod panel_preset;
mod catty_restore;
mod cloud_preferences;
pub(crate) mod session_logs;
mod session_patch;
pub(crate) mod chat_preferences;
pub(crate) mod skill_catalog;
pub use app_lock::LockSettingsChanged;
use std::collections::BTreeMap;
use std::fs::{self, File};
use uuid::Uuid;
use std::path::{Path, PathBuf};

use chrono::Utc;
use netcatty_domain::models::{
    reconcile_inbound_auto_close_on_exit, AppSettings, KeyBinding, KeyBindingExtra,
    SessionRestoreSnapshot, SessionRestoreTab, SettingsDiskEnvelope, SyncConstants,
};
use netcatty_domain::{AppLockVerifier, DomainError, WebCryptoCompatibleCrypto};

use crate::model::{WorkTabItem, WorkTabKind};

pub(crate) use netcatty_domain::models::SETTINGS_FILE_NAME;
const SESSION_RESTORE_FILE_NAME: &str = "session-restore.json";

/// Persists `AppSettings`, App Lock verifier, and Session Restore snapshots atomically
/// inside the isolated `netcatty-gpui/` application data directory.
pub struct SettingsRuntime {
    root_dir: PathBuf,
    envelope: SettingsDiskEnvelope,
    view_baseline: AppSettings,
    crypto: WebCryptoCompatibleCrypto,
    session_base: parking_lot::Mutex<Option<Box<session_patch::Published>>>,
}

/// A persisted preference disabled scheduled SSH retries in this profile.
pub(crate) struct SshRetriesDisabled(pub PathBuf);
impl gpui_kit::Global for SshRetriesDisabled {}

impl SettingsRuntime {
    fn lock_file(root: &Path) -> std::io::Result<fs::File> {
        fs::create_dir_all(root)?;
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("settings.lock"))
    }

    pub fn open_default() -> Result<Self, DomainError> {
        let root = netcatty_domain::profile_directory::profile_directory().ok_or_else(|| {
            DomainError::Storage("could not resolve platform application data directory".into())
        })?;
        Self::open_in_dir(root)
    }

    pub fn open_in_dir(root_dir: PathBuf) -> Result<Self, DomainError> {
        let settings_path = root_dir.join(SETTINGS_FILE_NAME);
        let existing = settings_path.exists();
        let mut envelope = if existing {
            let raw = fs::read(&settings_path).map_err(|e| {
                DomainError::Storage(format!("read {}: {e}", settings_path.display()))
            })?;
            // Older versions stored a chosen terminal palette before the follow switch existed.
            let mut json: serde_json::Value = serde_json::from_slice(&raw).map_err(|e| {
                DomainError::Storage(format!("parse {}: {e}", settings_path.display()))
            })?;
            netcatty_domain::storage::electron::unpack_settings(&mut json)?;
            if let Some(settings) = json.get_mut("settings").and_then(|v| v.as_object_mut()) {
                let fresh = settings.get("terminalTheme").and_then(|v| v.as_str()).unwrap_or("").is_empty();
                settings.entry("followAppTerminalTheme").or_insert(fresh.into());
            }
            // Normalize malformed persisted app-lock verifier before deserializing (`11d1-008`).
            if let Some(obj) = json.as_object_mut() {
                let bad_verifier = obj.get("appLockVerifier").is_some_and(|v| {
                    !v.is_null()
                        && serde_json::from_value::<AppLockVerifier>(v.clone())
                            .map_or(true, |verifier| !verifier.valid())
                });
                if bad_verifier {
                    obj.remove("appLockVerifier");
                    if let Some(settings) = obj.get_mut("settings").and_then(|v| v.as_object_mut()) {
                        settings.insert("appLockEnabled".into(), serde_json::Value::Bool(false));
                        settings.insert("systemUnlockEnabled".into(), serde_json::Value::Bool(false));
                        settings.insert(
                            "systemUnlockAutoPromptEnabled".into(),
                            serde_json::Value::Bool(false),
                        );
                    }
                }
            }
            let mut env = serde_json::from_value::<SettingsDiskEnvelope>(json).map_err(|e| {
                DomainError::Storage(format!("parse {}: {e}", settings_path.display()))
            })?;
            let valid_lock = env.settings.app_lock_enabled
                && env.app_lock_verifier.as_ref().is_some_and(AppLockVerifier::valid);
            if !valid_lock {
                env.settings.app_lock_enabled = false;
                if env.app_lock_verifier.as_ref().is_some_and(|v| !v.valid()) {
                    env.app_lock_verifier = None;
                }
                if env.settings.extras.contains_key("systemUnlockEnabled") {
                    env.settings
                        .extras
                        .insert("systemUnlockEnabled".into(), serde_json::Value::Bool(false));
                }
                if env
                    .settings
                    .extras
                    .contains_key("systemUnlockAutoPromptEnabled")
                {
                    env.settings.extras.insert(
                        "systemUnlockAutoPromptEnabled".into(),
                        serde_json::Value::Bool(false),
                    );
                }
            }
            env
        } else {
            #[allow(unused_mut)]
            let mut initial = SettingsDiskEnvelope::default();
            #[cfg(all(any(windows, target_os = "linux"), not(feature = "ui-tests")))]
            netcatty_domain::FileVaultStore::seed_update_opt_out(&root_dir, &mut initial);
            #[cfg(target_os="macos")]
            {
                netcatty_domain::FileVaultStore::seed_desktop_preferences(&root_dir, &mut initial)?;
                if let Some(config) = initial.settings.extras.get_mut("externalEditor") {
                    *config = crate::external_editor::normalize(Some(config));
                }
            }
            initial
        };
        #[cfg(target_os = "macos")]
        if netcatty_domain::FileVaultStore::desktop_update_opt_out(&root_dir)
            && (!existing || (envelope.settings.extras.get("systemPrefs")
                .is_none_or(|prefs| prefs.get("autoUpdateEnabled").is_none())
                && !envelope.local_ui.contains_key("netcatty_auto_update_enabled_v1")))
        {
            let prefs = envelope.settings.extras.entry("systemPrefs".to_owned())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(fields) = prefs.as_object_mut() {
                fields.insert("autoUpdateEnabled".into(), false.into());
            }
        }
        #[cfg(target_os="macos")]
        if let Some(path)=netcatty_domain::FileVaultStore::desktop_lock_path(&root_dir){
            desktop_lock::load(&path,&mut envelope)?;
        }
        #[cfg(any(target_os = "linux", windows))]
        if let Some(config) = envelope.settings.extras.get_mut("externalEditor") {
            *config = crate::external_editor::normalize(Some(config));
        }
        chat_preferences::adopt_legacy(&mut envelope);
        #[cfg(target_os="macos")]
        netcatty_domain::FileVaultStore::read_desktop_ai(&root_dir, &mut envelope.settings.ai)?;
        cloud_preferences::reconcile(&root_dir,&mut envelope)?;
        reconcile_inbound_auto_close_on_exit(&mut envelope.settings);
        Ok(Self {
            root_dir,
            view_baseline: envelope.settings.clone(),
            envelope,
            crypto: WebCryptoCompatibleCrypto,
            session_base: Default::default(),
        })
    }

    pub(crate) fn settings_modified(&self) -> Option<std::time::SystemTime> {
        fs::metadata(self.root_dir.join(SETTINGS_FILE_NAME)).ok()?.modified().ok()
    }

    pub(crate) fn message_cap_in_dir(dir: &Path) -> Option<usize> {
        Self::open_in_dir(dir.to_owned()).map_or(Some(200), |settings| settings.local_message_cap())
    }

    pub(crate) fn local_message_cap(&self) -> Option<usize> {
        let config = self.settings();
        let synced = config
            .extras
            .get("syncPrefs")
            .and_then(|p| p.get("chatHistory"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        (!synced).then(|| config.ai.session_message_cap())
    }
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn settings(&self) -> &AppSettings {
        &self.envelope.settings
    }

    // A separate window has already saved this field. Advance only its form
    // baseline, preserving unsaved edits and unrelated settings.
    pub(crate) fn adopt_proxy_selection(&mut self, id: Option<String>) {
        self.envelope.settings.default_proxy_profile_id.clone_from(&id);
        self.view_baseline.default_proxy_profile_id = id;
    }

    pub(crate) fn remember_file_opener(&mut self, extension: &str, opener: &str) -> Result<u64, DomainError> {
        self.update_settings(|s| {
            let mut records = match s.extras.remove("fileAssociations") {
                Some(serde_json::Value::Array(rows)) => rows,
                _ => Vec::new(),
            };
            records.retain(|v| !v["extension"].as_str().is_some_and(|key| {
                key.trim_start_matches('.').eq_ignore_ascii_case(extension)
            }));
            records.push(serde_json::json!({"extension":extension, "opener":opener}));
            s.extras.insert("fileAssociations".into(), serde_json::Value::Array(records));
        })
    }

    pub(crate) fn adopt_file_associations(&mut self, saved: &Self) {
        if let Some(rows) = saved.settings().extras.get("fileAssociations") {
            self.envelope.settings.extras.insert("fileAssociations".into(), rows.clone());
            self.view_baseline.extras.insert("fileAssociations".into(), rows.clone());
        }
    }

    pub(crate) fn save_plugin_permission_mode(
        &mut self,
        key: &str,
        mode: &str,
    ) -> Result<u64, DomainError> {
        let rev = self.update_settings(|settings| {
            set_plugin_permission_mode(&mut settings.extras, key, mode);
        })?;
        set_plugin_permission_mode(&mut self.view_baseline.extras, key, mode);
        Ok(rev)
    }

    pub fn settings_mut(&mut self) -> &mut AppSettings {
        &mut self.envelope.settings
    }

    pub(crate) fn panel_position(&self) -> Result<Option<String>, DomainError> {
        #[cfg(target_os = "macos")]
        if let Some(position) = netcatty_domain::FileVaultStore::desktop_panel_position(&self.root_dir) {
            return position;
        }
        Ok(self.local_ui(netcatty_domain::side_panel::SIDE_PANEL_POSITION_KEY))
    }

    pub(crate) fn set_panel_position(&mut self, position: &str) -> Result<(), DomainError> {
        #[cfg(target_os = "macos")]
        if netcatty_domain::FileVaultStore::save_desktop_panel_position(&self.root_dir, position)? {
            return Ok(());
        }
        self.update_local_ui(netcatty_domain::side_panel::SIDE_PANEL_POSITION_KEY, |saved| {
            *saved = position.to_owned();
        })?;
        Ok(())
    }

    pub fn local_ui<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_value(self.envelope.local_ui.get(name)?.clone()).ok()
    }

    fn privacy_value(env: &SettingsDiskEnvelope) -> Option<&serde_json::Value> {
        let read = |key: &str| env.local_ui.get(key).or_else(|| env.settings.ai.extras.get(key));
        // Select the key before validation. A corrupt shared policy must never fall back.
        read("netcatty_ai_privacy_v1")
            .or_else(|| read("netcatty_ai_external_mcp_redaction_v1"))
    }

    pub(crate) fn privacy_snapshot(&self) -> Option<serde_json::Value> {
        Self::privacy_value(&self.envelope).cloned()
    }

    pub(crate) fn saved_ai_privacy(&self) -> Result<Option<netcatty_domain::ai_privacy::AiPrivacyConfig>, &'static str> {
        self.privacy_snapshot().map(netcatty_domain::ai_privacy::AiPrivacyConfig::parse)
            .transpose()
    }

    pub(crate) fn save_ai_privacy(
        &mut self,
        expected: Option<&serde_json::Value>,
        config: &netcatty_domain::ai_privacy::AiPrivacyConfig,
    ) -> Result<(), DomainError> {
        self.try_update_envelope(|disk| {
            if Self::privacy_value(disk) != expected {
                return Err(DomainError::Storage("AI privacy settings changed on disk".into()));
            }
            disk.local_ui.insert("netcatty_ai_privacy_v1".into(), serde_json::json!(config));
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn publish_ai_privacy(&self) -> Result<(), String> {
        let server = netcatty_transport::external_mcp_loopback::shared();
        match self.saved_ai_privacy() {
            Ok(config) => {
                server.sync_privacy(config.unwrap_or_default());
                Ok(())
            }
            Err(error) => {
                server.invalidate_privacy();
                Err(error.into())
            }
        }
    }

    pub(crate) fn restore_external_mcp(&mut self, start: impl FnOnce(&Self) -> Result<(), String>) -> Result<(), String> {
        if crate::upgrade_pending() {
            return Ok(());
        }
        let privacy = self.publish_ai_privacy();
        let persistent = self.external_mcp_config().mode == netcatty_transport::external_mcp_loopback::ExternalMcpMode::Persistent;
        if self.settings().external_mcp_enabled && persistent && privacy.is_ok() {
            // A transient bind failure must not erase the next launch's intent.
            return start(self);
        }
        netcatty_transport::external_mcp_loopback::shared().stop();
        if self.settings().external_mcp_enabled {
            self.update_settings(|s| s.external_mcp_enabled = false).map_err(|e| e.to_string())?;
            return privacy;
        }
        Ok(())
    }

    pub fn update_local_ui<T: serde::de::DeserializeOwned + serde::Serialize + Default>(
        &mut self, name: &str, edit: impl FnOnce(&mut T),
    ) -> Result<T, DomainError> {
        self.update_local_ui_and_settings(name,|value,_|edit(value))
    }

    pub(crate) fn update_local_ui_and_settings<T:serde::de::DeserializeOwned+serde::Serialize+Default>(
        &mut self,name:&str,edit:impl FnOnce(&mut T,&mut SettingsDiskEnvelope),
    )->Result<T,DomainError>{
        let mut result = None;
        self.try_update_envelope(|env| {
            let mut value = env.local_ui.get(name).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            edit(&mut value,env);
            let encoded=serde_json::to_value(&value).map_err(|e| DomainError::Storage(e.to_string()))?;
            chat_preferences::edited_alias(env,name,&encoded);
            env.local_ui.insert(name.into(),encoded);
            result = Some(value);
            Ok(())
        })?;
        Ok(result.expect("local setting saved"))
    }

    pub fn revision(&self) -> u64 {
        self.envelope.revision
    }

    /// Apply a mutation closure to `AppSettings`, bump revision, and save atomically.
    pub fn update_settings(
        &mut self,
        f: impl FnOnce(&mut AppSettings),
    ) -> Result<u64, DomainError> {
        self.update_envelope(|envelope| f(&mut envelope.settings))
    }

    pub fn reset_custom_shortcuts(&mut self) -> Result<(), DomainError> {
        self.update_shortcut_bindings(BTreeMap::clear)
    }

    pub fn reset_shortcut_for_scheme(&mut self, id: &str, mac: bool) -> Result<(), DomainError> {
        self.update_shortcut_bindings(|bindings| {
            let Some(binding) = bindings.get_mut(id) else { return };
            if mac {
                binding.mac = None;
            } else {
                binding.pc = None;
            }
            if binding.mac.is_none() && binding.pc.is_none() && binding.extra.is_empty() {
                bindings.remove(id);
            }
        })
    }

    pub(crate) fn update_shortcut_extras(
        &mut self,
        id: &str,
        expected: Option<&[KeyBindingExtra]>,
        edit: impl FnOnce(&mut Vec<KeyBindingExtra>),
    ) -> Result<(), DomainError> {
        self.try_update_envelope(|envelope| {
            let bindings = &mut envelope.settings.custom_key_bindings;
            let binding = bindings.entry(id.to_owned()).or_default();
            if expected.is_some_and(|expected| binding.extra != expected) {
                return Err(DomainError::Validation(
                    "The additional shortcuts changed in another window.".into(),
                ));
            }
            edit(&mut binding.extra);
            if binding.extra.is_empty() && binding.mac.is_none() && binding.pc.is_none() {
                bindings.remove(id);
            }
            Ok(())
        })?;
        // Keep the form's primary shortcuts based on the values it actually displayed.
        let latest = self.envelope.settings.custom_key_bindings.get(id);
        let shortcuts = &mut self.view_baseline.custom_key_bindings;
        let binding = shortcuts.entry(id.to_owned()).or_default();
        binding.extra = latest.map(|binding| binding.extra.clone()).unwrap_or_default();
        if binding.extra.is_empty() && binding.mac.is_none() && binding.pc.is_none() {
            shortcuts.remove(id);
        }
        Ok(())
    }

    fn update_shortcut_bindings(
        &mut self,
        update: impl Fn(&mut BTreeMap<String, KeyBinding>),
    ) -> Result<(), DomainError> {
        self.update_settings(|settings| update(&mut settings.custom_key_bindings))?;
        // A later save from this form must compare against the completed reset.
        update(&mut self.view_baseline.custom_key_bindings);
        Ok(())
    }

    /// A settings window supplies its full form, including controls it has never changed.
    /// Compare it to the last form saved by this handle before applying it to disk.
    pub fn save_window_form(&mut self, fill:impl FnOnce(&mut AppSettings))->Result<u64,DomainError>{
        let mut proposed=self.view_baseline.clone();
        fill(&mut proposed);
        let serialize=|value:&AppSettings|serde_json::to_value(value).map_err(|e|DomainError::Storage(e.to_string()));
        let mut before=serialize(&self.view_baseline)?;
        let after=serialize(&proposed)?;
        let revision=self.try_update_envelope(|disk|{
            let latest=serialize(&disk.settings)?;
            // Session logs and the full form can independently create the first system preferences.
            if before.get("systemPrefs").is_none() && after["systemPrefs"].is_object() && latest["systemPrefs"].is_object() {
                before["systemPrefs"] = serde_json::json!({});
            }
            // OSC 7337 approvals can create the editor map while the
            // settings form is open. Merge independent host keys on first use.
            if after["externalEditor"]["trustedHosts"].is_object()
                && latest["externalEditor"]["trustedHosts"].is_object()
                && before["externalEditor"]["trustedHosts"].is_null()
                && (before["externalEditor"].is_null() || before["externalEditor"].is_object())
            {
                before["externalEditor"]["trustedHosts"] = serde_json::json!({});
            }
            let merged=super::merge_fields::merge_field("", Some(&before),Some(&after),Some(&latest))?;
            disk.settings=serde_json::from_value(merged.expect("settings record is present")).map_err(|e|DomainError::Storage(e.to_string()))?;
            Ok(())
        })?;
        self.view_baseline=proposed;
        Ok(revision)
    }

    fn update_envelope(&mut self,f:impl FnOnce(&mut SettingsDiskEnvelope))->Result<u64,DomainError>{
        self.try_update_envelope(|env|{f(env);Ok(())})
    }

    fn lock_settings(&self) -> Result<File, DomainError> {
        let error = |e: std::io::Error| DomainError::Storage(format!("lock settings: {e}"));
        let lock = Self::lock_file(&self.root_dir).map_err(error)?;
        lock.lock().map_err(error)?;
        Ok(lock)
    }

    pub(super) fn try_update_envelope(&mut self, f: impl FnOnce(&mut SettingsDiskEnvelope)->Result<(),DomainError>) -> Result<u64, DomainError> {
        let _lock = self.lock_settings()?;
        let mut latest = Self::open_in_dir(self.root_dir.clone())?;
        let restore_was_enabled = latest.restore_previous_session();
        let previous=latest.envelope.settings.clone();
        f(&mut latest.envelope)?;
        netcatty_domain::appearance::window_opacity::remember_change(
            previous.window_opacity,
            &mut latest.envelope.settings,
        );
        cloud_preferences::record_changes(&previous,&mut latest.envelope)?;
        latest.envelope.revision += 1;
        let restore_enabled = latest.restore_previous_session();
        // A previous shutdown may have interrupted cleanup. Never expose that
        // snapshot on re-enable, even if the previous unlink failed.
        if !restore_was_enabled && restore_enabled {
            latest.clear_session_restore()?;
        }
        latest.save()?;
        self.envelope = latest.envelope;
        // Match Electron's setter order: persist the opt-out first, then
        // remove the local data while delayed writers are still excluded.
        if restore_was_enabled && !restore_enabled {
            self.clear_session_restore()?;
        }
        Ok(self.envelope.revision)
    }

    pub fn save_custom_theme_changes(
        &mut self,
        before: Vec<serde_json::Value>,
        after: Vec<serde_json::Value>,
    ) -> Result<Vec<serde_json::Value>, DomainError> {
        let before = serde_json::Value::Array(before);
        let after = serde_json::Value::Array(after);
        self.try_update_envelope(|env| {
            let disk =
                serde_json::Value::Array(std::mem::take(&mut env.settings.custom_terminal_themes));
            let merged = super::merge_fields::merge_field(
                "customTerminalThemes",
                Some(&before),
                Some(&after),
                Some(&disk),
            )?;
            if let Some(serde_json::Value::Array(items)) = merged {
                env.settings.custom_terminal_themes = items
            }
            Ok(())
        })?;
        Ok(self.envelope.settings.custom_terminal_themes.clone())
    }

    /// Atomically persist `settings.json`.
    pub fn save(&self) -> Result<(), DomainError> {
        let mut json = serde_json::to_value(&self.envelope).map_err(|e| DomainError::Storage(e.to_string()))?;
        #[cfg(target_os="macos")]
        if let Some(path)=netcatty_domain::FileVaultStore::desktop_lock_path(&self.root_dir){
            netcatty_domain::FileVaultStore::save_desktop_ai(
                &self.root_dir, &self.view_baseline.ai, &mut json["settings"]["ai"]
            )?;
            desktop_lock::save(&path,&self.envelope)?;
            json["appLockVerifier"]=serde_json::Value::Null;
            json["settings"]["appLockEnabled"]=false.into();
        }
        netcatty_domain::storage::electron::pack_settings(&mut json)?;
        let bytes = serde_json::to_vec_pretty(&json)
            .map_err(|e| DomainError::Storage(format!("serialize settings: {e}")))?;
        write_atomic(&self.root_dir.join(SETTINGS_FILE_NAME), &bytes)
    }

    // -----------------------------------------------------------------------
    // App Lock (PBKDF2-HMAC-SHA256 — never stores plaintext passcode)
    // -----------------------------------------------------------------------

    // -----------------------------------------------------------------------
    // Session Restore Snapshot (`session-restore.json`)
    // -----------------------------------------------------------------------

    pub(crate) fn startup_landing(&self) -> &'static str {
        match self.settings().extras.get("systemPrefs")
            .and_then(|p| p.get("startupLanding")).and_then(serde_json::Value::as_str)
        {
            Some("local-terminal") => "local-terminal",
            _ => "vault",
        }
    }

    pub(crate) fn restore_previous_session(&self) -> bool {
        self.settings().extras.get("systemPrefs").and_then(|p|p.get("restorePreviousSession")).and_then(serde_json::Value::as_bool).unwrap_or(true)
    }

    pub(crate) fn restore_terminal_cwd(&self) -> bool {
        self.settings().extras.get("systemPrefs").and_then(|p|p.get("restoreTerminalCwd")).and_then(serde_json::Value::as_bool).unwrap_or(false)
    }

    pub fn save_session_restore(
        &self,
        active_tab_id: Option<&str>,
        work_tabs: &[WorkTabItem],
    ) -> Result<(), DomainError> {
        self.save_session_restore_with_ports(active_tab_id,work_tabs,&std::collections::HashMap::new())
    }

    pub fn save_session_restore_with_ports(
        &self,
        active_tab_id: Option<&str>,
        work_tabs: &[WorkTabItem],
        selections: &std::collections::HashMap<String, (crate::model::HostProtocol, u16)>,
    ) -> Result<(), DomainError> {
        self.save_session_launches(active_tab_id,work_tabs,selections,&Default::default())
    }

    pub fn save_session_launches(&self,active_tab_id:Option<&str>,work_tabs:&[WorkTabItem],selections:&std::collections::HashMap<String,(crate::model::HostProtocol,u16)>,local:&std::collections::HashMap<String,netcatty_domain::models::settings::RestoredLocalShell>)->Result<(),DomainError>{
        self.save_session_workspaces(active_tab_id, work_tabs, selections, local, &Default::default(), Default::default())
    }

    pub fn save_session_workspaces(
        &self,
        active_tab_id: Option<&str>,
        work_tabs: &[WorkTabItem],
        selections: &std::collections::HashMap<String, (crate::model::HostProtocol, u16)>,
        local: &std::collections::HashMap<String, netcatty_domain::models::settings::RestoredLocalShell>,
        desktop_clones: &std::collections::HashMap<String, netcatty_domain::models::settings::DesktopRestoreSource>,
        mut workspaces: std::collections::BTreeMap<String, super::workspace_runtime::RestoredWorkspace>,
    ) -> Result<(), DomainError> {
        self.session_base.lock().take();
        // The preference check and snapshot publication must be serialized
        // with the settings window disabling restore.
        let _lock = self.lock_settings()?;
        if !Self::open_in_dir(self.root_dir.clone())?.restore_previous_session() {
            return self.clear_session_restore();
        }
        let tabs: Vec<SessionRestoreTab> = work_tabs
            .iter()
            .filter_map(|t| {
                let tab_can_restore = t.host_id.is_some() || t.kind == WorkTabKind::Local;
                if let Some(layout) = workspaces.get_mut(&t.id) {
                    if !layout.prune_ephemeral_panes() {
                        return None;
                    }
                    // Keep an intentionally empty workspace and its chat anchor, but
                    // never convert a pruned temporary connection into a placeholder.
                    if layout.explicit_workspace && layout.panes.is_empty()
                        && matches!(&layout.root, netcatty_terminal::workspace::SplitWorkspaceNode::Split { children, .. } if children.is_empty())
                    {
                        return Some(empty_workspace_tab(t.id.clone(), t.title.clone()));
                    }
                    if !tab_can_restore && layout.explicit_workspace {
                        let first = layout.root.collect_session_ids().into_iter().next()?;
                        let pane = layout.panes.get(&first)?;
                        return Some(SessionRestoreTab {
                            tab_id: t.id.clone(),
                            title: layout.custom_name.clone().unwrap_or_else(|| "Workspace".into()),
                            ..pane.clone()
                        });
                    }
                }
                if !tab_can_restore {
                    return None;
                }
                let protocol = match t.kind {
                    WorkTabKind::Log => return None,
                    WorkTabKind::Ssh => "ssh",
                    WorkTabKind::Local => "local",
                    WorkTabKind::Rdp => "rdp",
                    WorkTabKind::Vnc => "vnc",
                };
                let single_pane = workspaces.get(&t.id)
                    .filter(|workspace| !workspace.explicit_workspace)
                    .and_then(|workspace| workspace.panes.get(&workspace.focused_session_id));
                let require_fresh_connection = single_pane.is_some_and(|pane| pane.require_fresh_connection);
                let desktop_clone = desktop_clones.get(&t.id);
                Some(SessionRestoreTab {
                    ephemeral_host: false,
                    require_fresh_connection: desktop_clone.map_or(require_fresh_connection, |d| d.require_fresh_connection),
                    desktop_companion: desktop_clone.and_then(|d| d.companion.clone()),
                    serial_config: single_pane.and_then(|pane| pane.serial_config.clone()),
                    ssh_transport: single_pane.and_then(|pane| pane.ssh_transport.clone()),
                    network_target: desktop_clone.map(|d| d.target.clone())
                        .or_else(|| single_pane.filter(|pane| pane.protocol == "et" || pane.ssh_transport.is_some())
                            .and_then(|pane| pane.network_target.clone())),
                    local:local.get(&t.id).cloned().unwrap_or_default(),
                    selected_port: desktop_clone.and_then(|d| d.target.port)
                        .or_else(|| selections.get(&t.id).map(|s| s.1)),
                    tab_id: t.id.clone(),
                    title: t.title.clone(),
                    protocol: selections
                        .get(&t.id)
                        .map(|s| s.0.as_str())
                        .or_else(|| single_pane.map(|pane| pane.protocol.as_str()))
                        .unwrap_or(protocol)
                        .to_owned(),
                    host_id: t.host_id.clone(),
                    address: t.address.clone(),
                    distro: t.distro.clone(),
                    last_cwd: None,
                })
            })
            .collect();
        // A temporary quick connection has no saved tab. Its pane layout contains
        // hostnames and directory paths and must follow the same exclusion.
        workspaces.retain(|id, _| tabs.iter().any(|tab| tab.tab_id == *id));
        let snap = SessionRestoreSnapshot {
            workspaces,
            saved_at_ms: Utc::now().timestamp_millis(),
            active_tab_id: active_tab_id.map(|id| {
                if id != crate::model::VAULT_TAB_ID && id != crate::model::SFTP_TAB_ID
                    && !tabs.iter().any(|tab| tab.tab_id == id)
                {
                    crate::model::VAULT_TAB_ID.to_string()
                } else {
                    id.to_string()
                }
            }),
            tabs,
        };
        self.publish_session_base(snap)
    }

    pub fn load_session_restore(&self) -> Result<SessionRestoreSnapshot<super::workspace_runtime::RestoredWorkspace>, DomainError> {
        let _lock = self.lock_settings()?;
        let latest = Self::open_in_dir(self.root_dir.clone())?;
        let path = self.root_dir.join(SESSION_RESTORE_FILE_NAME);
        if !latest.restore_previous_session() {
            latest.clear_session_restore()?;
        } else {
            #[cfg(target_os = "macos")]
            latest.seed_desktop_session(&path)?;
        }
        if !latest.restore_previous_session() || !path.exists() {
            return Ok(SessionRestoreSnapshot { workspaces: Default::default(), saved_at_ms: 0, active_tab_id: None, tabs: Vec::new() });
        }
        let raw = fs::read(&path)
            .map_err(|e| DomainError::Storage(format!("read {}: {e}", path.display())))?;
        let mut snapshot: SessionRestoreSnapshot<super::workspace_runtime::RestoredWorkspace> =
            serde_json::from_slice(&raw)
                .map_err(|e| DomainError::Storage(format!("parse {}: {e}", path.display())))?;
        for tab in &mut snapshot.tabs {
            // Old standalone protocol selections had a generated tab ID and an explicit tab port.
            // Pane ports alone cannot identify this choice because every SSH dial recorded one.
            if tab.ssh_transport.is_some() || tab.protocol != "ssh" || tab.selected_port.is_none()
                || tab.tab_id.strip_prefix("tab-").and_then(|id| uuid::Uuid::parse_str(id).ok()).is_none()
            {
                continue;
            }
            let selection = netcatty_domain::models::settings::SessionSshTransport {
                protocol: Some(netcatty_domain::models::BuiltInHostProtocol::Ssh),
                mosh_enabled: Some(false),
                et_enabled: Some(false),
            };
            if let Some(workspace) = snapshot.workspaces.get_mut(&tab.tab_id) {
                if workspace.explicit_workspace || workspace.panes.len() != 1 {
                    continue;
                }
                let Some(pane) = workspace.panes.get_mut(&workspace.focused_session_id) else { continue };
                if pane.host_id != tab.host_id || pane.protocol != "ssh" || pane.selected_port != tab.selected_port {
                    continue;
                }
                pane.ssh_transport.get_or_insert_with(|| selection.clone());
            }
            tab.ssh_transport = Some(selection);
        }
        // Older detached tabs stored the parent tab's host alongside the true pane's launch record.
        let before = snapshot.tabs.len();
        snapshot.tabs.retain_mut(|tab| {
            let Some(pane) = snapshot.workspaces.get(&tab.tab_id)
                .filter(|workspace| workspace.panes.len() == 1)
                .and_then(|workspace| workspace.panes.get(&workspace.focused_session_id))
                .filter(|pane| pane.host_id != tab.host_id)
                .filter(|pane| pane.host_id.is_some() || tab.tab_id.starts_with("tab-detached-"))
            else { return true };
            let repaired = SessionRestoreTab {
                tab_id: tab.tab_id.clone(),
                title: tab.title.clone(),
                ..pane.clone()
            };
            *tab = repaired;
            tab.host_id.is_some() || tab.protocol == "local"
        });
        if snapshot.tabs.len() != before {
            snapshot.workspaces.retain(|id, _| snapshot.tabs.iter().any(|tab| tab.tab_id == *id));
            if snapshot.active_tab_id.as_ref().is_some_and(|id| {
                id != crate::model::VAULT_TAB_ID && id != crate::model::SFTP_TAB_ID &&
                    !snapshot.tabs.iter().any(|tab| tab.tab_id == *id)
            }) {
                snapshot.active_tab_id = Some(crate::model::VAULT_TAB_ID.into());
            }
        }
        Ok(snapshot)
    }

    pub fn clear_session_restore(&self) -> Result<(), DomainError> {
        self.session_base.lock().take();
        #[cfg(target_os = "macos")]
        self.finish_desktop_session_import()?;
        let path = self.root_dir.join(SESSION_RESTORE_FILE_NAME);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(DomainError::Storage(format!("remove {}: {e}", path.display()))),
        }
    }
}

fn set_plugin_permission_mode(
    extras: &mut BTreeMap<String, serde_json::Value>,
    key: &str,
    mode: &str,
) {
    let prefs = extras
        .entry("pluginPrefs".to_owned())
        .or_insert_with(|| serde_json::json!({}));
    if !prefs.is_object() {
        *prefs = serde_json::json!({});
    }
    let modes = prefs
        .as_object_mut()
        .expect("pluginPrefs object")
        .entry("permissionModes".to_owned())
        .or_insert_with(|| serde_json::json!({}));
    if !modes.is_object() {
        *modes = serde_json::json!({});
    }
    modes
        .as_object_mut()
        .expect("permissionModes object")
        .insert(key.to_owned(), serde_json::Value::String(mode.to_owned()));
}

fn empty_workspace_tab(tab_id: String, title: String) -> SessionRestoreTab {
    SessionRestoreTab {
        tab_id, title, protocol: "ssh".into(), host_id: None, ephemeral_host: false, desktop_companion: None,
        require_fresh_connection: false, network_target: None, ssh_transport: None,
        serial_config: None, local: Default::default(), selected_port: None,
        address: None, distro: None, last_cwd: None,
    }
}

pub(crate) fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), DomainError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| DomainError::Storage(format!("create dir {}: {e}", parent.display())))?;
    }
    write_atomic_checked(target, bytes, || true)
}

/// Dialog-backed destinations may lose their grant while a temporary file
/// is written. Recheck immediately before publishing and never recreate a
/// missing destination directory on behalf of an external caller.
pub(crate) fn write_atomic_checked(
    target: &Path,
    bytes: &[u8],
    authorized: impl Fn() -> bool,
) -> Result<(), DomainError> {
    if !authorized() {
        return Err(DomainError::Storage("Destination unavailable".into()));
    }
    let mut file = netcatty_transport::atomic_file::AtomicFile::new(target)
        .map_err(|e| DomainError::Storage(format!("create {}: {e}", target.display())))?;
    file.append(bytes)
        .map_err(|e| DomainError::Storage(format!("write {}: {e}", target.display())))?;
    file.publish(authorized)
        .map_err(|e| DomainError::Storage(format!("publish {}: {e}", target.display())))
}

/// Change only fields edited by this client, preserving imported theme metadata
/// and records that this version cannot display.
pub(crate) fn apply_custom_theme_edits(
    raw: &[serde_json::Value],
    before: &[serde_json::Value],
    after: Vec<serde_json::Value>,
) -> Vec<serde_json::Value> {
    use serde_json::Value;
    fn patch(raw: &mut Value, old: &Value, new: &Value) {
        if old == new {
            return;
        }
        if let (Some(raw), Some(old), Some(new)) =
            (raw.as_object_mut(), old.as_object(), new.as_object())
        {
            for k in old.keys().filter(|k| !new.contains_key(*k)) {
                raw.remove(k);
            }
            for (k, v) in new {
                if let Some(prior) = old.get(k) {
                    if prior != v {
                        patch(raw.entry(k).or_insert(Value::Null), prior, v);
                    }
                } else {
                    raw.insert(k.clone(), v.clone());
                }
            }
        } else {
            *raw = new.clone()
        }
    }
    let mut result = raw.to_vec();
    result.retain(|r| {
        !before.iter().any(|v| v["id"] == r["id"]) || after.iter().any(|v| v["id"] == r["id"])
    });
    for row in after {
        match (
            result.iter_mut().find(|v| v["id"] == row["id"]),
            before.iter().find(|v| v["id"] == row["id"]),
        ) {
            (Some(raw), Some(old)) => patch(raw, old, &row),
            (None, _) => result.push(row),
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod tests;
