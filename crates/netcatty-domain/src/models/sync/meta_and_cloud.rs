use super::*;

/// Plaintext header of an encrypted Netcatty cloud sync file (`SyncedFile.meta`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFileMeta {
    pub version: u64,
    pub updated_at: TimestampMs,
    pub device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    pub app_version: String,
    /// AES-256-GCM 12-byte IV, Base64-encoded.
    pub iv: String,
    /// PBKDF2 32-byte salt, Base64-encoded.
    pub salt: String,
    /// `"AES-256-GCM"`.
    pub algorithm: String,
    /// `"PBKDF2"` or `"Argon2id"`.
    pub kdf: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kdf_iterations: Option<u32>,
    /// Present ONLY for convergent-sync v2 payloads (carrying `convergentSync` envelope).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_schema_version: Option<u32>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

/// Complete encrypted sync envelope stored in Gist/WebDAV/S3/GDrive/OneDrive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedFile {
    pub meta: SyncFileMeta,
    /// Base64-encoded AES-256-GCM ciphertext with trailing 16-byte authentication tag.
    pub payload: String,
}

/// Decrypted sync payload matching official Electron & iOS `SyncPayload`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncPayload {
    pub hosts: Vec<Host>,
    pub keys: Vec<SshKey>,
    pub identities: Vec<Identity>,
    pub proxy_profiles: Vec<ProxyProfile>,
    pub snippets: Vec<Snippet>,
    pub custom_groups: Vec<String>,
    pub snippet_packages: Vec<SnippetPackage>,
    pub notes: Vec<Note>,
    pub note_groups: Vec<String>,
    pub monitor_panels: Option<Vec<Value>>,
    pub group_configs: Vec<GroupConfig>,
    pub port_forwarding_rules: Vec<PortForwardRule>,
    pub ai_sessions: Option<Vec<Value>>,
    pub browser_bookmarks: Option<Vec<BrowserBookmark>>,
    pub known_hosts: Vec<KnownHost>,
    pub remote_desktop_certs: Vec<RemoteDesktopCert>,
    pub settings: Option<AppSettings>,
    pub plugin_sidecars: Option<PluginSyncSidecarBundle>,
    pub synced_at: TimestampMs,
    pub sync_meta: Option<SyncReliabilityMeta>,
    pub convergent_sync: Option<Value>,
    /// Tracks optional array keys omitted in an incoming JSON payload (legacy peers)
    /// so three-way merge falls back to `base` instead of interpreting absence as deletion.
    pub omitted_optional_fields: BTreeSet<CloudSyncPayloadEntityKey>,
    /// Preserves raw wire JSON for `settings` when deserialized from a partial peer payload.
    pub raw_settings_json: Option<Value>,
    /// Preserves any unknown future Desktop/iOS fields.
    pub extras: BTreeMap<String, Value>,
}

