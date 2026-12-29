//! The vault snapshot owns the last set of incoming cloud preferences. Reopening a
//! profile reconciles that record even if the app quit immediately after the vault write.
use super::*;
use netcatty_domain::{models::SyncPayload, storage::FileVaultStore};
use netcatty_settings_core::cloud_preferences::{apply_changes, normalize_preference_wire, put, read_fields, Fields, TERMINAL};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

const TOUCHED: &str = "explicitCloudPreferences";
const OBSERVED_RESTORE: &str = "observedLocalRestoreId";
const OBSERVED: &str = "observedCloudPreferences";

fn json_error(e: serde_json::Error) -> DomainError {
    DomainError::Storage(e.to_string())
}

fn explicit(env: &SettingsDiskEnvelope) -> BTreeSet<String> {
    env.local_ui
        .get(TOUCHED)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}
pub(super) fn record_changes(
    previous: &AppSettings,
    env: &mut SettingsDiskEnvelope,
) -> Result<(), DomainError> {
    if previous == &env.settings {
        return Ok(());
    }
    let before = read_fields(&serde_json::to_value(previous).map_err(json_error)?, true);
    let after = read_fields(
        &serde_json::to_value(&env.settings).map_err(json_error)?,
        true,
    );
    let mut touched = explicit(env);
    for key in before.keys().chain(after.keys()) {
        if before.get(key) != after.get(key) {
            touched.insert(key.clone());
        }
    }
    if !touched.is_empty() {
        env.local_ui.insert(
            TOUCHED.into(),
            serde_json::to_value(touched).map_err(json_error)?,
        );
    }
    Ok(())
}

#[derive(Deserialize, Default)]
struct SnapshotPrefs {
    #[serde(default, rename = "localRestoreId")]
    restore_id: Option<String>,
    #[serde(default)]
    payload: VaultPrefs,
}
#[derive(Deserialize, Default)]
struct VaultPrefs {
    #[serde(default)]
    settings: Value,
}
type FileStamp = (SystemTime, u64);
type Incoming = (Option<String>, Fields);
type Cache = BTreeMap<PathBuf, (FileStamp, Incoming)>;
static CACHED: OnceLock<Mutex<Cache>> = OnceLock::new();

fn incoming(dir: &Path) -> Result<Incoming, DomainError> {
    let path = FileVaultStore::with_dir(dir.into()).vault_file_path();
    let read = File::open(&path);
    let file = match read {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((None, Fields::new())),
        Err(e) => return Err(DomainError::Storage(e.to_string())),
    };
    let metadata = file
        .metadata()
        .map_err(|e| DomainError::Storage(e.to_string()))?;
    let stamp = (
        metadata
            .modified()
            .map_err(|e| DomainError::Storage(e.to_string()))?,
        metadata.len(),
    );
    let cache = CACHED.get_or_init(Default::default);
    if let Some((cached, fields)) = cache.lock().unwrap().get(dir) {
        if stamp == *cached {
            return Ok(fields.clone());
        }
    }
    let mut snapshot: SnapshotPrefs =
        serde_json::from_reader(std::io::BufReader::new(file)).map_err(json_error)?;
    normalize_preference_wire(&mut snapshot.payload.settings);
    let fields = (snapshot.restore_id, read_fields(&snapshot.payload.settings, false));
    let mut cached = cache.lock().unwrap();
    if cached.len() >= 64 && !cached.contains_key(dir) {
        cached.pop_first();
    }
    cached.insert(dir.into(), (stamp, fields.clone()));
    Ok(fields)
}

