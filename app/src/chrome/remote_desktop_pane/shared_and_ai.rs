use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDesktopSharedFolder {
    pub id: String,
    pub device_id: u32,
    pub name: String,
    pub path: String,
    pub read_only: bool,
}

/// Persistent per-host RDP shared folder store (`rdplug-005` / `rdplug-036`).
#[derive(Debug, Default)]
pub struct SharedFoldersStore {
    pub(super) disk_path: Option<PathBuf>,
    pub(super) folders: HashMap<String, Vec<RemoteDesktopSharedFolder>>,
}

impl SharedFoldersStore {
    pub fn from_disk(path: PathBuf) -> Self {
        let mut store = Self {
            disk_path: Some(path.clone()),
            folders: HashMap::new(),
        };
        if let Ok(raw) = std::fs::read_to_string(&path) {
            store.load_json(&raw);
        }
        store
    }

    pub fn load_json(&mut self, raw: &str) {
        let Ok(serde_json::Value::Object(root)) = serde_json::from_str::<serde_json::Value>(raw)
        else {
            return;
        };
        let mut map = HashMap::new();
        for (host_id, val) in root {
            let Some(arr) = val.as_array() else {
                continue;
            };
            let mut list = Vec::new();
            for item in arr {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let Some(id) = obj.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(name) = obj.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(path) = obj.get("path").and_then(|v| v.as_str()) else {
                    continue;
                };
                let device_id = obj
                    .get("deviceId")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(10) as u32;
                let read_only = obj
                    .get("readOnly")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                list.push(RemoteDesktopSharedFolder {
                    id: id.to_string(),
                    device_id: device_id.max(10),
                    name: name.to_string(),
                    path: path.to_string(),
                    read_only,
                });
            }
            if !list.is_empty() {
                map.insert(host_id, list);
            }
        }
        self.folders = map;
    }

    pub fn to_json(&self) -> String {
        let mut root = serde_json::Map::new();
        for (host_id, list) in &self.folders {
            let arr: Vec<serde_json::Value> = list
                .iter()
                .map(|f| {
                    serde_json::json!({
                        "id": f.id,
                        "deviceId": f.device_id,
                        "name": f.name,
                        "path": f.path,
                        "readOnly": f.read_only,
                    })
                })
                .collect();
            root.insert(host_id.clone(), serde_json::Value::Array(arr));
        }
        serde_json::to_string_pretty(&serde_json::Value::Object(root))
            .unwrap_or_else(|_| "{}".to_string())
    }

    fn persist(&self) {
        let Some(path) = self.disk_path.as_ref() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.to_json());
    }

    pub fn list(&self, host_id: &str) -> Vec<RemoteDesktopSharedFolder> {
        self.folders.get(host_id).cloned().unwrap_or_default()
    }

    pub fn add(
        &mut self,
        host_id: &str,
        name: String,
        path: String,
        read_only: bool,
    ) -> RemoteDesktopSharedFolder {
        let list = self.folders.entry(host_id.to_string()).or_default();
        let next_device_id = list
            .iter()
            .map(|f| f.device_id)
            .max()
            .map(|m| m.saturating_add(1).max(10))
            .unwrap_or(10);
        let folder = RemoteDesktopSharedFolder {
            id: format!("sf-{next_device_id}"),
            device_id: next_device_id,
            name,
            path,
            read_only,
        };
        list.push(folder.clone());
        self.persist();
        folder
    }

    pub fn remove(&mut self, host_id: &str, folder_id: &str) -> bool {
        if let Some(list) = self.folders.get_mut(host_id) {
            let before = list.len();
            list.retain(|f| f.id != folder_id);
            if list.len() != before {
                self.persist();
                return true;
            }
        }
        false
    }

    pub fn set_read_only(&mut self, host_id: &str, folder_id: &str, read_only: bool) -> bool {
        if let Some(list) = self.folders.get_mut(host_id) {
            if let Some(f) = list.iter_mut().find(|f| f.id == folder_id) {
                f.read_only = read_only;
                self.persist();
                return true;
            }
        }
        false
    }
}