impl Serialize for SyncPayload {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        legacy_rows::write(&mut map, "hosts", &self.hosts, self.hosts.iter().any(|h| {
            h.desktop_execution_error().is_some() || h.extras.contains_key(legacy_rows::STRING_PORT)
                || h.proxy_config.as_ref().is_some_and(legacy_rows::special)
        }))?;
        map.serialize_entry("keys", &self.keys)?;
        if !self
            .omitted_optional_fields
            .contains(&CloudSyncPayloadEntityKey::Identities)
        {
            map.serialize_entry("identities", &self.identities)?;
        }
        if !self
            .omitted_optional_fields
            .contains(&CloudSyncPayloadEntityKey::ProxyProfiles)
        {
            legacy_rows::write(&mut map, "proxyProfiles", &self.proxy_profiles, self.proxy_profiles.iter().any(|p| legacy_rows::special(&p.config)))?;
        }
        map.serialize_entry("snippets", &self.snippets)?;
        map.serialize_entry("customGroups", &self.custom_groups)?;
        if !self
            .omitted_optional_fields
            .contains(&CloudSyncPayloadEntityKey::SnippetPackages)
        {
            map.serialize_entry("snippetPackages", &self.snippet_packages)?;
        }
        if !self
            .omitted_optional_fields
            .contains(&CloudSyncPayloadEntityKey::Notes)
        {
            map.serialize_entry("notes", &self.notes)?;
        }
        if !self
            .omitted_optional_fields
            .contains(&CloudSyncPayloadEntityKey::NoteGroups)
        {
            map.serialize_entry("noteGroups", &self.note_groups)?;
        }
        if let Some(ref panels) = self.monitor_panels {
            map.serialize_entry("monitorPanels", panels)?;
        }
        if !self
            .omitted_optional_fields
            .contains(&CloudSyncPayloadEntityKey::GroupConfigs)
        {
            legacy_rows::write(&mut map, "groupConfigs", &self.group_configs, self.group_configs.iter().any(|g| {
                g.extras.contains_key(legacy_rows::STRING_PORT) || g.proxy_config.as_ref().is_some_and(legacy_rows::special)
            }))?;
        }
        if !self
            .omitted_optional_fields
            .contains(&CloudSyncPayloadEntityKey::PortForwardingRules)
        {
            legacy_rows::write(&mut map, "portForwardingRules", &self.port_forwarding_rules, self.port_forwarding_rules.iter().any(|r| {
                r.extras.contains_key("gpuiInvalidPort") || r.extras.contains_key(legacy_rows::STRING_PORT)
                    || r.extras.contains_key(legacy_rows::STRING_REMOTE)
            }))?;
        }
        if let Some(ref ai_sessions) = self.ai_sessions {
            map.serialize_entry("aiSessions", ai_sessions)?;
        }
        if let Some(ref bookmarks) = self.browser_bookmarks {
            map.serialize_entry("browserBookmarks", bookmarks)?;
        }
        if !self.known_hosts.is_empty() {
            map.serialize_entry("knownHosts", &self.known_hosts)?;
        }
        if !self.remote_desktop_certs.is_empty() {
            map.serialize_entry("remoteDesktopCerts", &self.remote_desktop_certs)?;
        }
        if let Some(ref raw_settings) = self.raw_settings_json {
            map.serialize_entry("settings", raw_settings)?;
        } else if let Some(ref settings) = self.settings {
            map.serialize_entry("settings", settings)?;
        }
        if let Some(ref sidecars) = self.plugin_sidecars {
            map.serialize_entry("pluginSidecars", sidecars)?;
        }
        map.serialize_entry("syncedAt", &self.synced_at)?;
        if let Some(ref meta) = self.sync_meta {
            map.serialize_entry("syncMeta", meta)?;
        }
        if let Some(ref convergent) = self.convergent_sync {
            map.serialize_entry("convergentSync", convergent)?;
        }
        for (k, v) in &self.extras {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for SyncPayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut raw = serde_json::Map::<String, Value>::deserialize(deserializer)?;

        for profile in raw.get_mut("proxyProfiles").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(config) = profile.get_mut("config") { legacy_rows::proxy(config); }
        }
        for rule in raw.get_mut("portForwardingRules").and_then(Value::as_array_mut).into_iter().flatten() {
            legacy_rows::port(rule, "localPort");
            legacy_rows::numeric_port(rule, "remotePort");
        }
        for group in raw.get_mut("groupConfigs").and_then(Value::as_array_mut).into_iter().flatten() {
            legacy_rows::numeric_port(group, "port");
            if let Some(config) = group.get_mut("proxyConfig") { legacy_rows::proxy(config); }
        }

        let mut omitted = BTreeSet::new();

        let take_vec = |map: &mut serde_json::Map<String, Value>,
                        key: &str,
                        opt_key: Option<CloudSyncPayloadEntityKey>,
                        omitted: &mut BTreeSet<CloudSyncPayloadEntityKey>|
         -> Option<Value> {
            match map.remove(key) {
                Some(Value::Null) | None => {
                    if let Some(k) = opt_key {
                        omitted.insert(k);
                    }
                    None
                }
                Some(v) => Some(v),
            }
        };

