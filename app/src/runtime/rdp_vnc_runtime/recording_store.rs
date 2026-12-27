//! Profile-wide recording preferences and storage. All active capture files are
//! private partials until published. Saved logs protect their media from eviction.
use crate::runtime::settings_runtime::SettingsRuntime;
use netcatty_domain::{session_log::recording_clips, AppSettings, FileVaultStore, VaultStore};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub auto: bool,
    pub fps: u32,
    pub audio: bool,
    pub max_mb: u64,
    pub days: u64,
}
impl Preferences {
    pub fn from(settings: Option<&AppSettings>) -> Self {
        let get = |key: &str| settings.and_then(|s| s.extras.get(key));
        Self {
            auto: get("remoteDesktopAutoRecord")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            fps: get("remoteDesktopRecordingFps")
                .and_then(|v| v.as_u64())
                .filter(|v| matches!(v, 5 | 10 | 15))
                .unwrap_or(10) as u32,
            audio: get("remoteDesktopRecordingIncludeAudio")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            max_mb: get("remoteDesktopRecordingMaxMb")
                .and_then(|v| v.as_u64())
                .filter(|v| *v > 0)
                .unwrap_or(1024),
            days: get("remoteDesktopRecordingRetentionDays")
                .and_then(|v| v.as_u64())
                .unwrap_or(30),
        }
    }
    pub fn load(root: &Path) -> Self {
        let s = SettingsRuntime::open_in_dir(root.into()).ok();
        Self::from(s.as_ref().map(|s| s.settings()))
    }
}
#[derive(Default, Clone, Copy)]
pub(crate) struct Stats {
    pub count: usize,
    pub bytes: u64,
}
struct Entry {
    id: String,
    path: PathBuf,
    bytes: u64,
    time: SystemTime,
    video: bool,
}
fn list(root: &Path) -> std::io::Result<Vec<Entry>> {
    let read = match fs::read_dir(root.join("recordings")) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut entries = vec![];
    for item in read {
        let item = item?;
        if !item.file_type()?.is_file() {
            continue;
        }
        let path = item.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        if uuid::Uuid::parse_str(&id).is_err() || id.len() != 36 {
            continue;
        }
        let video = match path.extension().and_then(|s| s.to_str()) {
            Some("webm") => true,
            Some("jpg") => false,
            _ => continue,
        };
        let metadata = item.metadata()?;
        entries.push(Entry {
            id,
            path,
            bytes: metadata.len(),
            time: metadata.modified()?,
            video,
        });
    }
    Ok(entries)
}
pub(crate) fn stats(root: &Path) -> Result<Stats, String> {
    let mut st = Stats::default();
    for row in list(root)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|e| e.video)
    {
        st.count += 1;
        st.bytes = st.bytes.saturating_add(row.bytes);
    }
    Ok(st)
}
pub(crate) struct RecordingLogsChanged(pub PathBuf);
impl gpui_kit::Global for RecordingLogsChanged {}

/// Capture may have published the file while its vault callback is still pending.
struct CaptureFile {
    published: bool,
}

static ACTIVE: std::sync::LazyLock<parking_lot::Mutex<HashMap<PathBuf, CaptureFile>>> =
    std::sync::LazyLock::new(Default::default);

pub(super) struct ActiveFile {
    path: PathBuf,
}
impl ActiveFile {
    pub(super) fn new(path: &Path) -> Self {
        ACTIVE
            .lock()
            .insert(path.into(), CaptureFile { published: false });
        Self { path: path.into() }
    }
}
impl Drop for ActiveFile {
    fn drop(&mut self) {
        ACTIVE.lock().remove(&self.path);
        FINISHED.notify_all();
    }
}

pub(crate) fn mark_published(path: &Path) {
    if let Some(file) = ACTIVE.lock().get_mut(path) {
        file.published = true;
    }
}

static FINISHED: parking_lot::Condvar = parking_lot::Condvar::new();

pub(crate) fn is_writing(path: &Path) -> bool {
    ACTIVE.lock().contains_key(path)
}