pub(super) static SHARED_FOLDERS_STORE: OnceLock<RwLock<SharedFoldersStore>> = OnceLock::new();

pub(super) fn global_shared_folders() -> &'static RwLock<SharedFoldersStore> {
    #[cfg(test)]
    return SHARED_FOLDERS_STORE.get_or_init(Default::default);
    #[cfg(not(test))]
    SHARED_FOLDERS_STORE.get_or_init(|| {
        let path = netcatty_domain::profile_directory::profile_directory()
            .unwrap_or_else(|| PathBuf::from("./netcatty-gpui"))
            .join("remote_desktop_shared_folders.json");
        RwLock::new(SharedFoldersStore::from_disk(path))
    })
}

pub fn list_shared_folders(host_id: &str) -> Vec<RemoteDesktopSharedFolder> {
    global_shared_folders().read().list(host_id)
}

pub fn add_shared_folder(
    host_id: &str,
    name: String,
    path: String,
    read_only: bool,
) -> RemoteDesktopSharedFolder {
    global_shared_folders()
        .write()
        .add(host_id, name, path, read_only)
}

pub fn remove_shared_folder(host_id: &str, folder_id: &str) -> bool {
    global_shared_folders().write().remove(host_id, folder_id)
}

pub fn toggle_shared_folder_read_only(host_id: &str, folder_id: &str, read_only: bool) -> bool {
    global_shared_folders()
        .write()
        .set_read_only(host_id, folder_id, read_only)
}

pub type RemoteDesktopClipboardFileOffer = netcatty_transport::types::RemoteClipboardFile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardTransferPhase {
    Staged,
    Transferring,
    Completed,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDesktopClipboardTransferState {
    pub id: String,
    pub direction_upload: bool,
    pub phase: ClipboardTransferPhase,
    pub file_name: String,
    pub file_count: usize,
    pub transferred_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub message: String,
}

/// AI Vision & Computer Use control state per session (`remoteDesktopControlRegistry.ts`
/// & `remoteDesktopSnapshotRegistry.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDesktopAiControlState {
    pub ai_controlling: bool,
    pub ai_read_blocked: bool,
    pub current_action_index: usize,
    pub total_actions: usize,
    pub last_action_summary: Option<String>,
    pub cursor_permille: Option<(u16, u16)>,
    pub cursor_pressing: bool,
    pub viewing_badge_visible: bool,
    pub shutter_pulse_active: bool,
    pub crop_highlight: Option<RemoteDesktopSnipRect>,
    pub last_preempt_reason: Option<String>,
}

impl Default for RemoteDesktopAiControlState {
    fn default() -> Self {
        Self {
            ai_controlling: false,
            ai_read_blocked: false,
            current_action_index: 0,
            total_actions: 0,
            last_action_summary: None,
            cursor_permille: None,
            cursor_pressing: false,
            viewing_badge_visible: false,
            shutter_pulse_active: false,
            crop_highlight: None,
            last_preempt_reason: None,
        }
    }
}

pub(super) static AI_CONTROL_STORE: OnceLock<RwLock<HashMap<String, RemoteDesktopAiControlState>>> =
    OnceLock::new();

pub fn get_ai_control_state(session_id: &str) -> RemoteDesktopAiControlState {
    AI_CONTROL_STORE
        .get_or_init(|| RwLock::new(HashMap::new()))
        .read()
        .get(session_id)
        .cloned()
        .unwrap_or_default()
}

pub fn set_ai_read_blocked(session_id: &str, blocked: bool) {
    let store = AI_CONTROL_STORE.get_or_init(|| RwLock::new(HashMap::new()));
    let mut map = store.write();
    let entry = map.entry(session_id.to_string()).or_default();
    entry.ai_read_blocked = blocked;
    if blocked && entry.ai_controlling {
        entry.ai_controlling = false;
        entry.cursor_pressing = false;
        entry.last_preempt_reason = Some("privacy-lock".to_string());
    }
}

pub fn is_ai_read_blocked(session_id: &str) -> bool {
    get_ai_control_state(session_id).ai_read_blocked
}