        let mut hosts: Vec<Host> = match raw.remove("hosts") {
            Some(mut v) if !v.is_null() => {
                if let Some(hosts) = v.as_array_mut() {
                    for host in hosts {
                        normalize_serial_port(host);
                        legacy_rows::host(host);
                        if !raw.contains_key("convergentSync") {
                            crate::models::discard_invalid_icon_values(host);
                        }
                    }
                }
                serde_json::from_value(v).map_err(serde::de::Error::custom)?
            }
            _ => Vec::new(),
        };
        for host in &mut hosts {
            host.fill_legacy_serial_config();
            // Electron v2 signs off on the exact set of winning fields. Apply
            // native defaults only at the local vault boundary for these documents.
            if !raw.contains_key("convergentSync") {
                host.apply_local_host_defaults();
            }
        }
        let keys: Vec<SshKey> = match raw.remove("keys") {
            Some(v) if !v.is_null() => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            _ => Vec::new(),
        };
        let identities: Vec<Identity> = match take_vec(
            &mut raw,
            "identities",
            Some(CloudSyncPayloadEntityKey::Identities),
            &mut omitted,
        ) {
            Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            None => Vec::new(),
        };
        let proxy_profiles: Vec<ProxyProfile> = match take_vec(
            &mut raw,
            "proxyProfiles",
            Some(CloudSyncPayloadEntityKey::ProxyProfiles),
            &mut omitted,
        ) {
            Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            None => Vec::new(),
        };
        let snippets: Vec<Snippet> = match raw.remove("snippets") {
            Some(v) if !v.is_null() => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            _ => Vec::new(),
        };
        let custom_groups: Vec<String> = match raw.remove("customGroups") {
            Some(v) if !v.is_null() => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            _ => Vec::new(),
        };
        let snippet_packages: Vec<SnippetPackage> = match take_vec(
            &mut raw,
            "snippetPackages",
            Some(CloudSyncPayloadEntityKey::SnippetPackages),
            &mut omitted,
        ) {
            Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            None => Vec::new(),
        };
        let notes: Vec<Note> = match take_vec(
            &mut raw,
            "notes",
            Some(CloudSyncPayloadEntityKey::Notes),
            &mut omitted,
        ) {
            Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            None => Vec::new(),
        };
        let note_groups: Vec<String> = match take_vec(
            &mut raw,
            "noteGroups",
            Some(CloudSyncPayloadEntityKey::NoteGroups),
            &mut omitted,
        ) {
            Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            None => Vec::new(),
        };
        let monitor_panels: Option<Vec<Value>> = match raw.remove("monitorPanels") {
            Some(v) if !v.is_null() => {
                Some(serde_json::from_value(v).map_err(serde::de::Error::custom)?)
            }
            _ => None,
        };
        let mut group_configs: Vec<GroupConfig> = match take_vec(
            &mut raw,
            "groupConfigs",
            Some(CloudSyncPayloadEntityKey::GroupConfigs),
            &mut omitted,
        ) {
            Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            None => Vec::new(),
        };
        if !raw.contains_key("convergentSync") {
            for group in &mut group_configs {
                group.sanitize_for_vault();
            }
        }
        let port_forwarding_rules: Vec<PortForwardRule> = match take_vec(
            &mut raw,
            "portForwardingRules",
            Some(CloudSyncPayloadEntityKey::PortForwardingRules),
            &mut omitted,
        ) {
            Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            None => Vec::new(),
        };
        let ai_sessions: Option<Vec<Value>> = match raw.remove("aiSessions") {
            Some(v) if !v.is_null() => {
                Some(serde_json::from_value(v).map_err(serde::de::Error::custom)?)
            }
            _ => None,
        };
        let browser_bookmarks: Option<Vec<BrowserBookmark>> = match raw.remove("browserBookmarks") {
            Some(v) if !v.is_null() => {
                Some(serde_json::from_value(v).map_err(serde::de::Error::custom)?)
            }
            _ => None,
        };
        let known_hosts: Vec<KnownHost> = match raw.remove("knownHosts") {
            Some(v) if !v.is_null() => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            _ => Vec::new(),
        };
        let remote_desktop_certs: Vec<RemoteDesktopCert> = match raw.remove("remoteDesktopCerts") {
            Some(v) if !v.is_null() => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            _ => Vec::new(),
        };

