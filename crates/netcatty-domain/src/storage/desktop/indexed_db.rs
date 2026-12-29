//! One-way first-run import. Only read checked, bounded, in-memory copies of
//! the Netcatty origin under a platform-specific read lock. Never open IndexedDB with a
//! writable database engine, execute JS or replay an unsupported record.
use super::*;
#[cfg(unix)]
use rustix::fs::{FlockOperation, Mode, OFlags, fcntl_lock};
use std::{collections::BTreeSet, io::Read};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(windows)]
pub(super) use super::windows_io::open;
#[cfg(windows)]
use super::windows_io::{lock_database, check_directory};
mod attachments;
mod local_files;
mod blink;
mod level;
mod legacy;
#[cfg(target_os="macos")]
pub(super) use legacy::has_legacy;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, ()>;
const MAX_TOTAL: usize = 64 << 20;
const MAX_ROW: usize = 8 << 20;
// Electron stores all messages in one row. Two 20 MiB attachments need
// 53.4 MiB as base64. Bound both external blobs and expanded V8 data, even
// when Chromium compresses them to a much smaller on-disk representation.
const MAX_CHAT: usize = 64 << 20;
const MAX_HISTORY: usize = 128 << 20;
pub(super) const PATH: &str = "IndexedDB/app_netcatty_0.indexeddb.leveldb";

fn ensure(valid: bool) -> Result<()> {
    valid.then_some(()).ok_or(())
}
fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (head, tail) = input.split_at_checked(len).ok_or(())?;
    *input = tail;
    Ok(head)
}
fn array<const N: usize>(input: &mut &[u8]) -> Result<[u8; N]> {
    take(input, N)?.try_into().map_err(|_| ())
}
fn byte(input: &mut &[u8]) -> Result<u8> {
    Ok(array::<1>(input)?[0])
}
fn varint(input: &mut &[u8]) -> Result<usize> {
    let mut value = 0;
    for shift in (0..63).step_by(7) {
        let octet = byte(input)?;
        value |= usize::from(octet & 127) << shift;
        if octet & 128 == 0 {
            return Ok(value);
        }
    }
    Err(())
}
fn sized<'a>(input: &mut &'a [u8]) -> Result<&'a [u8]> {
    let len = varint(input)?;
    take(input, len)
}
fn utf16(bytes: &[u8], decode: fn([u8; 2]) -> u16) -> Result<String> {
    ensure(bytes.len() % 2 == 0)?;
    char::decode_utf16(bytes.chunks_exact(2).map(|b| decode([b[0], b[1]])))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| ())
}
fn string(input: &mut &[u8]) -> Result<String> {
    let len = varint(input)?;
    ensure(len <= 2048)?;
    utf16(take(input, 2 * len)?, u16::from_be_bytes)
}

#[cfg(unix)]
fn check_directory(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(|_| ())?;
    ensure(meta.is_dir() && meta.mode() & 0o022 == 0 && meta.uid() == rustix::process::geteuid().as_raw())
}

#[cfg(unix)]
fn lock_database(path: &Path) -> Result<File> {
    let file = open(path)?;
    fcntl_lock(&file, FlockOperation::NonBlockingLockShared).map_err(|_| ())?;
    Ok(file)
}

// electron-updater starts the replacement AppImage before app.quit() releases
// Chromium's exclusive LevelDB locks. Wait only for real fcntl lock contention
// on an already checked, read-only file; never wait for failed opens, invalid
// ownership, an unsupported database, or any other error.
#[cfg(target_os = "linux")]
fn lock_database_until(path: &Path, deadline: std::time::Instant) -> Result<File> {
    use rustix::io::Errno;
    use std::time::{Duration, Instant};
    let file = open(path)?;
    loop {
        match fcntl_lock(&file, FlockOperation::NonBlockingLockShared) {
            Ok(()) => {
                // Do not open a second fd to revalidate: closing any fd for
                // this inode releases process-associated POSIX record locks.
                let pinned = file.metadata().map_err(|_| ())?;
                let current = fs::symlink_metadata(path).map_err(|_| ())?;
                ensure(current.is_file() && current.nlink() == 1
                    && current.mode() & 0o022 == 0
                    && current.uid() == rustix::process::geteuid().as_raw()
                    && (pinned.dev(), pinned.ino()) == (current.dev(), current.ino()))?;
                return Ok(file);
            }
            // POSIX permits either errno to report an incompatible held lock.
            Err(Errno::AGAIN | Errno::ACCESS) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                ensure(!remaining.is_zero())?;
                std::thread::sleep(remaining.min(Duration::from_millis(50)));
            }
            Err(_) => return Err(()),
        }
    }
}

