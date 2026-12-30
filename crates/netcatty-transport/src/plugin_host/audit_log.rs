//! Persistent per-plugin permission audit history (latest 100 entries/plugin),
//! and real bounded JSONL plugin logger
//! writing under `<plugins_root>/logs/host-v1/`.

use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use netcatty_domain::plugin_permission_panel::PluginPermissionPanel;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;

const MAX_LOG_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_LOG_FILES: usize = 4;
const MAX_LOG_MESSAGE_CHARS: usize = 512;
const DEFAULT_RETENTION_DAYS: u32 = 7;
const MILLIS_PER_DAY: i64 = 86_400_000;
const MAX_PREFERENCES_BYTES: u64 = 1024;
const MAX_FIRST_LINE_BYTES: usize = 16 * 1024;
const MAX_AUDIT_TARGETS: usize = 16;
const MAX_AUDIT_TARGET_BYTES: usize = 8 * 1024;

type HmacSha256 = Hmac<Sha256>;

pub fn unix_millis_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn audit_dir(plugins_root: &Path) -> PathBuf {
    plugins_root.join("audit")
}

fn audit_file_path(plugins_root: &Path, plugin_id: &str) -> Result<PathBuf, String> {
    super::validate_plugin_id(plugin_id).map_err(|e| e.to_string())?;
    Ok(audit_dir(plugins_root).join(format!("{plugin_id}.json")))
}

/// Atomically persist the latest 100 sanitized audit entries for `plugin_id`.
pub fn save_plugin_audit(
    plugins_root: &Path,
    plugin_id: &str,
    panel: &PluginPermissionPanel,
) -> Result<(), String> {
    let path = audit_file_path(plugins_root, plugin_id)?;
    let dir = path.parent().ok_or_else(|| "Invalid audit path".to_owned())?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let payload = panel.audit_file_json(plugin_id)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(payload.as_bytes()).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(&path).map_err(|e| e.error.to_string())?;
    Ok(())
}