pub(super) fn reconcile(dir: &Path, env: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    // A damaged vault must not prevent opening Settings to recover from a backup.
    let Ok((restore_id, next)) = incoming(dir) else {
        return Ok(());
    };
    // Unlike subsequent syncs, explicit Restore applies every supplied
    // preference even when its value matches the last observed cloud value.
    let restored = restore_id.as_deref().is_some_and(|id|
        env.local_ui.get(OBSERVED_RESTORE).and_then(Value::as_str) != Some(id));
    let mut prior: Fields = env
        .local_ui
        .get(OBSERVED)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    if restored {
        netcatty_settings_core::cloud_preferences::reset_restore_baseline(&mut prior);
    }
    if !restored && prior == next {
        return Ok(());
    }
    let original = env.settings.clone();
    env.settings = apply_changes(&original, &prior, &next).map_err(json_error)?;
    if restored {
        super::catty_restore::check(&original, env, dir);
    }
    if next
        .iter()
        .any(|(field, value)| field.starts_with("ai/") && prior.get(field) != Some(value))
    {
        super::chat_preferences::normalize_incoming(&mut env.settings, restored);
    }
    reconcile_inbound_auto_close_on_exit(&mut env.settings);
    record_changes(&original, env)?;
    if let Some(id) = restore_id {
        env.local_ui.insert(OBSERVED_RESTORE.into(), id.into());
    }
    env.local_ui.insert(
        OBSERVED.into(),
        serde_json::to_value(next).map_err(json_error)?,
    );
    Ok(())
}

impl SettingsRuntime {
    pub(crate) fn auto_sync_enabled(&self) -> bool {
        let extras = &self.settings().extras;
        ["syncPrefs", "syncConfig"].into_iter().find_map(|key| {
            let source = extras.get(key)?;
            source.get("autoSyncEnabled").or_else(|| source.get("autoSync"))?.as_bool()
        }).unwrap_or(false)
    }

    pub(crate) fn active_restore_deadline(&self, now_ms: i64) -> Option<i64> {
        let deadline = self.settings().extras.get("vaultRestoreInProgressUntil")?.as_i64()?;
        netcatty_domain::sync::evaluate_restore_in_progress(Some(deadline), now_ms)
            .0.then_some(deadline)
    }

    pub(crate) fn clear_expired_restore(&mut self, now_ms: i64) {
        let key = "vaultRestoreInProgressUntil";
        let Some(deadline) = self.settings().extras.get(key).and_then(Value::as_i64) else {
            return;
        };
        if deadline > 0 && self.active_restore_deadline(now_ms).is_none() {
            // Recheck under the settings lock. Another window may have renewed its lease.
            let _ = self.update_settings(|settings| {
                if settings.extras.get(key).and_then(Value::as_i64) == Some(deadline) {
                    settings.extras.remove(key);
                }
            });
        }
    }

    pub(crate) fn export_cloud_preferences(
        &self,
        payload: &mut SyncPayload,
    ) -> Result<(), DomainError> {
        self.export_preferences(payload, false)
    }