#[cfg(unix)]
pub(super) fn open(path: &Path) -> Result<File> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    #[cfg(target_os="macos")]
    let file = File::from(rustix::fs::open(path, flags | OFlags::NOFOLLOW_ANY, Mode::empty()).map_err(|_| ())?);
    #[cfg(target_os="linux")]
    let file = File::from(rustix::fs::openat2(
        rustix::fs::CWD, path, flags, Mode::empty(), rustix::fs::ResolveFlags::NO_SYMLINKS
    ).map_err(|_| ())?);
    let meta = file.metadata().map_err(|_| ())?;
    ensure(
        meta.is_file()
            && meta.nlink() == 1
            && meta.mode() & 0o022 == 0
            && meta.uid() == rustix::process::geteuid().as_raw(),
    )?;
    Ok(file)
}

pub(super) struct Source {
    comparator: &'static [u8],
    path: PathBuf,
    _lock: File,
    remaining: usize,
}
impl Source {
    fn new(root: &Path) -> Result<Self> {
        Self::database(root, PATH, b"idb_cmp1")
    }
    fn database(root: &Path, relative: &str, comparator: &'static [u8]) -> Result<Self> {
        Self::database_until(root, relative, comparator, None)
    }
    fn database_until(root: &Path, relative: &str, comparator: &'static [u8],
        deadline: Option<std::time::Instant>) -> Result<Self> {
        let path = root.join(relative);
        let check_dirs = || -> Result<()> {
            for dir in [root, path.parent().ok_or(())?, &path] {
                check_directory(dir)?;
            }
            Ok(())
        };
        check_dirs()?;
        #[cfg(target_os = "linux")]
        let identities = || -> Result<Vec<(u64, u64)>> {
            [root, path.parent().ok_or(())?, &path].iter().map(|dir| {
                let meta = fs::symlink_metadata(dir).map_err(|_| ())?;
                Ok((meta.dev(), meta.ino()))
            }).collect()
        };
        #[cfg(target_os = "linux")]
        let before = deadline.map(|_| identities()).transpose()?;
        #[cfg(target_os = "linux")]
        let lock = match deadline {
            Some(deadline) => lock_database_until(&path.join("LOCK"), deadline)?,
            None => lock_database(&path.join("LOCK"))?,
        };
        #[cfg(not(target_os = "linux"))]
        let lock = {
            let _ = deadline;
            lock_database(&path.join("LOCK"))?
        };
        // A bounded wait must not allow a directory replacement/permission
        // change to bypass the original source checks.
        #[cfg(target_os = "linux")]
        if let Some(before) = before {
            check_dirs()?;
            ensure(identities()? == before)?;
        }
        Ok(Self {
            path,
            comparator,
            _lock: lock,
            remaining: MAX_TOTAL,
        })
    }

    fn read(&mut self, name: &str, limit: usize) -> Result<Vec<u8>> {
        self.copy(&self.path.join(name), limit)
    }
    fn copy(&mut self, path: &Path, limit: usize) -> Result<Vec<u8>> {
        let file = open(path)?;
        let meta = file.metadata().map_err(|_| ())?;
        let len = usize::try_from(meta.len()).map_err(|_| ())?;
        ensure(len <= limit)?;
        self.remaining = self.remaining.checked_sub(len).ok_or(())?;
        let mut bytes = Vec::with_capacity(len);
        (&file)
            .take(len as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ())?;
        let after = file.metadata().map_err(|_| ())?;
        ensure(
            len == bytes.len()
                && meta.len() == after.len()
                && meta.modified().ok() == after.modified().ok(),
        )?;
        Ok(bytes)
    }