        let (settings, raw_settings_json) = match raw.remove("settings") {
            Some(v) if !v.is_null() => {
                let parsed = serde_json::from_value::<AppSettings>(v.clone()).ok();
                (parsed, Some(v))
            }
            _ => (None, None),
        };
        let plugin_sidecars: Option<PluginSyncSidecarBundle> = match raw.remove("pluginSidecars") {
            Some(v) if !v.is_null() => {
                Some(serde_json::from_value(v).map_err(serde::de::Error::custom)?)
            }
            _ => None,
        };
        let synced_at: TimestampMs = match raw.remove("syncedAt") {
            Some(v) if !v.is_null() => serde_json::from_value(v).map_err(serde::de::Error::custom)?,
            _ => 0,
        };
        let sync_meta: Option<SyncReliabilityMeta> = match raw.remove("syncMeta") {
            Some(v) if !v.is_null() => {
                Some(serde_json::from_value(v).map_err(serde::de::Error::custom)?)
            }
            _ => None,
        };
        let convergent_sync: Option<Value> = match raw.remove("convergentSync") {
            Some(v) if !v.is_null() => Some(v),
            _ => None,
        };

        let extras: BTreeMap<String, Value> = raw.into_iter().collect();

        let mut payload = Self {
            hosts,
            keys,
            identities,
            proxy_profiles,
            snippets,
            custom_groups,
            snippet_packages,
            notes,
            note_groups,
            monitor_panels,
            group_configs,
            port_forwarding_rules,
            ai_sessions,
            browser_bookmarks,
            known_hosts,
            remote_desktop_certs,
            settings,
            plugin_sidecars,
            synced_at,
            sync_meta,
            convergent_sync,
            omitted_optional_fields: omitted,
            raw_settings_json,
            extras,
        };
        payload.refresh_desktop_routes();
        Ok(payload)
    }
}

pub(crate) fn normalize_serial_port(host: &mut Value) {
    let Some(host) = host.as_object_mut() else { return };
    if host.get("protocol").and_then(Value::as_str) != Some("serial") {
        return;
    }
    let Some(baud) = host.get("port")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .filter(|&value| value > 0)
    else {
        return;
    };
    // Electron mirrors the serial baud rate in its legacy port field.
    if baud > u32::from(u16::MAX) {
        host.remove("port");
        let path = host.get("hostname").and_then(Value::as_str)
            .filter(|_| host.get("serialConfig").is_none_or(Value::is_null));
        if let Some(path) = path {
            host.insert("serialConfig".into(), serde_json::json!({"path": path, "baudRate": baud}));
        }
    }
    if let Some(config) = host.get_mut("serialConfig").and_then(Value::as_object_mut) {
        if config.get("baudRate").is_none_or(|value| value.is_null() || value.as_u64() == Some(0)) {
            config.insert("baudRate".into(), Value::from(baud));
        }
    }
}

impl SyncPayload {
    /// A local edit populated a collection that was missing in a legacy vault.
    /// Once saved, deleting its last item must keep the explicitly empty array.
    pub fn record_populated_collections(&mut self) {
        let mut omitted = std::mem::take(&mut self.omitted_optional_fields);
        omitted.retain(|key| self.cloud_entity_count(*key) == 0);
        self.omitted_optional_fields = omitted;
    }

    /// Mark an optional entity collection as omitted (simulating a legacy peer payload).
    pub fn mark_optional_omitted(&mut self, key: CloudSyncPayloadEntityKey) {
        match key {
            CloudSyncPayloadEntityKey::MonitorPanels => self.monitor_panels = None,
            CloudSyncPayloadEntityKey::AiSessions => self.ai_sessions = None,
            CloudSyncPayloadEntityKey::BrowserBookmarks => self.browser_bookmarks = None,
            other => {
                self.omitted_optional_fields.insert(other);
            }
        }
    }

    /// True if an optional entity key was omitted rather than explicitly empty `[]`.
    pub fn is_optional_omitted(&self, key: CloudSyncPayloadEntityKey) -> bool {
        match key {
            CloudSyncPayloadEntityKey::MonitorPanels => self.monitor_panels.is_none(),
            CloudSyncPayloadEntityKey::AiSessions => self.ai_sessions.is_none(),
            CloudSyncPayloadEntityKey::BrowserBookmarks => self.browser_bookmarks.is_none(),
            other => self.omitted_optional_fields.contains(&other),
        }
    }