    pub(crate) fn export_preferences(
        &self,
        payload: &mut SyncPayload,
        before_restore: bool,
    ) -> Result<(), DomainError> {
        let fields = read_fields(
            &serde_json::to_value(self.settings()).map_err(json_error)?,
            true,
        );
        static DEFAULTS: OnceLock<Fields> = OnceLock::new();
        let defaults = DEFAULTS.get_or_init(|| {
            read_fields(
                &serde_json::to_value(AppSettings::default()).expect("default preferences"),
                true,
            )
        });
        let touched = explicit(&self.envelope);
        // Electron distinguishes an explicitly emptied list from a missing setting.
        #[cfg(target_os="macos")]
        let touched = {
            let mut touched=touched;
            if FileVaultStore::desktop_has_providers(&self.root_dir)? {
                touched.insert("ai/providers".into());
            }
            touched
        };
        let mut wire = payload
            .raw_settings_json
            .clone()
            .unwrap_or_else(|| Value::Object(Map::new()));
        if payload.raw_settings_json.is_none() {
            if let Some(existing) = &payload.settings {
                let partial =
                    read_fields(&serde_json::to_value(existing).map_err(json_error)?, true);
                for (field, value) in partial {
                    if defaults.get(&field) != Some(&value) {
                        put(&mut wire, &field, value, false);
                    }
                }
            }
        }
        if !wire.is_object() {
            return Err(DomainError::Validation(
                "Cloud preference record is not an object".into(),
            ));
        }
        for (field, value) in &fields {
            if touched.contains(field) || defaults.get(field) != Some(value) {
                put(&mut wire, field, value.clone(), false);
            }
        }
        for absent in touched.iter().filter(|f| !fields.contains_key(*f)) {
            if absent == "defaultProxyProfileId" {
                put(&mut wire, absent, Value::String(String::new()), false);
            } else if let Some((parent, key)) = absent.split_once('/') {
                if let Some(object) = wire.get_mut(parent).and_then(Value::as_object_mut) {
                    object.remove(key);
                }
            } else {
                wire.as_object_mut().unwrap().remove(absent);
            }
        }
        // Explicitly enabling auto-close must carry its marker even though
        // the marker itself is the default and would otherwise be omitted.
        if self.settings().terminal_settings.auto_close_on_exit
            && self.settings().auto_close_on_exit_default_migrated
        {
            wire["autoCloseOnExitDefaultMigrated"] = true.into();
        }
        normalize_preference_wire(&mut wire);
        // Old GPUI snapshots could contain a complete native settings envelope.
        // These fields are device-owned in the original application's collector.
        let wire_object = wire.as_object_mut().expect("validated record");
        for key in [
            "windowOpacity",
            "windowBackgroundBlur",
            "appLockEnabled",
            "externalMcpEnabled",
            "autoSyncIntervalMinutes",
            "syncPrefs",
            "cloudProviderConnections",
            "appLockVerifier",
            "netcatty_snippet_var_values_v1",
            "netcatty_update_last_check_v1",
            "netcatty_update_latest_release_v1",
            "netcatty_update_dismissed_version_v1",
            "netcatty_auto_update_enabled_v1",
        ] {
            wire_object.remove(key);
        }
        if let Some(system) = wire_object.get_mut("systemPrefs").and_then(Value::as_object_mut) {
            system.remove("autoUpdateEnabled");
            if system.is_empty() {
                wire_object.remove("systemPrefs");
            }
        }
        if let Some(t) = wire_object
            .get_mut("terminalSettings")
            .and_then(Value::as_object_mut)
        {
            t.retain(|name, _| TERMINAL.contains(&name.as_str()));
        }
        if let Some(ai) = wire_object.get_mut("ai").and_then(Value::as_object_mut) {
            ai.remove("externalAgents");
            ai.remove("webSearch");
        }
        // Missing preferences inherit the live value on restore. An undo snapshot
        // must therefore include host-list defaults, without creating an empty backup.
        if before_restore
            && (!wire_object.is_empty() || !payload.is_effectively_empty() || !payload.known_hosts.is_empty())
        {
            for key in [
                "showRecentHosts",
                "showOnlyUngroupedHostsInRoot",
                "hostClickBehavior",
                "showSftpTab",
            ] {
                if let Some(value) = fields.get(key) {
                    wire_object.insert(key.into(), value.clone());
                }
            }
        }
        if !wire_object.is_empty() {
            payload.settings = serde_json::from_value(wire.clone()).ok();
            payload.raw_settings_json = Some(wire);
        } else {
            payload.settings = None;
            payload.raw_settings_json = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::vault_runtime::VaultRuntime;
    use serde_json::json;

    #[test]
    fn device_local_snippet_arguments_and_release_cache_never_leave_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let mut data = SyncPayload::default();
        data.raw_settings_json = Some(json!({
            "netcatty_snippet_var_values_v1":{"snippet":{"key":"local"}},
            "netcatty_update_last_check_v1":123,
            "netcatty_update_latest_release_v1":{"body":"local"},
            "netcatty_update_dismissed_version_v1":"1.0",
            "netcatty_auto_update_enabled_v1":false,
            "systemPrefs":{"autoUpdateEnabled":false,"futureField":true},
            "otherPeerSetting":123
        }));
        prefs.export_cloud_preferences(&mut data).unwrap();
        assert_eq!(data.raw_settings_json.unwrap(), json!({"otherPeerSetting":123,"systemPrefs":{"futureField":true}}));
    }

    #[test]
    fn offline_portable_old_preferences_between_profiles() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let mut old = SettingsDiskEnvelope::default();
        old.settings.theme = "light".into();
        old.settings.window_opacity = 0.63;
        old.settings.terminal_settings.scrollback = 7345;
        old.settings.extras.insert("externalEditor".into(), json!({"defaultEditor":"source-only"}));
        fs::write(source.path().join(SETTINGS_FILE_NAME), serde_json::to_vec(&old).unwrap()).unwrap();
        let mut data = SyncPayload::default();
        SettingsRuntime::open_in_dir(source.path().into()).unwrap().export_cloud_preferences(&mut data).unwrap();
        let raw = data.raw_settings_json.as_mut().unwrap();
        assert!(!raw.to_string().contains("source-only"));
        assert!(raw.get("windowOpacity").is_none());
        raw["terminalFontSize"] = json!("invalid-legacy");
        raw["windowOpacity"] = json!(0.22);
        SettingsRuntime::open_in_dir(target.path().into()).unwrap().update_settings(|s| {
            s.window_opacity = 0.81;
            s.terminal_font_size = 19.;
            s.theme = "dark".into();
        }).unwrap();
        VaultRuntime::open_in_dir(target.path().into(), true).unwrap().replace_payload(data).unwrap();
        for _ in 0..2 {
            let restored = SettingsRuntime::open_in_dir(target.path().into()).unwrap();
            assert_eq!(restored.settings().theme, "light");
            assert_eq!(restored.settings().terminal_settings.scrollback, 7345);
            assert_eq!(restored.settings().terminal_font_size, 19.);
            assert_eq!(restored.settings().window_opacity, 0.81);
        }
    }