    fn blob(&self, db: u8, mut link: &[u8], mut wrapper: &[u8]) -> Result<(PathBuf, usize)> {
        ensure(byte(&mut link)? == 0)?;
        let number = varint(&mut link)?;
        // Chromium partitions external objects by the next byte of
        // their number. Once the counter passes 255, files move to 01/.
        let number = u16::try_from(number).map_err(|_| ())?;
        ensure(number != 0)?;
        ensure(string(&mut link)? == "application/vnd.blink-idb-value-wrapper")?;
        let size = varint(&mut link)?;
        ensure(
            link.is_empty()
                && varint(&mut wrapper)? == size
                && varint(&mut wrapper)? == 0
                && wrapper.is_empty(),
        )?;
        let path = self
            .path
            .with_extension("blob")
            .join(format!("{db:x}/{:02x}/{number:x}", number >> 8));
        Ok((path, size))
    }
}

#[cfg(any(target_os="linux",windows,test))]
pub(super) fn local_storage(root: &Path) -> Result<(Source, Rows)> {
    local_storage_until(root, None)
}

#[cfg(any(target_os="linux",windows,test))]
pub(super) fn local_storage_until(root: &Path, deadline: Option<std::time::Instant>) -> Result<(Source, Rows)> {
    let mut source = Source::database_until(root, "Local Storage/leveldb", b"leveldb.BytewiseComparator", deadline)?;
    let mut rows = level::live(&mut source)?;
    ensure(rows.get(b"VERSION".as_slice()).map(Vec::as_slice) == Some(b"1"))?;
    // The autocomplete store predates the netcatty_ convention. Keep
    // the origin check and admit only its known colon-style keys.
    rows.retain(|key, _| {
        key.strip_prefix(b"_app://netcatty\0\x01").is_some_and(|name| {
            name.starts_with(b"netcatty_")
                || name == completions::HISTORY.as_bytes()
                || name == completions::CLEARED.as_bytes()
                || name.starts_with(completions::SEEDED_PREFIX.as_bytes())
        })
    });
    Ok((source,rows))
}

type Rows = BTreeMap<Vec<u8>, Vec<u8>>;
fn store(rows: &Rows, name: &str, store: &str) -> Result<Option<(u8, u8)>> {
    let mut database = None;
    for (key, value) in rows {
        let Some(mut input) = key.strip_prefix(&[0, 0, 0, 0, 201]) else {
            continue;
        };
        let origin = string(&mut input)?;
        let db = string(&mut input)?;
        if db == name {
            ensure(
                input.is_empty()
                    && matches!(origin.as_str(), "app_netcatty_0@1" | "app_netcatty_0"),
            )?;
            let [id] = value.as_slice() else {
                return Err(());
            };
            ensure(*id != 0 && database.replace(*id).is_none())?;
        }
    }
    let Some(database) = database else {
        return Ok(None);
    };
    let mut found = None;
    for (key, value) in rows {
        if let [0, id, 0, 0, 50, table, 0] = key.as_slice() {
            if *id == database && utf16(value, u16::from_be_bytes)? == store {
                ensure(*table > 0 && *table < 128 && found.replace((database, *table)).is_none())?;
            }
        }
    }
    found.map(Some).ok_or(())
}