    /// Count of items for a cloud sync entity key.
    pub fn cloud_entity_count(&self, key: CloudSyncPayloadEntityKey) -> usize {
        match key {
            CloudSyncPayloadEntityKey::Hosts => self.hosts.len(),
            CloudSyncPayloadEntityKey::Keys => self.keys.len(),
            CloudSyncPayloadEntityKey::Identities => self.identities.len(),
            CloudSyncPayloadEntityKey::ProxyProfiles => self.proxy_profiles.len(),
            CloudSyncPayloadEntityKey::Snippets => self.snippets.len(),
            CloudSyncPayloadEntityKey::CustomGroups => self.custom_groups.len(),
            CloudSyncPayloadEntityKey::SnippetPackages => self.snippet_packages.len(),
            CloudSyncPayloadEntityKey::Notes => self.notes.len(),
            CloudSyncPayloadEntityKey::NoteGroups => self.note_groups.len(),
            CloudSyncPayloadEntityKey::PortForwardingRules => self.port_forwarding_rules.len(),
            CloudSyncPayloadEntityKey::BrowserBookmarks => {
                self.browser_bookmarks.as_ref().map_or(0, Vec::len)
            }
            CloudSyncPayloadEntityKey::GroupConfigs => self.group_configs.len(),
            CloudSyncPayloadEntityKey::MonitorPanels => {
                self.monitor_panels.as_ref().map_or(0, Vec::len)
            }
            CloudSyncPayloadEntityKey::AiSessions => {
                self.ai_sessions.as_ref().map_or(0, Vec::len)
            }
        }
    }

    /// Count of items for a local/backup entity key (includes `knownHosts`).
    pub fn entity_count(&self, key: SyncPayloadEntityKey) -> usize {
        match key {
            SyncPayloadEntityKey::Hosts => self.hosts.len(),
            SyncPayloadEntityKey::Keys => self.keys.len(),
            SyncPayloadEntityKey::Identities => self.identities.len(),
            SyncPayloadEntityKey::ProxyProfiles => self.proxy_profiles.len(),
            SyncPayloadEntityKey::Snippets => self.snippets.len(),
            SyncPayloadEntityKey::CustomGroups => self.custom_groups.len(),
            SyncPayloadEntityKey::SnippetPackages => self.snippet_packages.len(),
            SyncPayloadEntityKey::Notes => self.notes.len(),
            SyncPayloadEntityKey::NoteGroups => self.note_groups.len(),
            SyncPayloadEntityKey::PortForwardingRules => self.port_forwarding_rules.len(),
            SyncPayloadEntityKey::BrowserBookmarks => {
                self.browser_bookmarks.as_ref().map_or(0, Vec::len)
            }
            SyncPayloadEntityKey::KnownHosts => self.known_hosts.len(),
            SyncPayloadEntityKey::GroupConfigs => self.group_configs.len(),
            SyncPayloadEntityKey::MonitorPanels => {
                self.monitor_panels.as_ref().map_or(0, Vec::len)
            }
        }
    }

    /// Recovery examines vault entities separately from bookmarks, chats and settings.
    pub fn has_vault_entities(&self) -> bool {
        CLOUD_SYNC_PAYLOAD_ENTITY_KEYS.iter().copied()
            .filter(|key| !matches!(key, CloudSyncPayloadEntityKey::BrowserBookmarks | CloudSyncPayloadEntityKey::AiSessions))
            .any(|key| self.cloud_entity_count(key) > 0)
    }

    pub fn has_meaningful_cloud_data(&self) -> bool {
        !self.is_effectively_empty()
            || self.raw_settings_json.as_ref().map_or(self.settings.is_some(), |v| v.as_object().is_some_and(|obj| !obj.is_empty()))
            || self.plugin_sidecars.as_ref().is_some_and(|p| !p.entries.is_empty())
    }

    /// All cloud-sync entity collections are empty.
    pub fn is_effectively_empty(&self) -> bool {
        !has_cloud_sync_payload_entity_data(self, &CLOUD_SYNC_PAYLOAD_ENTITY_KEYS)
    }
}

/// True when any of the specified local/backup entity collections is non-empty (`domain/sync.ts:hasSyncPayloadEntityData`).
pub fn has_sync_payload_entity_data(
    payload: &SyncPayload,
    keys: &[SyncPayloadEntityKey],
) -> bool {
    keys.iter().any(|&key| payload.entity_count(key) > 0)
}