pub fn set_ai_control_state(session_id: &str, state: RemoteDesktopAiControlState) {
    AI_CONTROL_STORE
        .get_or_init(|| RwLock::new(HashMap::new()))
        .write()
        .insert(session_id.to_string(), state);
}

/// Immediately preempt AI control upon human pointer/keyboard/Esc/Stop interaction (`rdplug-004`).
pub fn preempt_remote_desktop_control(session_id: &str, reason: &str) -> bool {
    let store = AI_CONTROL_STORE.get_or_init(|| RwLock::new(HashMap::new()));
    let mut map = store.write();
    let Some(entry) = map.get_mut(session_id) else {
        return false;
    };
    if !entry.ai_controlling {
        return false;
    }
    entry.ai_controlling = false;
    entry.cursor_pressing = false;
    entry.last_preempt_reason = Some(reason.to_string());
    true
}

/// Bounded 500-entry AI Computer Use audit log (`remoteDesktopAuditLog.ts`).
pub const MAX_AUDIT_LOG_ENTRIES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteDesktopAuditOutcome {
    Ok,
    Preempted,
    Blocked,
    Denied,
    Error,
}

impl RemoteDesktopAuditOutcome {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Preempted => "Preempted",
            Self::Blocked => "Blocked",
            Self::Denied => "Denied",
            Self::Error => "Error",
        }
    }

    pub const fn as_json_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Preempted => "preempted",
            Self::Blocked => "blocked",
            Self::Denied => "denied",
            Self::Error => "error",
        }
    }

    pub fn from_json_str(s: &str) -> Self {
        match s {
            "ok" => Self::Ok,
            "preempted" => Self::Preempted,
            "blocked" => Self::Blocked,
            "denied" => Self::Denied,
            _ => Self::Error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDesktopAuditEntry {
    pub chat_session_id: Option<String>,
    pub capture_id: Option<String>,
    pub actions: Vec<netcatty_domain::remote_desktop::RemoteDesktopAction>,
    pub id: String,
    pub session_id: String,
    pub protocol: Option<String>,
    pub host_label: Option<String>,
    pub hostname: Option<String>,
    pub outcome: RemoteDesktopAuditOutcome,
    pub summary: String,
    pub action_count: usize,
    pub completed_actions: usize,
    pub duration_ms: Option<u64>,
    pub high_risk_chords: Vec<String>,
    pub error_code: Option<String>,
    pub error: Option<String>,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuditOutcomeFilter {
    #[default]
    All,
    Ok,
    Preempted,
    Issues,
}

/// Persistent 500-entry ring buffer for AI remote desktop audit entries (`rdplug-080`/`098`/`099`).
#[derive(Debug, Default)]
pub struct AuditLogStore {
    pub(super) disk_path: Option<PathBuf>,
    pub(super) ring: VecDeque<RemoteDesktopAuditEntry>,
}

impl AuditLogStore {
    pub fn from_disk(path: PathBuf) -> Self {
        Self::open_with_history(path, |root| {
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            return netcatty_domain::FileVaultStore::desktop_remote_audit(root).ok().flatten();
            #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
            None
        })
    }

    pub(super) fn open_with_history(path: PathBuf, history: impl FnOnce(&std::path::Path) -> Option<String>) -> Self {
        let mut store = Self {
            disk_path: Some(path.clone()),
            ring: VecDeque::new(),
        };
        match std::fs::read_to_string(&path) {
            Ok(raw) => store.load_json(&raw),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                use std::io::Write;
                let Some(root) = path.parent() else { return store };
                let Some(raw) = history(root) else { return store };
                store.load_electron(&raw);
                // A concurrent native save or clear wins, including an empty history.
                if std::fs::create_dir_all(root).is_err() { return store }
                let Ok(mut file) = tempfile::NamedTempFile::new_in(root) else { return store };
                if file.write_all(store.to_json(None).as_bytes()).is_ok()
                    && file.persist_noclobber(&path).is_err()
                {
                    store.ring.clear();
                    if let Ok(current) = std::fs::read_to_string(&path) {
                        store.load_json(&current);
                    }
                }
            }
            Err(_) => {}
        }
        store
    }

    pub(super) fn load_electron(&mut self, raw: &str) {
        let Ok(mut rows) = serde_json::from_str::<Vec<serde_json::Value>>(raw) else {
            return;
        };
        // Electron appends chronologically. Native lists start with the newest.
        // Validate before truncation. Import only the audit fields the viewer uses.
        rows.retain(|row| {
            ["id", "sessionId", "summary", "outcome"].iter().all(|k| row[*k].is_string())
                && ["timestamp", "actionCount", "completedActions"].iter().all(|k| row[*k].is_u64())
                && row["actions"].is_array()
        });
        rows.reverse();
        self.load_rows(rows);
    }

    pub fn load_json(&mut self, raw: &str) {
        let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(raw)
        else {
            return;
        };
        self.load_rows(items);
    }

    fn load_rows(&mut self, items: Vec<serde_json::Value>) {
        let mut next = VecDeque::new();
        for item in items.into_iter().take(MAX_AUDIT_LOG_ENTRIES) {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let Some(id) = obj.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(session_id) = obj.get("sessionId").and_then(|v| v.as_str()) else {
                continue;
            };
            let summary = obj
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let outcome = obj
                .get("outcome")
                .and_then(|v| v.as_str())
                .map(RemoteDesktopAuditOutcome::from_json_str)
                .unwrap_or(RemoteDesktopAuditOutcome::Ok);
            let high_risk_chords = obj
                .get("highRiskChords")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            use netcatty_domain::remote_desktop::{
                sanitize_remote_desktop_actions_for_audit, validate_and_normalize_remote_desktop_actions,
            };
            let actions = obj.get("actions")
                .and_then(|v| validate_and_normalize_remote_desktop_actions(v).ok())
                .unwrap_or_default();
            next.push_back(RemoteDesktopAuditEntry {
                chat_session_id: obj.get("chatSessionId").and_then(|v| v.as_str()).map(String::from),
                capture_id: obj.get("captureId").and_then(|v| v.as_str()).map(String::from),
                actions: sanitize_remote_desktop_actions_for_audit(&actions),
                id: id.to_string(),
                session_id: session_id.to_string(),
                protocol: obj.get("protocol").and_then(|v| v.as_str()).map(String::from),
                host_label: obj
                    .get("hostLabel")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                hostname: obj
                    .get("hostname")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                outcome,
                summary,
                action_count: obj
                    .get("actionCount")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as usize,
                completed_actions: obj
                    .get("completedActions")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as usize,
                duration_ms: obj.get("durationMs").and_then(|v| v.as_u64()),
                high_risk_chords,
                error_code: obj
                    .get("errorCode")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                error: obj.get("error").and_then(|v| v.as_str()).map(String::from),
                timestamp_ms: obj.get("timestamp").and_then(|v| v.as_u64()).unwrap_or(0),
            });
        }
        self.ring = next;
    }

    pub fn to_json(&self, session_id: Option<&str>) -> String {
        serde_json::to_string_pretty(&self.json_entries(session_id)).unwrap_or_else(|_| "[]".to_string())
    }

    fn json_entries(&self, session_id: Option<&str>) -> Vec<serde_json::Value> {
        self.ring
            .iter()
            .filter(|e| session_id.is_none_or(|sid| e.session_id == sid))
            .map(|e| {
                let mut row = serde_json::json!({
                    "id": e.id,
                    "sessionId": e.session_id,
                    "chatSessionId": e.chat_session_id,
                    "captureId": e.capture_id,
                    "actions": e.actions,
                    "protocol": e.protocol,
                    "hostLabel": e.host_label,
                    "hostname": e.hostname,
                    "outcome": e.outcome.as_json_str(),
                    "summary": e.summary,
                    "actionCount": e.action_count,
                    "completedActions": e.completed_actions,
                    "durationMs": e.duration_ms,
                    "highRiskChords": e.high_risk_chords,
                    "errorCode": e.error_code,
                    "error": e.error,
                    "timestamp": e.timestamp_ms,
                });
                if let Some(fields) = row.as_object_mut() {
                    fields.retain(|name, value| !value.is_null()
                        && !(name == "highRiskChords" && e.high_risk_chords.is_empty()));
                }
                row
            })
            .collect()
    }

    fn persist(&self) {
        let Some(path) = self.disk_path.as_ref() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = crate::runtime::settings_runtime::write_atomic(path, self.to_json(None).as_bytes());
    }

    pub fn push(&mut self, entry: RemoteDesktopAuditEntry) {
        self.ring.push_front(entry);
        while self.ring.len() > MAX_AUDIT_LOG_ENTRIES {
            self.ring.pop_back();
        }
        self.persist();
    }

    pub fn list(&self, session_id: Option<&str>) -> Vec<RemoteDesktopAuditEntry> {
        self.ring
            .iter()
            .filter(|e| session_id.is_none_or(|sid| e.session_id == sid))
            .cloned()
            .collect()
    }

    pub fn clear(&mut self, session_id: Option<&str>) {
        if let Some(sid) = session_id {
            self.ring.retain(|e| e.session_id != sid);
        } else {
            self.ring.clear();
        }
        self.persist();
    }
}

pub(super) static AUDIT_LOG: OnceLock<RwLock<AuditLogStore>> = OnceLock::new();

pub(super) fn global_audit_log() -> &'static RwLock<AuditLogStore> {
    #[cfg(test)]
    return AUDIT_LOG.get_or_init(Default::default);
    #[cfg(not(test))]
    AUDIT_LOG.get_or_init(|| {
        let path = netcatty_domain::profile_directory::profile_directory()
            .unwrap_or_else(|| PathBuf::from("./netcatty-gpui"))
            .join("remote_desktop_audit_log.json");
        RwLock::new(AuditLogStore::from_disk(path))
    })
}

pub fn push_remote_desktop_audit_entry(entry: RemoteDesktopAuditEntry) {
    global_audit_log().write().push(entry);
}

pub fn list_remote_desktop_audit_entries(session_id: Option<&str>) -> Vec<RemoteDesktopAuditEntry> {
    global_audit_log().read().list(session_id)
}

pub fn filter_audit_entries(
    entries: &[RemoteDesktopAuditEntry],
    outcome_filter: AuditOutcomeFilter,
    query: &str,
) -> Vec<RemoteDesktopAuditEntry> {
    let q = query.trim().to_lowercase();
    entries
        .iter()
        .filter(|e| {
            match outcome_filter {
                AuditOutcomeFilter::All => {}
                AuditOutcomeFilter::Ok => {
                    if e.outcome != RemoteDesktopAuditOutcome::Ok {
                        return false;
                    }
                }
                AuditOutcomeFilter::Preempted => {
                    if e.outcome != RemoteDesktopAuditOutcome::Preempted {
                        return false;
                    }
                }
                AuditOutcomeFilter::Issues => {
                    if !matches!(
                        e.outcome,
                        RemoteDesktopAuditOutcome::Error
                            | RemoteDesktopAuditOutcome::Blocked
                            | RemoteDesktopAuditOutcome::Denied
                    ) {
                        return false;
                    }
                }
            }
            if q.is_empty() {
                return true;
            }
            e.summary.to_lowercase().contains(&q)
                || e.host_label
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&q))
                || e.hostname
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&q))
                || e.error_code
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&q))
                || e.error
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&q))
        })
        .cloned()
        .collect()
}

pub fn clear_remote_desktop_audit_entries(session_id: Option<&str>) {
    global_audit_log().write().clear(session_id);
}

pub fn export_remote_desktop_audit_json(session_id: Option<&str>) -> String {
    let mut payload = serde_json::json!({
        "version": 1,
        "exportedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "entries": global_audit_log().read().json_entries(session_id),
    });
    if let Some(id) = session_id {
        payload["sessionId"] = id.into();
    }
    serde_json::to_string_pretty(&payload).expect("serializable audit JSON")
}

// ============================================================================
// Canvas Layout Spec, Quality Tiers, Toolbar Density & Special Key Helpers
// ============================================================================