fn blocked(recovery: Option<&str>) -> Result<BTreeSet<String>> {
    let Some(raw) = recovery else {
        return Ok(BTreeSet::new());
    };
    let recovery: Value = serde_json::from_str(raw).map_err(|_| ())?;
    let pending = recovery.get("pendingReadId").and_then(Value::as_str);
    Ok(recovery
        .get("quarantinedIds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(pending)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect())
}

// Only isolate individual values after level::live validated the manifest,
// checksums, record versions and deletions. Never retry a failed decode with
// fresh budgets or an older version of the key.
struct Decoder<'a> {
    source: &'a mut Source,
    rows: &'a Rows,
    limit: usize,
    nodes: usize,
}

impl Decoder<'_> {
    // A present record that exceeds the budget is not a missing record.
    fn decode(&mut self, key: &[u8], data: &[u8], max: usize) -> Result<Value> {
        self.decode_history(key, data, max, None)?.ok_or(())
    }

    // None means the row must stay in IndexedDB for a later import. Do not
    // consume the remaining expansion budget: later small rows can still fit.
    fn decode_history(
        &mut self, key: &[u8], mut data: &[u8], max: usize,
        attachments: Option<(&Device, &mut usize)>,
    ) -> Result<Option<Value>> {
        varint(&mut data)?;
        let separate;
        let data = if let Some(wrapper) = data.strip_prefix(&[0xff, 0x11, 1]) {
            let mut blob_key = key.to_owned();
            blob_key[3] = 3;
            let (path, size) = self.source.blob(key[1], self.rows.get(&blob_key).ok_or(())?, wrapper)?;
            if size > max || size > self.source.remaining || (attachments.is_some() && size > MAX_ROW) {
                let mut file = open(&path)?;
                let meta = file.metadata().map_err(|_| ())?;
                ensure(meta.len() == size as u64)?;
                let mut header = [0; 17];
                file.read_exact(&mut header).map_err(|_| ())?;
                blink::expanded_size(&header)?;
                if header.starts_with(&[255, 21, 254]) {
                    if let Some((device, budget)) = attachments {
                        return self.stream_chat(file, meta, header, device, budget);
                    }
                }
                if size > max || size > self.source.remaining { return Ok(None); }
            }
            separate = self.source.copy(&path, size)?;
            ensure(separate.len() == size)?;
            separate.as_slice()
        } else {
            data
        };
        if blink::expanded_size(data)? > self.limit.min(max) || data.len() > max {
            return Ok(None);
        }
        blink::decode(data, &mut self.limit, &mut self.nodes, max).map(Some)
    }
}

#[derive(Default)]
struct Imported {
    migration_completed: bool,
    unreadable_ids: BTreeSet<String>,
    excluded_chats: usize,
    deferred_chats: usize,
    report: crate::models::DesktopHistoryImport,
    chats: Option<Vec<Value>>,
    replay: BTreeMap<String, String>,
}
impl Imported {
    fn incomplete(&self) -> bool {
        self.report.skipped_chats > self.excluded_chats || self.report.skipped_replays > 0
    }