/// Load all persisted per-plugin audit logs from `<plugins_root>/audit/*.json`.
pub fn load_all_plugin_audits(plugins_root: &Path, panel: &mut PluginPermissionPanel) {
    let dir = audit_dir(plugins_root);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for item in entries.flatten() {
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(plugin_id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if super::validate_plugin_id(plugin_id).is_err() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            let _ = panel.load_audit_file_json(plugin_id, &raw);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PluginLogLevel {
    Error = 0,
    Warn = 1,
    Info = 2,
    Debug = 3,
}

impl PluginLogLevel {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "error" => Self::Error,
            "warn" | "warning" => Self::Warn,
            "debug" => Self::Debug,
            _ => Self::Info,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warn => "Warn",
            Self::Info => "Info",
            Self::Debug => "Debug",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginLogStatus {
    pub enabled: bool,
    pub verbose: bool,
    pub level: PluginLogLevel,
    pub directory: PathBuf,
    pub bytes_on_disk: u64,
    pub file_count: usize,
    pub dropped_records: u64,
    pub write_errors: u64,
    pub max_bytes: u64,
    pub retention_days: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedLogPreferences {
    save_to_disk: bool,
}

struct LoggerInner {
    enabled: bool,
    verbose: bool,
    level: PluginLogLevel,
    retention_days: u32,
    dropped_records: u64,
    write_errors: u64,
    clock_override_ms: Option<i64>,
}

/// Bounded rotating JSONL file logger writing to `<plugins_root>/logs/host-v1/`.
pub struct PluginLogWriter {
    directory: PathBuf,
    preferences_path: PathBuf,
    salt: [u8; 32],
    inner: Mutex<LoggerInner>,
}

fn generate_ephemeral_salt() -> [u8; 32] {
    let mut salt = [0u8; 32];
    if aws_lc_rs::rand::fill(&mut salt).is_err() {
        let a = uuid::Uuid::new_v4();
        let b = uuid::Uuid::new_v4();
        salt[..16].copy_from_slice(a.as_bytes());
        salt[16..].copy_from_slice(b.as_bytes());
    }
    salt
}

fn load_saved_save_to_disk(preferences_path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(preferences_path) else {
        return false;
    };
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > MAX_PREFERENCES_BYTES {
        return false;
    }
    let Ok(raw) = fs::read_to_string(preferences_path) else {
        return false;
    };
    serde_json::from_str::<SavedLogPreferences>(&raw)
        .map(|prefs| prefs.save_to_disk)
        .unwrap_or(false)
}

impl PluginLogWriter {
    pub fn new(plugins_root: &Path) -> Self {
        let directory = plugins_root.join("logs").join("host-v1");
        let preferences_path = plugins_root.join("local-logging.json");
        // Free-form verbose diagnostics always require fresh consent after app restart
        // (Electron pluginLogService.cjs:30-32).
        let save_to_disk = load_saved_save_to_disk(&preferences_path);
        let writer = Self {
            directory,
            preferences_path,
            salt: generate_ephemeral_salt(),
            inner: Mutex::new(LoggerInner {
                enabled: save_to_disk,
                verbose: false,
                level: PluginLogLevel::Info,
                retention_days: DEFAULT_RETENTION_DAYS,
                dropped_records: 0,
                write_errors: 0,
                clock_override_ms: None,
            }),
        };
        if writer.directory.exists() {
            let mut inner = writer.inner.lock();
            if writer.prune_locked(&mut inner).is_err() {
                inner.write_errors += 1;
                inner.enabled = false;
            }
        }
        writer
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn configure(&self, enabled: bool, level: &str) {
        let mut inner = self.inner.lock();
        inner.enabled = enabled;
        inner.level = PluginLogLevel::parse(level);
        if !enabled {
            inner.verbose = false;
        }
        if enabled {
            if ensure_log_directory(&self.directory).is_err() {
                inner.write_errors += 1;
            } else if self.prune_locked(&mut inner).is_err() {
                inner.write_errors += 1;
            }
        }
    }

    /// Persist `save_to_disk` preference while keeping `verbose` in-memory only so
    /// verbose diagnostics always require fresh consent after restart.
    pub fn configure_preferences(
        &self,
        save_to_disk: bool,
        verbose: bool,
    ) -> Result<PluginLogStatus, String> {
        {
            let mut inner = self.inner.lock();
            // Stop ingress before changing preferences; failure leaves persistence off.
            inner.enabled = false;
            inner.verbose = false;
            if let Some(parent) = self.preferences_path.parent() {
                ensure_private_dir(parent)?;
            }
            let payload = serde_json::to_vec(&SavedLogPreferences { save_to_disk })
                .map_err(|e| e.to_string())?;
            let dir = self
                .preferences_path
                .parent()
                .ok_or_else(|| "Invalid plugin log preferences path".to_owned())?;
            let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
            set_file_mode_0600(tmp.as_file())?;
            tmp.write_all(&payload).map_err(|e| e.to_string())?;
            tmp.as_file().sync_all().map_err(|e| e.to_string())?;
            tmp.persist(&self.preferences_path)
                .map_err(|e| e.error.to_string())?;
            if save_to_disk {
                ensure_log_directory(&self.directory)?;
                self.prune_locked(&mut inner)?;
                inner.enabled = true;
                inner.verbose = verbose;
            }
        }
        Ok(self.status())
    }

    pub fn set_retention_days(&self, retention_days: u32) -> Result<(), String> {
        if retention_days == 0 || retention_days > 365 {
            return Err("Invalid plugin log retention days".into());
        }
        self.inner.lock().retention_days = retention_days;
        Ok(())
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.lock().enabled
    }

    pub fn is_verbose(&self) -> bool {
        self.inner.lock().verbose
    }

    #[cfg(test)]
    pub(crate) fn set_clock_for_test(&self, now_ms: Option<i64>) {
        self.inner.lock().clock_override_ms = now_ms;
    }

    fn now_ms(&self, inner: &LoggerInner) -> i64 {
        inner.clock_override_ms.unwrap_or_else(unix_millis_now)
    }

    /// Compute an ephemeral per-process HMAC-SHA256 digest of a resource target ID so
    /// host-audit logs can correlate targets without persisting raw host paths or secrets.
    pub fn hash_target_id(&self, resource: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(&self.salt).expect("HMAC-SHA256 accepts any key length");
        let capped = truncate_utf8(resource, MAX_AUDIT_TARGET_BYTES);
        mac.update(capped.as_bytes());
        let digest = mac.finalize().into_bytes();
        let mut hex = String::with_capacity(digest.len() * 2);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
        }
        hex
    }

    pub fn status(&self) -> PluginLogStatus {
        let inner = self.inner.lock();
        let (bytes_on_disk, file_count) = self.measure_disk();
        PluginLogStatus {
            enabled: inner.enabled,
            verbose: inner.verbose,
            level: inner.level,
            directory: self.directory.clone(),
            bytes_on_disk,
            file_count,
            dropped_records: inner.dropped_records,
            write_errors: inner.write_errors,
            max_bytes: MAX_LOG_FILE_BYTES * MAX_LOG_FILES as u64,
            retention_days: inner.retention_days,
        }
    }

    pub fn write_host_audit(
        &self,
        plugin_id: &str,
        event: &str,
        permission: Option<&str>,
        mode: Option<&str>,
        action: Option<&str>,
    ) {
        self.write_host_audit_with_targets(plugin_id, event, permission, mode, action, &[]);
    }

    /// Write a structured `host-audit` JSONL entry including HMAC-hashed `targetIds`.
    pub fn write_host_audit_with_targets(
        &self,
        plugin_id: &str,
        event: &str,
        permission: Option<&str>,
        mode: Option<&str>,
        action: Option<&str>,
        resources: &[&str],
    ) {
        let mut inner = self.inner.lock();
        if !inner.enabled {
            return;
        }
        let target_ids: Vec<String> = resources
            .iter()
            .take(MAX_AUDIT_TARGETS)
            .map(|r| self.hash_target_id(r))
            .collect();
        let now = self.now_ms(&inner);
        let line = json!({
            "timestampMs": now,
            "recordType": "host-audit",
            "trust": "host-observed",
            "level": "info",
            "pluginId": sanitize_id(plugin_id),
            "event": sanitize_id(event),
            "permission": permission.map(sanitize_id),
            "mode": mode.map(sanitize_id),
            "action": action.map(sanitize_id),
            "targetIds": target_ids,
        });
        self.append_line(&mut inner, &line.to_string());
    }

    pub fn write_plugin_message(&self, plugin_id: &str, level_str: &str, raw_message: &str) {
        let msg_level = match level_str.to_ascii_lowercase().as_str() {
            "error" => PluginLogLevel::Error,
            "warn" | "warning" => PluginLogLevel::Warn,
            "debug" => PluginLogLevel::Debug,
            _ => PluginLogLevel::Info,
        };
        let mut inner = self.inner.lock();
        if !inner.enabled || msg_level > inner.level {
            return;
        }
        let now = self.now_ms(&inner);
        let redacted = redact_plugin_text(raw_message);
        let line = json!({
            "timestampMs": now,
            "recordType": "plugin-console",
            "trust": "plugin-authored-unverified",
            "level": level_str,
            "pluginId": sanitize_id(plugin_id),
            "message": redacted,
        });
        self.append_line(&mut inner, &line.to_string());
    }

    /// Write an opt-in verbose plugin diagnostic record (dropped unless both `enabled` and `verbose`).
    pub fn write_plugin_diagnostic(&self, plugin_id: &str, level_str: &str, raw_message: &str) {
        let mut inner = self.inner.lock();
        if !inner.enabled || !inner.verbose {
            return;
        }
        let normalized_level = match level_str.to_ascii_lowercase().as_str() {
            "debug" | "info" | "warn" | "error" => level_str.to_ascii_lowercase(),
            _ => "info".into(),
        };
        let now = self.now_ms(&inner);
        let line = json!({
            "timestampMs": now,
            "recordType": "plugin-diagnostic",
            "trust": "plugin-authored-unverified",
            "level": normalized_level,
            "pluginId": sanitize_id(plugin_id),
            "message": redact_plugin_text(raw_message),
        });
        self.append_line(&mut inner, &line.to_string());
    }

    /// Prune expired or oversized log files under `<plugins_root>/logs/host-v1/`.
    pub fn prune(&self) -> Result<PluginLogStatus, String> {
        {
            let mut inner = self.inner.lock();
            self.prune_locked(&mut inner)?;
        }
        Ok(self.status())
    }

    /// Ensure the log directory exists (mode 0700 on Unix, refusing symlinks) and return it.
    pub fn open_folder_path(&self) -> Result<PathBuf, String> {
        let _guard = self.inner.lock();
        ensure_log_directory(&self.directory)?;
        Ok(self.directory.clone())
    }

    /// Export retained log files (oldest-to-newest) to a caller-chosen destination outside the
    /// log folder, refusing symlinks or oversized log files.
    pub fn export_logs(&self, destination: &Path) -> Result<PluginLogStatus, String> {
        {
            let inner = self.inner.lock();
            validate_export_destination(&self.directory, destination)?;
            let now = self.now_ms(&inner);
            let retention_ms = i64::from(inner.retention_days).saturating_mul(MILLIS_PER_DAY);
            let mut exported = Vec::new();
            for idx in (0..MAX_LOG_FILES).rev() {
                let path = self.log_file(idx);
                let meta = match fs::symlink_metadata(&path) {
                    Ok(meta) => meta,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e.to_string()),
                };
                if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > MAX_LOG_FILE_BYTES
                {
                    return Err("Unsafe plugin log file".into());
                }
                if !self.is_retained(&path, now, retention_ms)? {
                    continue;
                }
                let bytes = read_regular_nofollow(&path, MAX_LOG_FILE_BYTES)?;
                exported.extend_from_slice(&bytes);
            }
            if let Ok(meta) = fs::symlink_metadata(destination) {
                if meta.file_type().is_symlink() || meta.is_dir() {
                    return Err("Unsafe export destination".into());
                }
            }
            let parent = destination
                .parent()
                .ok_or_else(|| "Invalid export destination".to_owned())?;
            if !fs::symlink_metadata(parent).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            {
                return Err("Invalid export destination directory".into());
            }
            let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
            set_file_mode_0600(tmp.as_file())?;
            tmp.write_all(&exported).map_err(|e| e.to_string())?;
            tmp.as_file().sync_all().map_err(|e| e.to_string())?;
            tmp.persist(destination).map_err(|e| e.error.to_string())?;
        }
        Ok(self.status())
    }

    pub fn clear(&self) -> Result<PluginLogStatus, String> {
        {
            let _guard = self.inner.lock();
            if self.directory.is_dir() {
                for idx in 0..MAX_LOG_FILES {
                    let path = self.log_file(idx);
                    if let Ok(meta) = fs::symlink_metadata(&path) {
                        if meta.is_file() && !meta.file_type().is_symlink() {
                            fs::remove_file(&path).map_err(|e| e.to_string())?;
                        }
                    }
                }
            }
        }
        Ok(self.status())
    }

    fn log_file(&self, index: usize) -> PathBuf {
        if index == 0 {
            self.directory.join("plugin-host.jsonl")
        } else {
            self.directory.join(format!("plugin-host.{index}.jsonl"))
        }
    }

    fn measure_disk(&self) -> (u64, usize) {
        let mut bytes = 0u64;
        let mut count = 0usize;
        for idx in 0..MAX_LOG_FILES {
            if let Ok(meta) = fs::symlink_metadata(self.log_file(idx)) {
                if meta.is_file() && !meta.file_type().is_symlink() {
                    bytes = bytes.saturating_add(meta.len());
                    count += 1;
                }
            }
        }
        (bytes, count)
    }

    fn is_retained(&self, path: &Path, now_ms: i64, retention_ms: i64) -> Result<bool, String> {
        let mut file = open_readonly_nofollow(path)?;
        let mut buf = vec![0u8; MAX_FIRST_LINE_BYTES];
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        let slice = &buf[..n];
        let Some(nl) = slice.iter().position(|&b| b == b'\n') else {
            return Ok(false);
        };
        let Ok(first) = serde_json::from_slice::<Value>(&slice[..nl]) else {
            return Ok(false);
        };
        let ts_ms = first
            .get("timestampMs")
            .and_then(Value::as_i64)
            .or_else(|| {
                first
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|dt| dt.timestamp_millis())
            });
        let Some(start_ms) = ts_ms else {
            return Ok(false);
        };
        Ok(now_ms.saturating_sub(start_ms) < retention_ms)
    }

    fn prune_locked(&self, inner: &mut LoggerInner) -> Result<(), String> {
        if !self.directory.exists() {
            return Ok(());
        }
        let dir_meta = fs::symlink_metadata(&self.directory).map_err(|e| e.to_string())?;
        if !dir_meta.is_dir() || dir_meta.file_type().is_symlink() {
            return Err("Unsafe plugin log directory".into());
        }
        let now = self.now_ms(inner);
        let retention_ms = i64::from(inner.retention_days).saturating_mul(MILLIS_PER_DAY);
        for idx in 0..MAX_LOG_FILES {
            let path = self.log_file(idx);
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
            };
            if !meta.is_file() || meta.file_type().is_symlink() {
                return Err("Unsafe plugin log file".into());
            }
            if meta.len() > MAX_LOG_FILE_BYTES || !self.is_retained(&path, now, retention_ms)? {
                fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn append_line(&self, inner: &mut LoggerInner, line: &str) {
        if ensure_log_directory(&self.directory).is_err() || self.prune_locked(inner).is_err() {
            inner.write_errors += 1;
            inner.dropped_records += 1;
            return;
        }
        let active = self.log_file(0);
        if let Ok(meta) = fs::symlink_metadata(&active) {
            if meta.file_type().is_symlink() || !meta.is_file() {
                inner.write_errors += 1;
                inner.dropped_records += 1;
                return;
            }
            if meta.len().saturating_add(line.len() as u64 + 1) > MAX_LOG_FILE_BYTES {
                self.rotate();
            }
        }
        let open = open_append_nofollow(&active);
        match open.and_then(|mut f| writeln!(f, "{line}")) {
            Ok(()) => {}
            Err(_) => {
                inner.write_errors += 1;
                inner.dropped_records += 1;
            }
        }
    }

    fn rotate(&self) {
        let last = self.log_file(MAX_LOG_FILES - 1);
        let _ = fs::remove_file(&last);
        for idx in (0..MAX_LOG_FILES - 1).rev() {
            let from = self.log_file(idx);
            let to = self.log_file(idx + 1);
            if from.is_file() {
                let _ = fs::rename(&from, &to);
            }
        }
    }
}

fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn ensure_log_directory(dir: &Path) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(dir) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err("Unsafe plugin log directory".into());
        }
    }
    ensure_private_dir(dir)
}

fn set_file_mode_0600(file: &fs::File) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

fn open_readonly_nofollow(path: &Path) -> Result<fs::File, String> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Unsafe plugin log file".into());
    }
    Ok(file)
}