    #[test]
    fn selects_portable_preferences_from_old_native_profiles_and_tracks_resets() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut legacy = SettingsDiskEnvelope::default();
        legacy.settings.theme = "light".into();
        legacy.settings.extras.insert("externalEditor".into(), json!({
            "defaultEditor":"custom","editors":{"custom":{"executablePath":"/local-only/editor"}},
            "trustedHosts":{"private-host":"allow"}
        }));
        legacy.settings.window_opacity = 0.72;
        legacy.settings.ai.extras.insert(
            "externalAgents".into(),
            json!([{"command":"/local/private/path"}]),
        );
        legacy
            .settings
            .ai
            .extras
            .insert("providersSecret".into(), json!("local-only"));
        legacy
            .settings
            .ai
            .extras
            .insert("agentModelMap".into(), json!({"catty":"test-model"}));
        legacy
            .settings
            .extras
            .insert("cloudProviderConnections".into(), json!({"local":"value"}));
        fs::write(
            dir.join(SETTINGS_FILE_NAME),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        let mut settings = SettingsRuntime::open_in_dir(dir.into()).unwrap();
        let collect = |settings: &SettingsRuntime| {
            let mut data = SyncPayload::default();
            settings.export_cloud_preferences(&mut data).unwrap();
            data.raw_settings_json.unwrap()
        };
        let projected = collect(&settings);
        assert_eq!(projected["theme"], "light");
        assert_eq!(projected["ai"]["agentModelMap"]["catty"], "test-model");
        assert!(projected["ai"].get("externalAgents").is_none());
        assert!(projected["ai"].get("providersSecret").is_none());
        assert!(projected.get("externalEditor").is_none());
        assert!(!projected.to_string().contains("/local-only/editor"));
        assert!(!projected.to_string().contains("private-host"));
        assert!(projected.get("windowOpacity").is_none());
        assert!(projected.get("cloudProviderConnections").is_none());
        assert!(projected.get("terminalFontSize").is_none());
        settings
            .update_settings(|s| s.theme = AppSettings::default().theme)
            .unwrap();
        assert_eq!(collect(&settings)["theme"], AppSettings::default().theme);
    }