    #[cfg(any(not(target_os = "linux"), test))]
    fn read(root: &Path, recovery: Option<&str>) -> Result<Self> {
        Self::read_until(root, recovery, None, None)
    }
    fn read_until(root: &Path, recovery: Option<&str>, deadline: Option<std::time::Instant>, device: Option<&Device>) -> Result<Self> {
        let mut source = match deadline {
            None => Source::new(root)?,
            Some(deadline) => Source::database_until(root, PATH, b"idb_cmp1", Some(deadline))?,
        };
        let rows = level::live(&mut source)?;
        let chats = store(&rows, "netcatty_ai_sessions", "sessions")?;
        let replay = store(&rows, "netcatty_connection_log_terminal_data", "entries")?;
        // Older profiles can lack the optional mirror. A broken recovery
        // marker must not allow a chat read or suppress unrelated replays.
        let metadata = store(&rows, "netcatty_ai_sessions", "meta");
        let meta = metadata.ok().flatten();
        let excluded = blocked(recovery);
        let mut output = Self {
            migration_completed: metadata.is_err(),
            chats: chats.map(|_| Vec::new()),
            ..Default::default()
        };
        // Only extend the history budget after validating LevelDB. Keep the
        // cost of its files charged and never reset the budget between rows.
        let limit = if chats.is_some() { MAX_HISTORY } else { MAX_TOTAL };
        source.remaining += limit - MAX_TOTAL;
        // Keep ordinary profiles inline. Decide before decoding the first chat:
        // otherwise many medium sessions can already fill the native snapshot.
        let device = device.filter(|_| {
            let mut remaining = source.remaining;
            rows.iter().any(|(key, value)| {
                let [0, db, table, 1, ..] = key.as_slice() else { return false };
                if Some((*db, *table)) != chats { return false; }
                let mut data = value.as_slice();
                if varint(&mut data).is_err() { return false; }
                let Some(mut wrapper) = data.strip_prefix(&[0xff, 0x11, 1]) else { return false };
                let Ok(size) = varint(&mut wrapper) else { return false };
                if size > MAX_CHAT || size > remaining { return true; }
                remaining -= size;
                false
            })
        });
        let mut attachment_budget = 2 * MAX_HISTORY;
        let mut decoder = Decoder {
            source: &mut source,
            rows: &rows,
            limit,
            nodes: 500_000,
        };
        let mut mirror = None;
        for (key, value) in &rows {
            let [0, db, table, 1, tail @ ..] = key.as_slice() else {
                continue;
            };
            let source_id = Some((*db, *table));
            if source_id != chats && source_id != replay && source_id != meta {
                continue;
            }
            let mut tail = tail;
            ensure(byte(&mut tail)? == 1)?;
            let id = string(&mut tail)?;
            ensure(tail.is_empty() && !id.is_empty())?;
            if source_id == meta {
                if id == "migrationCompleted" {
                    output.migration_completed = true;
                }
                if id == "activeSessionMap" {
                    mirror = Some((key, value));
                }
                continue;
            }
            let chat = source_id == chats;
            if chat && excluded.as_ref().map_or(true, |ids| ids.contains(&id)) {
                // Electron already quarantined these IDs. Report them without
                // reading them or blocking unrelated uploads. A broken marker
                // still skips every chat and leaves the import unverified.
                if excluded.is_ok() {
                    output.excluded_chats += 1;
                }
                output.report.skipped_chats += 1;
                continue;
            }
            let result = if chat {
                decoder.decode_history(key, value, MAX_CHAT, device.map(|d| (d, &mut attachment_budget)))
            } else {
                decoder.decode(key, value, MAX_ROW).map(Some)
            };
            if chat && matches!(result, Ok(None)) {
                output.deferred_chats += 1;
            }
            let decoded = result.ok().flatten()
                .filter(|item| item["id"].as_str() == Some(&id));
            if chat {
                if let Some(mut item) = decoded.filter(|item| {
                    item["messages"].is_array()
                        && item["updatedAt"].is_u64()
                        && item["title"].is_string()
                        && item["agentId"].is_string()
                        && matches!(
                            item["scope"]["type"].as_str(),
                            Some("terminal" | "workspace" | "global")
                        )
                }) {
                    attachments::strip_oversized(&mut item);
                    output.chats.as_mut().ok_or(())?.push(item);
                } else {
                    output.unreadable_ids.insert(id);
                    output.report.skipped_chats += 1;
                }
            } else if let Some(Value::String(text)) = decoded.map(|mut row| row["data"].take()) {
                output.replay.insert(id, text);
            } else {
                output.report.skipped_replays += 1;
            }
        }
        // Decode optional metadata last so it cannot displace actual history.
        if let (Some((key, value)), Some(chats)) = (mirror, output.chats.as_ref()) {
            if let Ok(row) = decoder.decode(key, value, MAX_ROW) {
                if let Some(map) = row["value"]
                    .as_object()
                    .filter(|_| row["key"] == "activeSessionMap")
                {
                    let live = chats
                        .iter()
                        .filter_map(|c| c["id"].as_str())
                        .collect::<BTreeSet<_>>();
                    for (scope, id) in map {
                        if scope.len() > 2048 {
                            continue;
                        }
                        let Some((kind, target)) = scope.split_once(':') else {
                            continue;
                        };
                        if !matches!(kind, "global" | "workspace" | "terminal")
                            || (kind != "global" && target.is_empty())
                        {
                            continue;
                        }
                        if id.is_null() || id.as_str().is_some_and(|s| live.contains(s)) {
                            output
                                .report
                                .selections
                                .insert(scope.clone(), id.as_str().map(str::to_owned));
                        }
                    }
                }
            }
        }
        if let Some(chats) = &mut output.chats {
            chats.sort_by_key(|row| std::cmp::Reverse(row["updatedAt"].as_u64().unwrap_or(0)));
        }
        Ok(output)
    }