fn open_append_nofollow(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Unsafe plugin log file",
        ));
    }
    Ok(file)
}

fn read_regular_nofollow(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let file = open_readonly_nofollow(path)?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > max_bytes {
        return Err("Unsafe plugin log file".into());
    }
    let mut buf = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max_bytes {
        return Err("Unsafe plugin log file".into());
    }
    Ok(buf)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn validate_export_destination(log_dir: &Path, destination: &Path) -> Result<(), String> {
    if destination.as_os_str().is_empty() {
        return Err("Invalid export destination".into());
    }
    let abs_log = if log_dir.is_absolute() {
        lexical_normalize(log_dir)
    } else {
        lexical_normalize(&std::env::current_dir().map_err(|e| e.to_string())?.join(log_dir))
    };
    let abs_dest = if destination.is_absolute() {
        lexical_normalize(destination)
    } else {
        lexical_normalize(
            &std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(destination),
        )
    };
    if abs_dest == abs_log || abs_dest.starts_with(&abs_log) {
        return Err("Choose a destination outside the log folder".into());
    }
    if let Ok(canonical_log) = fs::canonicalize(log_dir) {
        if let Some(parent) = destination.parent() {
            if let Ok(canonical_parent) = fs::canonicalize(parent) {
                let candidate = match destination.file_name() {
                    Some(name) => canonical_parent.join(name),
                    None => canonical_parent,
                };
                if candidate == canonical_log || candidate.starts_with(&canonical_log) {
                    return Err("Choose a destination outside the log folder".into());
                }
            }
        }
    }
    Ok(())
}

fn truncate_utf8(input: &str, max_bytes: usize) -> &str {
    if input.len() <= max_bytes {
        return input;
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    &input[..end]
}

fn sanitize_id(raw: &str) -> String {
    raw.chars()
        .take(128)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '@' | '/' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn is_unsafe_log_char(c: char) -> bool {
    let cp = c as u32;
    cp <= 0x1f
        || (0x7f..=0x9f).contains(&cp)
        || (0x202a..=0x202e).contains(&cp)
        || (0x2066..=0x2069).contains(&cp)
}

const SECRET_MARKERS: &[&str] = &[
    "authorization:",
    "bearer ",
    "passphrase=",
    "passphrase:",
    "password=",
    "password:",
    "credential=",
    "credential:",
    "api_key=",
    "api_key:",
    "api-key=",
    "api-key:",
    "apikey=",
    "apikey:",
    "secret=",
    "secret:",
    "token=",
    "token:",
    "cookie:",
];

fn is_secret_delimiter(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b';' | b',' | b'&' | b'"' | b'\'' | b')' | b']' | b'}')
}

/// Redact likely credentials/secrets from plugin diagnostic messages before writing to disk.
/// Handles multiple secrets on a single line and strips unsafe control/bidi characters.
pub fn redact_plugin_text(input: &str) -> String {
    let clean: String = input
        .chars()
        .map(|c| if is_unsafe_log_char(c) { ' ' } else { c })
        .collect();
    if clean.contains("BEGIN ") && clean.contains("PRIVATE KEY") {
        return "[REDACTED PRIVATE KEY]".into();
    }
    let lowered = clean.to_ascii_lowercase();
    let bytes = clean.as_bytes();
    let lower_bytes = lowered.as_bytes();
    let mut out = String::with_capacity(clean.len());
    let mut cursor = 0usize;

    while cursor < clean.len() {
        let mut best: Option<(usize, &str)> = None;
        for &marker in SECRET_MARKERS {
            if let Some(rel) = lowered[cursor..].find(marker) {
                let pos = cursor + rel;
                let better = match best {
                    None => true,
                    Some((best_pos, best_marker)) => {
                        pos < best_pos || (pos == best_pos && marker.len() > best_marker.len())
                    }
                };
                if better {
                    best = Some((pos, marker));
                }
            }
        }
        let Some((pos, marker)) = best else {
            out.push_str(&clean[cursor..]);
            break;
        };
        let marker_end = pos + marker.len();
        out.push_str(&clean[cursor..marker_end]);
        let mut val_start = marker_end;
        while val_start < bytes.len() && bytes[val_start].is_ascii_whitespace() {
            out.push(bytes[val_start] as char);
            val_start += 1;
        }
        // For `Authorization: Bearer <tok>` or `Authorization: Basic <tok>`, preserve the
        // scheme prefix and redact the credential value that follows.
        if marker == "authorization:" {
            for scheme in ["bearer ", "basic "] {
                if lower_bytes[val_start..].starts_with(scheme.as_bytes()) {
                    let scheme_end = val_start + scheme.len();
                    out.push_str(&clean[val_start..scheme_end]);
                    val_start = scheme_end;
                    while val_start < bytes.len() && bytes[val_start].is_ascii_whitespace() {
                        out.push(bytes[val_start] as char);
                        val_start += 1;
                    }
                    break;
                }
            }
        }
        let mut val_end = val_start;
        if val_start < bytes.len() && matches!(bytes[val_start], b'"' | b'\'') {
            let quote = bytes[val_start];
            val_end = val_start + 1;
            while val_end < bytes.len() && bytes[val_end] != quote {
                val_end += 1;
            }
            if val_end < bytes.len() {
                val_end += 1;
            }
        } else {
            while val_end < bytes.len() && !is_secret_delimiter(bytes[val_end]) {
                val_end += 1;
            }
        }
        out.push_str("[REDACTED]");
        cursor = val_end;
    }

    if out.chars().count() > MAX_LOG_MESSAGE_CHARS {
        let clipped: String = out.chars().take(MAX_LOG_MESSAGE_CHARS).collect();
        format!("{clipped}…")
    } else {
        out
    }
}

#[cfg(test)]
#[path = "audit_log_tests.rs"]
mod tests;