/// Electron waits up to five seconds to finalize this window's session logs.
/// Encoder threads and vault callbacks run independently of the window.
pub(crate) fn wait_for_window_captures(paths: &[PathBuf]) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut active = ACTIVE.lock();
    while paths.iter().any(|p| active.contains_key(p)) {
        if FINISHED.wait_until(&mut active, deadline).timed_out() {
            return !paths.iter().any(|p| active.contains_key(p));
        }
    }
    true
}

pub(crate) fn clean(root: &Path, clear: bool) -> Result<usize, String> {
    let prefs = Preferences::load(root);
    let store = FileVaultStore::with_dir(root.into());
    let mut staged = Vec::new();
    let mut count = 0;
    // Lock the vault while collecting protected IDs and retiring files. Restore
    // all staged files if validation or the atomic metadata update fails.
    let result = store.edit_snapshot(|snapshot| {
        let mut protected = HashSet::new();
        for log in snapshot.connection_logs.iter().filter(|l| l.saved) {
            protected.extend(recording_clips(log).into_iter().map(|c| c.id));
            protected.extend(
                log.remote_desktop_meta
                    .as_ref()
                    .and_then(|m| m.thumbnail_id.clone()),
            );
        }
        let locked = ACTIVE.lock();
        protected.extend(
            locked
                .iter()
                .filter(|(p, file)| {
                    !file.published && p.parent() == Some(root.join("recordings").as_path())
                })
                .filter_map(|(p, _)| p.file_stem()?.to_str().map(str::to_owned)),
        );
        let fail = |e: std::io::Error| netcatty_domain::DomainError::Storage(e.to_string());
        let mut entries = list(root).map_err(fail)?;
        entries.sort_by_key(|e| e.time);
        let mut size = entries
            .iter()
            .filter(|e| e.video)
            .fold(0u64, |n, e| n.saturating_add(e.bytes));
        let bytes = prefs.max_mb.saturating_mul(1024 * 1024);
        let age = Duration::from_secs(prefs.days.saturating_mul(86400));
        let mut removed: HashSet<String> = HashSet::new();
        let mut stage = |path: &Path| -> Result<(), netcatty_domain::DomainError> {
            let temporary = path.with_extension(format!("{}.removing", uuid::Uuid::new_v4()));
            match fs::rename(path, &temporary) {
                Ok(()) => staged.push((path.to_owned(), temporary)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(fail(e)),
            }
            Ok(())
        };
        for entry in &entries {
            if !entry.video || protected.contains(&entry.id) {
                continue;
            }
            let expired = prefs.days > 0 && entry.time.elapsed().is_ok_and(|dt| dt > age);
            if clear || expired || size > bytes {
                stage(&entry.path)?;
                size = size.saturating_sub(entry.bytes);
                count += 1;
                removed.insert(entry.id.clone());
            }
        }
        for entry in entries
            .iter()
            .filter(|e| !e.video && !protected.contains(&e.id))
        {
            if clear
                || removed.contains(&entry.id)
                || (prefs.days > 0 && entry.time.elapsed().is_ok_and(|dt| dt > age))
            {
                stage(&entry.path)?;
            }
        }
        if clear {
            for log in &mut snapshot.connection_logs {
                let clips = recording_clips(log);
                let len = clips.len();
                let keep: Vec<_> = clips
                    .into_iter()
                    .filter(|c| protected.contains(&c.id))
                    .collect();
                if keep.len() != len {
                    crate::runtime::vault_runtime::desktop_logs::set_recording_clips(log, keep);
                }
                if let Some(meta) = &mut log.remote_desktop_meta {
                    if meta
                        .thumbnail_id
                        .as_ref()
                        .is_some_and(|id| !protected.contains(id))
                    {
                        meta.thumbnail_id = None;
                    }
                }
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        for (path, temporary) in staged.into_iter().rev() {
            fs::rename(temporary, path).map_err(|undo| format!("{e}; restore failed: {undo}"))?;
        }
        return Err(e.to_string());
    }
    for (_, temporary) in staged {
        fs::remove_file(temporary).map_err(|e| e.to_string())?;
    }
    Ok(count)
}