/// True when any of the specified cloud-sync entity collections is non-empty.
pub fn has_cloud_sync_payload_entity_data(
    payload: &SyncPayload,
    keys: &[CloudSyncPayloadEntityKey],
) -> bool {
    keys.iter().any(|&key| payload.cloud_entity_count(key) > 0)
}

/// True when this settings JSON object both migrated and explicitly opted into `autoCloseOnExit: true`
/// (`domain/sync.ts:payloadOptsIntoAutoClose`).
pub fn payload_opts_into_auto_close_json(settings: Option<&Value>) -> bool {
    let Some(obj) = settings.and_then(Value::as_object) else {
        return false;
    };
    let migrated = obj
        .get("autoCloseOnExitDefaultMigrated")
        .and_then(Value::as_bool)
        == Some(true);
    let auto_close = obj
        .get("terminalSettings")
        .and_then(Value::as_object)
        .and_then(|ts| ts.get("autoCloseOnExit"))
        .and_then(Value::as_bool)
        == Some(true);
    migrated && auto_close
}

/// Typed variant of `payload_opts_into_auto_close_json`.
pub fn payload_opts_into_auto_close(settings: Option<&AppSettings>) -> bool {
    settings.is_some_and(|s| {
        s.auto_close_on_exit_default_migrated && s.terminal_settings.auto_close_on_exit
    })
}

/// Strip device-local `lastConnectedAt` telemetry before hashing/syncing (#2629).
pub fn sanitize_hosts_for_sync(hosts: &[Host]) -> Vec<Host> {
    hosts
        .iter()
        .map(|h| {
            let mut copy = h.clone();
            copy.last_connected_at = None;
            copy
        })
        .collect()
}

/// Copy a payload with device-local telemetry stripped for comparison & upload.
pub fn with_hosts_sanitized_for_sync(payload: &SyncPayload) -> SyncPayload {
    let mut copy = payload.clone();
    copy.hosts = sanitize_hosts_for_sync(&payload.hosts);
    crate::importers::managed_sources::strip_managed_sources(&mut copy);
    copy
}

/// Re-attach local `lastConnectedAt` timestamps when incoming sync omits them.
pub fn retain_local_host_last_connected_at(incoming: &mut [Host], local: &[Host]) {
    let local_ts: HashMap<&str, TimestampMs> = local
        .iter()
        .filter_map(|h| h.last_connected_at.map(|ts| (h.id.as_str(), ts)))
        .collect();
    for host in incoming.iter_mut() {
        if host.last_connected_at.is_none() {
            if let Some(&ts) = local_ts.get(host.id.as_str()) {
                host.last_connected_at = Some(ts);
            }
        }
    }
}

// ============================================================================
// Device & Formatting Helpers (`domain/sync.ts`)
// ============================================================================

pub fn generate_device_id() -> String {
    Uuid::new_v4().to_string()
}

pub fn get_default_device_name() -> String {
    let platform = match std::env::consts::OS {
        "macos" => "MacIntel",
        "windows" => "Win32",
        "linux" => "Linux",
        other => other,
    };
    format!("Netcatty ({platform})")
}

/// Format a sync timestamp as `yyyymmdd hhmm` (local time, matching `domain/sync.ts:formatSyncDateTime`).
pub fn format_sync_date_time(timestamp_ms: TimestampMs) -> String {
    let Some(dt) = Local.timestamp_millis_opt(timestamp_ms).single() else {
        return "00000000 0000".into();
    };
    format!(
        "{:04}{:02}{:02} {:02}{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute()
    )
}

/// Format last sync time for display (`domain/sync.ts:formatLastSync`).
pub fn format_last_sync_at(timestamp_ms: Option<TimestampMs>, now_ms: TimestampMs) -> String {
    let Some(ts) = timestamp_ms.filter(|&t| t != 0) else {
        return "Never synced".into();
    };
    let diff = now_ms - ts;
    if diff < 60_000 {
        return "Just now".into();
    }
    if diff < 3_600_000 {
        return format!("{} min ago", diff / 60_000);
    }
    format_sync_date_time(ts)
}