    #[test]
    fn terminal_input_cloud_patches_round_trip_and_keep_unmentioned_preferences() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        let mut local = SettingsRuntime::open_in_dir(dir.into()).unwrap();
        local.update_settings(|settings| {
            let term = &mut settings.terminal_settings;
            term.multiline_paste_confirm_min_lines = 17;
            term.shift_enter_newline_text = "original".into();
            term.kitty_keyboard_protocol_enabled = true;
        }).unwrap();
        let mut receive = |fields: Value| {
            let mut patch = SyncPayload::default();
            patch.raw_settings_json = Some(json!({"terminalSettings":fields}));
            vault.replace_payload(patch).unwrap();
            SettingsRuntime::open_in_dir(dir.into()).unwrap()
        };
        let restored = receive(json!({
            "shiftEnterNewlineText": null, "multilinePasteConfirmMinLines": 7.5,
            "confirmBeforeMultilinePaste": true, "rendererType": "canvas"
        }));
        let t = &restored.settings().terminal_settings;
        assert_eq!(t.extras["rendererType"], "dom");
        assert_eq!(t.shift_enter_newline_text, r"\e\r");
        assert_eq!(t.multiline_paste_confirm_min_lines, 8);
        assert!(t.confirm_before_multiline_paste && t.kitty_keyboard_protocol_enabled);