    fn attach(mut self, doc: &mut Value) {
        if let Some(chats) = self.chats {
            if doc["payload"]["aiSessions"].is_null() {
                doc["payload"]["aiSessions"] = Value::Array(chats);
            }
        }
        if self.report != Default::default() {
            doc["desktopHistoryImport"] = serde_json::json!(self.report);
        }
        if let Some(logs) = doc["connectionLogs"].as_array_mut() {
            for log in logs {
                if log["terminalData"].as_str().is_some_and(|v| !v.is_empty()) {
                    continue;
                }
                if let Some(data) = log["id"].as_str().and_then(|id| self.replay.remove(id)) {
                    log["terminalData"] = data.into();
                }
            }
        }
    }
}

pub(super) fn exists(root: &Path) -> bool {
    root.join(PATH).join("CURRENT").is_file()
}

#[cfg(target_os = "macos")]
pub(super) fn validate_upgrade(data: &Desktop) -> std::result::Result<(), DomainError> {
    use seed::Reader;
    let recovery = data.read("netcatty_ai_sessions_idb_recovery_v1")?;
    if blocked(recovery.as_deref()).is_err() {
        data.malformed();
        return Ok(());
    }
    let mut items = if data.root.join(PATH).try_exists().map_err(|_| invalid())? {
        Imported::read(&data.root, recovery.as_deref()).map_err(|_| invalid())?
    } else {
        Imported::default()
    };
    if !items.migration_completed {
        legacy::recover_from(data, data, &mut items, recovery.as_deref())?;
    }
    // The reader already isolates unreadable rows and their replay references.
    // As in seed(), leave them in Electron; database/lock errors above still fail.
    if items.incomplete() {
        data.malformed();
    }
    Ok(())
}

pub(super) fn seed(data: &Desktop, db: &dyn seed::Reader, doc: &mut Value, device: Option<&Device>) -> std::result::Result<(bool, bool), DomainError> {
    let recovery = db.read("netcatty_ai_sessions_idb_recovery_v1")?;
    if db.recovering() && blocked(recovery.as_deref()).is_err() {
        db.malformed();
    }
    let read = if exists(&data.root) {
        #[cfg(target_os = "linux")]
        let deadline = data.lock_deadline;
        #[cfg(not(target_os = "linux"))]
        let deadline = None;
        Imported::read_until(&data.root, recovery.as_deref(), deadline, device)
    } else {
        Ok(Imported::default())
    };
    let Ok(mut items) = read else {
        eprintln!(
            "Skipped Netcatty chat and replay import: unsupported, busy or invalid IndexedDB. Original files were not changed."
        );
        #[cfg(any(target_os="linux",windows))]
        return Err(invalid());
        #[cfg(target_os="macos")]
        {
            db.malformed();
            return Ok((false, false));
        }
    };
    if !items.migration_completed {
        legacy::recover_from(data, db, &mut items, recovery.as_deref())?;
    }
    if !items.report.selections.is_empty()
        && db.read("netcatty_ai_active_session_map_v1")?.is_some()
    {
        items.report.selections.clear();
    }
    let deferred = cfg!(any(target_os = "linux", windows)) && items.deferred_chats > 0
        && items.report.skipped_replays == 0
        && items.report.skipped_chats == items.excluded_chats + items.deferred_chats;
    if items.incomplete() && !deferred {
        eprintln!(
            "Netcatty history import skipped {} chats and {} replays. Original files were not changed.",
            items.report.skipped_chats, items.report.skipped_replays
        );
        // Only individual records from a validated database are recoverable.
        // Never downgrade an error opening or reading the database above.
        db.malformed();
        #[cfg(any(target_os = "linux", windows))]
        if !db.recovering() {
            return Err(invalid());
        }
    }
    let recognized =
        items.chats.is_some() || !items.replay.is_empty() || items.report.skipped_replays > 0;
    items.attach(doc);
    Ok((recognized, deferred))
}