pub fn format_last_sync(timestamp_ms: Option<TimestampMs>) -> String {
    format_last_sync_at(timestamp_ms, chrono::Utc::now().timestamp_millis())
}

pub fn get_sync_dot_color(status: ProviderConnectionStatus) -> &'static str {
    match status {
        ProviderConnectionStatus::Connected => "bg-green-500",
        ProviderConnectionStatus::Syncing => "bg-blue-500",
        ProviderConnectionStatus::Error => "bg-red-500",
        ProviderConnectionStatus::Connecting => "bg-yellow-500",
        ProviderConnectionStatus::Disconnected => "bg-muted-foreground",
    }
}

/// Device-only result of the initial Electron history import. Never part of SyncPayload.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopHistoryImport {
    pub skipped_chats: usize,
    pub skipped_replays: usize,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub selections: BTreeMap<String, Option<String>>,
}

/// Complete local persistence snapshot written atomically by `FileVaultStore`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSnapshot {
    /// Electron import history only. Never feed these records to SSH or sync.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inactive_known_hosts: Vec<KnownHost>,
    /// Editable local projections, never connection targets or sync entities.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovery_hosts: Vec<Host>,
    /// A verified repair authorizes manual use only, never session replay.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manual_recovery_ids: Vec<String>,
    /// A synced autoStart flag is not permission to bind a listener on this device.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manual_forward_ids: Vec<String>,
    /// Local-only signal. Reapplying the same backup must override later edits
    /// once, without changing how ordinary cloud updates are reconciled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_restore_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_history_import: Option<DesktopHistoryImport>,
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub payload: SyncPayload,
    #[serde(default)]
    pub connection_logs: Vec<ConnectionLog>,
    #[serde(default)]
    pub shell_history: Vec<ShellHistoryEntry>,
    #[serde(default)]
    pub completion_history: Vec<crate::completion_history::Entry>,
    #[serde(default)]
    pub completion_seeded_hosts: Vec<String>,
    #[serde(default)]
    pub completion_history_cleared: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_host_password_deletions: Vec<String>,
}

impl Default for VaultSnapshot {
    fn default() -> Self {
        Self {
            inactive_known_hosts: Vec::new(),
            recovery_hosts: Vec::new(),
            manual_recovery_ids: Vec::new(),
            manual_forward_ids: Vec::new(),
            local_restore_id: None,
            desktop_history_import: None,
            schema_version: default_schema_version(),
            payload: SyncPayload::default(),
            connection_logs: Vec::new(),
            shell_history: Vec::new(),
            completion_history: Vec::new(),
            completion_seeded_hosts: Vec::new(),
            completion_history_cleared: false,
            pending_host_password_deletions: Vec::new(),
        }
    }
}

pub(super) fn default_schema_version() -> u32 {
    1
}

/// Display-only summary saved with a local backup. It must never determine restore behavior.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupVersions {
    pub sync_data_version: Option<u64>,
    pub source_app_version: Option<String>,
    pub target_app_version: Option<String>,
}

impl BackupVersions {
    pub fn sanitized(mut self) -> Self {
        self.sync_data_version = self.sync_data_version.filter(|v| *v > 0);
        for field in [&mut self.source_app_version, &mut self.target_app_version] {
            *field = field.as_deref().map(str::trim)
                .filter(|s| (1..=64).contains(&s.len()) && s.bytes().all(|b|
                    b.is_ascii_alphanumeric() || b"._+-".contains(&b)))
                .map(str::to_owned);
        }
        self
    }
}

impl VaultBackupInfo {
    pub fn is_electron(&self) -> bool {
        self.path.file_name().and_then(|x| x.to_str()).is_some_and(|name| name.starts_with("vault-backup-"))
    }
}

/// Metadata for a local vault backup file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultBackupInfo {
    pub file_digest: [u8; 32],
    pub versions: BackupVersions,
    pub ai_session_count: usize,
    pub setting_count: usize,
    pub path: PathBuf,
    pub label: String,
    pub reason: String,
    pub created_at_ms: TimestampMs,
    pub bytes: u64,
    pub host_count: usize,
    pub key_count: usize,
    pub snippet_count: usize,
    pub note_count: usize,
    pub identity_count: usize,
    pub port_forward_count: usize,
}