        // Opening a profile overlays the current cloud snapshot without
        // writing local settings. Persist the accepted choices before replacing
        // the entire cloud record with a partial record.
        let mut outgoing = SyncPayload::default();
        restored.export_cloud_preferences(&mut outgoing).unwrap();
        let exported = &outgoing.raw_settings_json.unwrap()["terminalSettings"];
        assert_eq!(exported["multilinePasteConfirmMinLines"], 8);
        assert_eq!(exported["shiftEnterNewlineText"], r"\e\r");
        restored.save().unwrap();
        let peer = receive(json!({"shiftEnterNewlineText": "\n"}));
        let t = &peer.settings().terminal_settings;
        assert_eq!(t.shift_enter_newline_text, "\n");
        assert_eq!(t.multiline_paste_confirm_min_lines, 8);
        let mut out = SyncPayload::default();
        peer.export_cloud_preferences(&mut out).unwrap();
        let wire = &out.raw_settings_json.unwrap()["terminalSettings"];
        assert_eq!(wire["shiftEnterNewlineText"], "\n");
        assert_eq!(wire["multilinePasteConfirmMinLines"], 8);
        assert_eq!(wire["rendererType"], "dom");
    }

    #[test]
    fn legacy_terminal_choices_and_explicit_opt_in_round_trip_across_profiles() {
        let source = tempfile::tempdir().unwrap();
        let dir = source.path();
        let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        let mut legacy = SyncPayload::default();
        legacy.raw_settings_json = Some(json!({"terminalSettings":{
            "middleClickPaste":false,"autoCloseOnExit":true,"scrollback":7812
        }}));
        vault.replace_payload(legacy).unwrap();
        let mut local = SettingsRuntime::open_in_dir(dir.into()).unwrap();
        let terminal = &local.settings().terminal_settings;
        assert!(!terminal.auto_close_on_exit);
        assert_eq!(terminal.middle_click_action(), "disabled");
        assert_eq!(terminal.scrollback, 7812);

        local.update_settings(|s| {
            s.terminal_settings.auto_close_on_exit = true;
            s.terminal_settings.middle_click_behavior = "paste".into();
        }).unwrap();
        let mut outgoing = SyncPayload::default();
        local.export_cloud_preferences(&mut outgoing).unwrap();
        let wire = outgoing.raw_settings_json.as_ref().unwrap();
        assert_eq!(wire["autoCloseOnExitDefaultMigrated"], true);
        assert_eq!(wire["terminalSettings"]["middleClickPaste"], true);

        let target = tempfile::tempdir().unwrap();
        let mut peer = VaultRuntime::open_in_dir(target.path().into(), true).unwrap();
        peer.replace_payload(outgoing).unwrap();
        let restored = SettingsRuntime::open_in_dir(target.path().into()).unwrap();
        assert!(restored.settings().terminal_settings.auto_close_on_exit);
        assert_eq!(restored.settings().terminal_settings.middle_click_action(), "paste");
    }

    #[test]
    fn reconciles_partial_wire_settings_and_survives_restart_and_local_overrides() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        let write = |vault: &mut VaultRuntime, raw: Value| {
            let mut p = SyncPayload::default();
            p.raw_settings_json = Some(raw);
            vault.replace_payload(p).unwrap();
        };
        let mut settings = SettingsRuntime::open_in_dir(dir.into()).unwrap();
        settings
            .update_settings(|s| s.window_opacity = 0.79)
            .unwrap();
        let mut remote = json!({"customCSS":".fixture{}","theme":"dark","defaultProxyProfileId":"",
            "terminalFontSize":"bad legacy value","terminalSettings":{"scrollback":9765},
            "windowOpacity":0.30,"ai":{"agentThinkingMap":{"catty":"high"}},"futurePeerField":{"v":2}});
        write(&mut vault, remote.clone());
        let mut recovered = SettingsRuntime::open_in_dir(dir.into()).unwrap();
        assert_eq!(recovered.settings().theme, "dark");
        assert_eq!(
            recovered.settings().custom_css.as_deref(),
            Some(".fixture{}")
        );
        assert_eq!(recovered.settings().default_proxy_profile_id, None);
        assert_eq!(recovered.settings().terminal_settings.scrollback, 9765);
        assert_eq!(recovered.settings().window_opacity, 0.79);
        assert_eq!(
            recovered.settings().ai.extras["agentThinkingMap"]["catty"],
            "high"
        );
        assert_eq!(
            recovered.settings().terminal_font_size,
            AppSettings::default().terminal_font_size
        );
        recovered
            .update_settings(|s| s.theme = "light".into())
            .unwrap();
        assert_eq!(
            SettingsRuntime::open_in_dir(dir.into())
                .unwrap()
                .settings()
                .theme,
            "light"
        );
        remote["terminalFontSize"] = json!(23);
        write(&mut vault, remote);
        let next = SettingsRuntime::open_in_dir(dir.into()).unwrap();
        assert_eq!(next.settings().theme, "light");
        assert_eq!(next.settings().terminal_font_size, 23.);
        assert_eq!(
            vault.cloud_payload().unwrap().raw_settings_json.unwrap()["futurePeerField"]["v"],
            2
        );
    }

    #[test]
    fn local_backup_keeps_device_bindings_when_provider_is_absent() {
        let temp = tempfile::tempdir().unwrap();
        let open = || SettingsRuntime::open_in_dir(temp.path().into()).unwrap();
        let mut vault = VaultRuntime::open_in_dir(temp.path().into(), true).unwrap();
        open().update_settings(|s| {
            s.ai.providers = vec![json!({"id":"lab-one","baseUrl":"https://one.invalid/v1"})];
            s.ai.extras.insert("agentProviderMap".into(), json!({"codex":"source"}));
        }).unwrap();
        let path = vault.create_local_backup("manual").unwrap().unwrap();
        open().update_settings(|s| {
            s.ai.providers.clear();
            s.ai.extras.insert("agentProviderMap".into(), json!({"codex":"target"}));
            s.ai.extras.insert("agentModelMap".into(), json!({"codex":"target-model"}));
        }).unwrap();
        for _ in 0..2 {
            vault.restore_local_backup(&path).unwrap();
            let restored = open();
            let ai = &restored.settings().ai;
            assert_eq!(ai.providers[0]["id"], "lab-one");
            assert_eq!(ai.extras["agentProviderMap"], json!({"codex":"target"}));
            assert_eq!(ai.extras["agentModelMap"], json!({"codex":"target-model"}));
            restored.save().unwrap();
        }
    }

    #[test]
    fn local_backup_captures_live_preferences_including_protective_copy() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let open = || SettingsRuntime::open_in_dir(dir.into()).unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        open().update_settings(|s| {
            s.theme = "dark".into();
            s.terminal_font_size = 23.;
            s.terminal_settings.scrollback = 12345;
            s.window_opacity = 0.76;
        }).unwrap();
        let backup = vault.create_local_backup("manual").unwrap().unwrap();
        open().update_settings(|s| {
            s.theme = "light".into();
            s.terminal_font_size = 19.;
            s.terminal_settings.scrollback = 6789;
            s.window_opacity = 0.87;
        }).unwrap();
        vault.restore_local_backup(&backup).unwrap();
        let restored = open();
        assert_eq!(restored.settings().theme, "dark");
        assert_eq!(restored.settings().terminal_font_size, 23.);
        assert_eq!(restored.settings().terminal_settings.scrollback, 12345);
        assert_eq!(restored.settings().window_opacity, 0.87);
        let protective = vault.list_local_backups().unwrap().into_iter()
            .find(|item| item.reason == "before_restore").unwrap();
        vault.restore_local_backup(&protective.path).unwrap();
        assert_eq!(open().settings().terminal_font_size, 19.);
        assert_eq!(open().settings().theme, "light");
        assert_eq!(open().settings().terminal_settings.scrollback, 6789);
    }

    #[test]
    fn local_backup_undo_restores_host_list_defaults_and_explicit_choices() {
        for initial in [None, Some(false), Some(true)] {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path();
            let open = || SettingsRuntime::open_in_dir(dir.into()).unwrap();
            let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
            let recent = initial.unwrap_or(true);
            let mut source = SyncPayload::default();
            source.raw_settings_json = Some(json!({
                "showRecentHosts": !recent, "showOnlyUngroupedHostsInRoot": recent,
                "showSftpTab": !recent, "hostClickBehavior": "select"
            }));
            vault.replace_payload(source).unwrap();
            let backup = vault.create_local_backup("manual").unwrap().unwrap();
            vault.replace_payload(SyncPayload::default()).unwrap();
            vault.create_snippet_package("local".into()).unwrap();
            open().update_settings(|s| {
                if let Some(value) = initial {
                    s.show_recent_hosts = !value;
                }
                s.window_opacity = 0.72;
            }).unwrap();
            if let Some(value) = initial {
                open().update_settings(|s| {
                    s.show_recent_hosts = value;
                    s.show_only_ungrouped_hosts_in_root = !value;
                    s.show_sftp_tab = value;
                }).unwrap();
            }
            let original = open().settings().clone();
            assert_eq!(original.show_recent_hosts, recent);
            vault.restore_local_backup(&backup).unwrap();
            let restored = open();
            assert_eq!(restored.settings().show_recent_hosts, !recent);
            assert_eq!(restored.settings().show_only_ungrouped_hosts_in_root, recent);
            assert_eq!(restored.settings().show_sftp_tab, !recent);
            restored.save().unwrap();
            let undo = vault.list_local_backups().unwrap().into_iter()
                .find(|item| item.reason == "before_restore").unwrap();
            vault.restore_local_backup(&undo.path).unwrap();
            let reopened = open();
            let s = reopened.settings();
            assert_eq!(s.show_recent_hosts, recent);
            assert_eq!(s.show_only_ungrouped_hosts_in_root, !recent);
            assert_eq!(s.show_sftp_tab, recent);
            assert_eq!(s.host_click_behavior, original.host_click_behavior);
            assert_eq!(s.window_opacity, 0.72);
        }
    }

    #[test]
    fn local_backup_reapplies_same_wire_value_without_overriding_later_edits() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let open = || SettingsRuntime::open_in_dir(dir.into()).unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        let mut p = SyncPayload::default();
        p.raw_settings_json = Some(json!({"terminalFontSize":24}));
        vault.replace_payload(p).unwrap();
        assert_eq!(open().settings().terminal_font_size, 24.);
        let path = vault.create_local_backup("manual").unwrap().unwrap();
        for size in [18., 21.] {
            open().update_settings(|s| s.terminal_font_size = size).unwrap();
            assert_eq!(open().settings().terminal_font_size, size);
            vault.restore_local_backup(&path).unwrap();
            assert_eq!(open().settings().terminal_font_size, 24.);
            open().update_settings(|s| s.terminal_font_size = 16.).unwrap();
            vault.create_snippet_package(format!("edit-{size}")).unwrap();
            assert_eq!(open().settings().terminal_font_size, 16.);
        }
    }

    #[test]
    fn tree_double_click_sync_keeps_local_mode_on_invalid_wire_and_reopens_valid_changes() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let mut local = SettingsRuntime::open_in_dir(source.path().into()).unwrap();
        let mut peer = VaultRuntime::open_in_dir(target.path().into(), true).unwrap();
        let read = || SettingsRuntime::open_in_dir(target.path().into()).unwrap().settings()
            .sftp_tree_double_click_behavior.clone();
        let mut payload = SyncPayload::default();
        payload.raw_settings_json = Some(json!({"sftpTreeDoubleClickBehavior":"invalid", "other":123}));
        local.export_cloud_preferences(&mut payload).unwrap();
        assert_eq!(payload.raw_settings_json.unwrap(), json!({"other":123}));
        for mode in ["expand", "navigate"] {
            local.update_settings(|s| s.sftp_tree_double_click_behavior = mode.into()).unwrap();
            let mut wire = SyncPayload::default();
            local.export_cloud_preferences(&mut wire).unwrap();
            assert_eq!(wire.raw_settings_json.as_ref().unwrap()["sftpTreeDoubleClickBehavior"], mode);
            peer.replace_payload(wire).unwrap();
            assert_eq!(read(), mode);
            for malformed in [json!({}), json!({"sftpTreeDoubleClickBehavior":"open"}),
                json!({"sftpTreeDoubleClickBehavior":null})] {
                let mut wire = SyncPayload::default();
                wire.raw_settings_json = Some(malformed);
                peer.replace_payload(wire).unwrap();
                assert_eq!(read(), mode);
            }
        }
        let mut explicit = SyncPayload::default();
        explicit.raw_settings_json = Some(json!({"sftpTreeDoubleClickBehavior":"expand"}));
        peer.replace_payload(explicit).unwrap();
        assert_eq!(read(), "expand");
        peer.replace_payload(SyncPayload::default()).unwrap();
        assert_eq!(read(), "navigate");
    }

    #[test]
    fn sftp_global_bookmarks_export_and_reconcile_to_disk() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();

        let bookmark = netcatty_domain::models::SftpBookmark {
            id: "bm-1".into(),
            path: "/var/log".into(),
            label: "Logs".into(),
            global: Some(true),
        };
        let mut src_settings = SettingsRuntime::open_in_dir(source.path().into()).unwrap();
        src_settings
            .update_settings(|s| s.sftp_global_bookmarks = vec![bookmark.clone()])
            .unwrap();

        let mut payload = SyncPayload::default();
        src_settings.export_cloud_preferences(&mut payload).unwrap();
        let raw = payload.raw_settings_json.as_ref().unwrap();
        let exported = raw
            .get("sftpGlobalBookmarks")
            .and_then(|v| v.as_array())
            .expect("sftpGlobalBookmarks should be exported");
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0]["path"], "/var/log");

        // Reopen the settings store, the same source used at startup.
        let mut target_vault = VaultRuntime::open_in_dir(target.path().into(), true).unwrap();
        target_vault.replace_payload(payload).unwrap();
        let target_settings = SettingsRuntime::open_in_dir(target.path().into()).unwrap();
        assert_eq!(target_settings.settings().sftp_global_bookmarks, vec![bookmark]);

        assert!(!target.path().join("sftp-bookmarks.json").exists());
        drop(target_settings);
        let reopened = SettingsRuntime::open_in_dir(target.path().into()).unwrap();
        assert_eq!(reopened.settings().sftp_global_bookmarks[0].id, "bm-1");

        let mut clear_payload = SyncPayload::default();
        clear_payload.raw_settings_json = Some(json!({ "sftpGlobalBookmarks": [] }));
        target_vault.replace_payload(clear_payload).unwrap();
        let cleared_settings = SettingsRuntime::open_in_dir(target.path().into()).unwrap();
        assert!(cleared_settings.settings().sftp_global_bookmarks.is_empty());
        drop(cleared_settings);
        let reopened = SettingsRuntime::open_in_dir(target.path().into()).unwrap();
        assert!(reopened.settings().sftp_global_bookmarks.is_empty());
    }
}
