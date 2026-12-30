//! Host selections never contain credentials. Persistent handles authorize one
//! saved endpoint in one immutable package generation. Other handles expire.
mod picker;
mod probes;
pub use picker::HostPicker;

use super::package;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    endpoint: String,
    expires: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tunnel: Option<String>,
    #[serde(default)]
    issued: u64,
    #[serde(skip)]
    revoked: CancellationToken,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Records {
    #[serde(skip)]
    revision: Option<String>,
    // Only one batch of temporary references can be current per runtime.
    // Its revocation marker must outlive the native picker, never a restart.
    #[serde(skip)]
    selection: Option<std::sync::Arc<HostPicker>>,
    owner: String,
    entries: BTreeMap<String, Entry>,
}
const MAX_SAVED: usize = 128;

fn key(token: &str) -> String {
    package::hash(token.as_bytes())
}

impl Records {
    fn issue(&mut self, mut saved: Entry) -> Result<String, &'static str> {
        let mut nonce = [0u8; 24];
        aws_lc_rs::rand::fill(&mut nonce).map_err(|_| BAD)?;
        let token = format!("hb_{}", URL_SAFE_NO_PAD.encode(nonce));
        // Match Electron's replacement scope. A stream target is never a
        // grant for the host itself, or for a different stream destination.
        self.entries
            .retain(|_, old| old.expires != 0 || old.id != saved.id || old.tunnel != saved.tunnel);
        saved.issued = self
            .entries
            .values()
            .map(|e| e.issued)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(BAD)?;
        let mut existing: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| e.expires == 0)
            .map(|(k, e)| (e.issued, k.clone()))
            .collect();
        if existing.len() >= MAX_SAVED {
            existing.sort();
            let count = existing.len() + 1 - MAX_SAVED;
            for (_, k) in existing.into_iter().take(count) {
                self.entries.remove(&k);
            }
        }
        self.entries.insert(key(&token), saved);
        Ok(token)
    }
}

pub struct HostBindings {
    path: PathBuf,
    stop: CancellationToken,
    records: Mutex<Records>,
    pickers: Mutex<Vec<std::sync::Weak<HostPicker>>>,
    probe_slots: tokio::sync::Semaphore,
    pub(super) operations: super::monitor::MonitorOperations,
    pub sftp: super::host_sftp::HostSftpOperations,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
const BAD: &str = "Host binding unavailable";
// Serialize the last cancellation check with revocation on this host.
static PUBLISH: Mutex<()> = Mutex::new(());
fn lock_file(directory: &std::path::Path) -> Result<std::fs::File, &'static str> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join(".host-bindings.lock"))
        .map_err(|_| BAD)?;
    file.try_lock().map_err(|_| BAD)?;
    Ok(file)
}

fn read_file(path: &std::path::Path) -> Result<Option<Vec<u8>>, &'static str> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(meta) if meta.is_file() => package::read_bounded(path, 512 << 10)
            .map(Some)
            .map_err(|_| BAD),
        _ => Err(BAD),
    }
}

pub(super) fn clear(directory: &std::path::Path) -> Result<(), String> {
    let _guard = PUBLISH.lock();
    if !directory.try_exists().map_err(|_| BAD)? {
        return Ok(());
    }
    let _lock = lock_file(directory)?;
    picker::clear(directory).and(
        match std::fs::remove_file(directory.join("host-bindings.json")) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(BAD.into()),
        },
    )
}

impl HostBindings {
    pub(super) fn load(
        directory: &std::path::Path,
        generation: &str,
        stop: CancellationToken,
    ) -> Self {
        let path = directory.join("host-bindings.json");
        let bytes = read_file(&path).ok().flatten();
        let records = Self::decode(bytes.as_deref(), generation);
        Self {
            path,
            stop,
            records: Mutex::new(records),
            pickers: Mutex::default(),
            probe_slots: tokio::sync::Semaphore::new(probes::PER_RUNTIME),
            operations: Default::default(),
            sftp: Default::default(),
        }
    }
    /// Watch outstanding pickers and durable authorities. Never import a new grant in the background:
    /// the next write must still detect that its original snapshot is stale.
    pub(super) fn observe_revocations(
        self: &std::sync::Arc<Self>,
        runtime: &tokio::runtime::Handle,
    ) {
        let weak = std::sync::Arc::downgrade(self);
        let stop = self.stop.clone();
        runtime.spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                }
                let Some(owner) = weak.upgrade() else { break };
                let durable = owner
                    .records
                    .lock()
                    .entries
                    .values()
                    .any(|e| e.expires == 0);
                if !durable && owner.pickers.lock().is_empty() {
                    continue;
                }
                if tokio::task::spawn_blocking(move || {
                    owner.check_pickers();
                    if durable {
                        owner.check_revocations();
                    }
                })
                .await
                .is_err()
                {
                    break;
                }
            }
        });
    }

    fn check_revocations(&self) {
        let (revision, owner) = {
            let records = self.records.lock();
            (records.revision.clone(), records.owner.clone())
        };
        // Keep disk I/O off the UI thread and outside the records lock.
        let file = read_file(&self.path);
        let bytes = file.as_ref().ok().and_then(|v| v.as_deref());
        if file.is_ok() && bytes.map(package::hash) == revision {
            return;
        }
        let disk = Self::decode(bytes, &owner);
        let mut records = self.records.lock();
        if records.revision != revision || self.stop.is_cancelled() {
            return;
        }
        records.entries.retain(|digest, old| {
            if old.expires != 0
                || disk.entries.get(digest).is_some_and(|new| {
                    old.id == new.id && old.endpoint == new.endpoint && old.tunnel == new.tunnel
                })
            {
                return true;
            }
            old.revoked.cancel();
            self.sftp.evict_digest(digest);
            false
        });
    }

    fn decode(bytes: Option<&[u8]>, generation: &str) -> Records {
        let mut records = bytes
            .and_then(|data| serde_json::from_slice::<Records>(data).ok())
            .filter(|r| r.owner == generation && r.entries.len() <= 512)
            .unwrap_or_else(|| Records {
                owner: generation.into(),
                ..Default::default()
            });
        records.revision = bytes.map(package::hash);
        // Older GPUI profiles used the bearer token as the map key. Import
        // only durable records and convert on the next successful write.
        records.entries = records
            .entries
            .into_iter()
            .filter_map(|(id, entry)| {
                if entry.expires != 0 {
                    return None;
                }
                if id.starts_with("hb_") {
                    return Some((key(&id), entry));
                }
                (id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some((id, entry))
            })
            .collect();
        records
    }

    pub fn resolve(&self, token: &str, durable: bool) -> Option<String> {
        if self.stop.is_cancelled() {
            return None;
        }
        let records = self.records.lock();
        let entry = records.entries.get(&key(token))?;
        (entry.tunnel.is_none() && (entry.expires == 0 || (!durable && entry.expires > now())))
            .then(|| entry.id.clone())
    }
    // Both durable kinds may name a host in a user-confirmed requestConnect
    // or a metadata refresh. They are not interchangeable for other actions.
    pub fn review_host(&self, token: &str) -> Option<String> {
        if self.stop.is_cancelled() {
            return None;
        }
        let records = self.records.lock();
        let entry = records.entries.get(&key(token))?;
        (entry.expires == 0).then(|| entry.id.clone())
    }

    // Revisions for short-lived targets are the opaque handle issued with
    // the selection. The guest must return the full reference unchanged.
    pub fn valid_selection(
        &self,
        target: &serde_json::Value,
        expected: &serde_json::Value,
    ) -> bool {
        let Some(handle) = target["handle"].as_str() else {
            return false;
        };
        if self.stop.is_cancelled()
            || target["kind"] != "host.selection"
            || target["scope"] != "metadata"
            || target["revision"] != handle
            || expected != handle
        {
            return false;
        }
        self.records
            .lock()
            .entries
            .get(&key(handle))
            .is_some_and(|entry| {
                entry.expires > now() && target["expiresAt"].as_u64() == Some(entry.expires)
            })
    }

    pub fn matches(&self, token: &str, id: &str, endpoint: &str) -> bool {
        !self.stop.is_cancelled()
            && self
                .records
                .lock()
                .entries
                .get(&key(token))
                .is_some_and(|r| {
                    r.id == id
                        && r.endpoint == package::hash(endpoint.as_bytes())
                        && (r.expires == 0 || r.expires > now())
                })
    }
    fn persist(&self, records: &Records) -> Result<String, &'static str> {
        use std::io::Write;
        let mut temp =
            tempfile::NamedTempFile::new_in(self.path.parent().ok_or(BAD)?).map_err(|_| BAD)?;
        let permanent = Records {
            revision: None,
            selection: None,
            owner: records.owner.clone(),
            entries: records
                .entries
                .iter()
                .filter(|(_, r)| r.expires == 0)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        let bytes = serde_json::to_vec(&permanent).map_err(|_| BAD)?;
        temp.write_all(&bytes).map_err(|_| BAD)?;
        if self.stop.is_cancelled() {
            return Err(BAD);
        }
        temp.persist(&self.path).map_err(|_| BAD)?;
        Ok(package::hash(&bytes))
    }

    fn publish(
        &self,
        records: &mut Records,
        mut next: Records,
        picker: Option<&HostPicker>,
    ) -> Result<(), &'static str> {
        let _guard = PUBLISH.lock();
        let _lock = lock_file(self.path.parent().ok_or(BAD)?)?;
        if self.stop.is_cancelled() {
            return Err(BAD);
        }
        if let Some(picker) = picker {
            picker.verify(self)?;
        }
        let bytes = read_file(&self.path)?;
        let conflict = bytes.as_deref().map(package::hash) != records.revision;
        if conflict {
            // A second worker published first. Refresh durable grants without
            // replaying this stale selection or losing live cancellation links.
            next = Self::decode(bytes.as_deref(), &records.owner);
            if let Some(data) = bytes.as_deref() {
                let disk: Records = serde_json::from_slice(data).map_err(|_| BAD)?;
                if disk.owner != records.owner || disk.entries.len() > 512 {
                    next.revision = records.revision.clone();
                }
            }
            for (digest, entry) in &mut next.entries {
                if let Some(old) = records.entries.get(digest) {
                    if old.id == entry.id
                        && old.endpoint == entry.endpoint
                        && old.tunnel == entry.tunnel
                    {
                        entry.revoked = old.revoked.clone();
                    }
                }
            }
        } else {
            next.revision = Some(self.persist(&next)?);
        }
        for (digest, old) in &records.entries {
            if old.expires == 0
                && !next.entries.get(digest).is_some_and(|new| {
                    old.id == new.id && old.endpoint == new.endpoint && old.tunnel == new.tunnel
                })
            {
                old.revoked.cancel();
                self.sftp.evict_digest(digest);
            }
        }
        *records = next;
        if conflict {
            Err("Host bindings changed. Reload and try again.")
        } else {
            Ok(())
        }
    }

    pub fn select(
        &self,
        hosts: &[(String, String)],
        durable: bool,
    ) -> Result<Vec<(String, u64, Option<String>)>, &'static str> {
        self.select_with_reuse(hosts, durable, &[])
    }

    // Only reuse a capability the caller already holds, and only for the
    // exact endpoint just approved in the host picker.
    pub fn select_with_reuse(
        &self,
        hosts: &[(String, String)],
        durable: bool,
        reuse: &[&str],
    ) -> Result<Vec<(String, u64, Option<String>)>, &'static str> {
        self.select_checked(hosts, durable, reuse, None)
    }

    pub fn select_for_picker(
        &self,
        hosts: &[(String, String)],
        durable: bool,
        reuse: &[&str],
        picker: &std::sync::Arc<HostPicker>,
    ) -> Result<Vec<(String, u64, Option<String>)>, &'static str> {
        self.select_checked(hosts, durable, reuse, Some(picker))
    }

    fn select_checked(
        &self,
        hosts: &[(String, String)],
        durable: bool,
        reuse: &[&str],
        picker: Option<&std::sync::Arc<HostPicker>>,
    ) -> Result<Vec<(String, u64, Option<String>)>, &'static str> {
        if reuse.len() > MAX_SAVED || (!durable && !reuse.is_empty()) {
            return Err(BAD);
        }
        let known: BTreeMap<_, _> = reuse.iter().map(|&token| (key(token), token)).collect();
        if hosts.is_empty() || hosts.len() > 50 || self.stop.is_cancelled() {
            return Err(BAD);
        }
        let mut records = self.records.lock();
        let mut next = records.clone();
        next.selection = picker.cloned();
        // Only successful picker submissions supersede the last selection.
        next.entries.retain(|_, entry| entry.expires == 0);
        let mut handles = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let expires = now() + 300_000;
        for (id, endpoint) in hosts {
            if id.is_empty() || id.len() > 256 || !seen.insert(id) {
                return Err(BAD);
            }
            let handle = uuid::Uuid::new_v4().simple().to_string();
            let entry = Entry {
                id: id.clone(),
                endpoint: package::hash(endpoint.as_bytes()),
                expires,
                tunnel: None,
                issued: 0,
                revoked: CancellationToken::new(),
            };
            next.entries.insert(key(&handle), entry.clone());
            let existing = known.iter().find_map(|(digest, token)| {
                let prior = next.entries.get(digest)?;
                (prior.expires == 0
                    && prior.tunnel.is_none()
                    && prior.id == *id
                    && prior.endpoint == entry.endpoint)
                    .then(|| (*token).to_owned())
            });
            let token = if existing.is_some() {
                existing
            } else if durable {
                // Never return a reused grant that a later item in this batch evicts.
                if !known.is_empty()
                    && next.entries.values().filter(|e| e.expires == 0).count() >= MAX_SAVED
                    && !next
                        .entries
                        .values()
                        .any(|e| e.expires == 0 && e.id == *id && e.tunnel.is_none())
                {
                    return Err(BAD);
                }
                Some(next.issue(Entry {
                    expires: 0,
                    ..entry
                })?)
            } else {
                None
            };
            handles.push((handle, expires, token));
        }
        if durable {
            self.publish(&mut records, next, picker.map(std::sync::Arc::as_ref))?;
        } else if let Some(picker) = picker {
            let _guard = PUBLISH.lock();
            let _lock = lock_file(self.path.parent().ok_or(BAD)?)?;
            picker.verify(self)?;
            *records = next;
        } else {
            *records = next;
        }
        Ok(handles)
    }
    pub fn resolve_tunnel(&self, token: &str, destination: &str) -> Option<String> {
        if self.stop.is_cancelled() {
            return None;
        }
        let records = self.records.lock();
        let entry = records.entries.get(&key(token))?;
        (entry.expires == 0
            && entry.tunnel.as_ref() == Some(&package::hash(destination.as_bytes())))
        .then(|| entry.id.clone())
    }

    // Persist only after a successful SSH open. Never widen the saved grant
    // to the host itself or invalidate other targets in the same selection.
    pub fn remember_tunnel(&self, handle: &str, destination: &str) -> Result<String, &'static str> {
        let mut records = self.records.lock();
        let entry = records
            .entries
            .get(&key(handle))
            .filter(|entry| entry.expires > now())
            .ok_or(BAD)?;
        let digest = package::hash(destination.as_bytes());
        if self.stop.is_cancelled() {
            return Err(BAD);
        }
        let mut next = records.clone();
        let token = next.issue(Entry {
            id: entry.id.clone(),
            endpoint: entry.endpoint.clone(),
            expires: 0,
            issued: 0,
            tunnel: Some(digest),
            revoked: CancellationToken::new(),
        })?;
        let selection = records.selection.clone();
        self.publish(&mut records, next, selection.as_deref())?;
        Ok(token)
    }

    /// Observe a tunnel only for its previously approved destination.
    pub fn watch_tunnel(&self, token: &str, destination: &str) -> Option<CancellationToken> {
        let records = self.records.lock();
        let entry = records.entries.get(&key(token))?;
        (entry.expires == 0
            && !self.stop.is_cancelled()
            && entry.tunnel.as_ref() == Some(&package::hash(destination.as_bytes())))
        .then(|| entry.revoked.child_token())
    }

    pub fn watch_host(&self, token: &str) -> Option<CancellationToken> {
        let records = self.records.lock();
        let entry = records.entries.get(&key(token))?;
        (entry.expires == 0 && entry.tunnel.is_none() && !self.stop.is_cancelled())
            .then(|| entry.revoked.child_token())
    }

    pub fn revoke(&self, token: &str) -> Result<bool, &'static str> {
        let mut records = self.records.lock();
        let digest = key(token);
        if !records.entries.get(&digest).is_some_and(|e| e.expires == 0) {
            return Ok(false);
        }
        let mut next = records.clone();
        next.entries.remove(&digest);
        self.publish(&mut records, next, None)?;
        Ok(true)
    }
}

#[cfg(test)]
pub(super) fn revoke_in_child(directory: &std::path::Path, token: &str) {
    use std::io::Write;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "plugin_host::bindings::external_revoke_fixture"])
        .env("NETCATTY_BINDING_TEST_DIR", directory)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(token.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn external_revoke_fixture() {
    use std::io::Read;
    let Some(dir) = std::env::var_os("NETCATTY_BINDING_TEST_DIR") else {
        return;
    };
    let mut token = String::new();
    std::io::stdin()
        .take(256)
        .read_to_string(&mut token)
        .unwrap();
    if token == "clear-fixture" {
        let root = std::path::Path::new(&dir);
        assert!(root.join("temporary-selection.fixture").is_file());
        clear(root).unwrap();
        return;
    }
    let owner = HostBindings::load(
        std::path::Path::new(&dir),
        "external-fixture",
        CancellationToken::new(),
    );
    assert_eq!(owner.revoke(&token), Ok(true));
}

#[test]
fn stale_picker_cannot_restore_revoked_grants_or_discard_new_ones() {
    let root = tempfile::tempdir().unwrap();
    let load = || HostBindings::load(root.path(), "pkg", CancellationToken::new());
    let current = load();
    let hosts = [
        ("one".into(), "server".into()),
        ("two".into(), "other".into()),
    ];
    let tokens = current.select(&hosts, true).unwrap();
    let old = tokens[0].2.as_deref().unwrap();
    let kept = tokens[1].2.as_deref().unwrap();
    let stale = load();
    let removed_watch = stale.watch_host(old).unwrap();
    let kept_watch = stale.watch_host(kept).unwrap();
    let newest = current
        .select(&hosts[..1], true)
        .unwrap()
        .remove(0)
        .2
        .unwrap();
    let before = std::fs::read(&current.path).unwrap();
    assert!(stale.select_with_reuse(&hosts, true, &[old, kept]).is_err());
    assert!(before == std::fs::read(&current.path).unwrap());
    assert!(removed_watch.is_cancelled());
    assert!(!kept_watch.is_cancelled());
    assert!(stale.resolve(old, true).is_none());
    assert!(stale.matches(&newest, "one", "server"));
    stale
        .select_with_reuse(&hosts, true, &[&newest, kept])
        .unwrap();
    stale.revoke(kept).unwrap();
    assert!(kept_watch.is_cancelled());
    assert!(current.revoke(&newest).is_err());
    let restored = load();
    assert!(restored.matches(&newest, "one", "server"));
    assert!(restored.resolve(kept, true).is_none());
    clear(root.path()).unwrap();
    assert!(restored.select(&hosts, true).is_err());
    assert!(!restored.path.exists());
    assert!(restored.resolve(&newest, true).is_none());
}

#[test]
fn repeated_picker_only_preserves_matching_presented_grants() {
    let root = tempfile::tempdir().unwrap();
    let load = || HostBindings::load(root.path(), "pkg", CancellationToken::new());
    let a = load();
    let host = ("one".to_owned(), "server".to_owned());
    let other = ("two".to_owned(), "server".to_owned());
    let first = a.select(&[host.clone()], true).unwrap().remove(0);
    let token = first.2.unwrap();
    let watch = a.watch_host(&token).unwrap();
    let selected = a
        .select_with_reuse(&[host.clone(), other], true, &[&token])
        .unwrap();
    assert_eq!(selected[0].2.as_ref(), Some(&token));
    assert_ne!(selected[1].2.as_ref(), Some(&token));
    assert_ne!(first.0, selected[0].0);
    assert!(a.resolve(&first.0, false).is_none());
    assert!(!watch.is_cancelled());
    assert!(load().matches(&token, "one", "server"));
    assert!(a.select_with_reuse(&[host], false, &[&token]).is_err());
    let changed = [("one".to_owned(), "replacement".to_owned())];
    let replacement = a
        .select_with_reuse(&changed, true, &[&token])
        .unwrap()
        .remove(0)
        .2
        .unwrap();
    assert_ne!(replacement, token);
    assert!(watch.is_cancelled());
    assert!(load().matches(&replacement, "one", "replacement"));
    a.select(&changed, true).unwrap();
    assert!(a.resolve(&replacement, true).is_none());
}

#[test]
fn host_handles_expire_and_never_cross_package_or_endpoint() {
    let root = tempfile::tempdir().unwrap();
    let load =
        |generation: &str| HostBindings::load(root.path(), generation, CancellationToken::new());
    let a = load("a");
    let (short, _, long) = a
        .select(&[("host".into(), "server".into())], true)
        .unwrap()
        .remove(0);
    let long = long.unwrap();
    assert!(long.starts_with("hb_"));
    assert!(a.matches(&long, "host", "server"));
    assert!(!a.matches(&long, "host", "replacement"));
    assert_eq!(a.resolve(&short, true), None);
    assert_eq!(load("b").resolve(&long, true), None);
    let same = load("a");
    assert_eq!(same.resolve(&long, true).as_deref(), Some("host"));
    assert_eq!(same.resolve(&short, false), None);
    same.revoke(&long).unwrap();
    assert_eq!(load("a").resolve(&long, true), None);
}

#[test]
fn tunnel_grants_are_bound_to_one_destination_and_not_host_grants() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let load = || HostBindings::load(dir.path(), "a", CancellationToken::new());
    let bindings = load();
    let hosts = [("host".into(), "server".into())];
    let (handle, expires, token) = bindings.select(&hosts, true).unwrap().remove(0);
    let host = token.unwrap();
    let target = json!({"kind":"host.selection","scope":"metadata","handle":handle,"revision":handle,"expiresAt":expires});
    let destination = "tcp://127.0.0.1:5432";
    assert!(bindings.resolve_tunnel(&host, destination).is_none());
    let tunnel = bindings.remember_tunnel(&handle, destination).unwrap();
    assert_eq!(bindings.review_host(&tunnel).as_deref(), Some("host"));
    assert!(bindings.resolve(&tunnel, true).is_none());
    assert!(bindings.resolve(&tunnel, false).is_none());
    assert!(bindings.valid_selection(&target, &json!(handle)));
    assert!(bindings
        .resolve_tunnel(&tunnel, "tcp://127.0.0.1:5433")
        .is_none());
    assert!(bindings
        .resolve_tunnel(&tunnel, "tls://127.0.0.1:5432")
        .is_none());
    assert_eq!(
        load().resolve_tunnel(&tunnel, destination).as_deref(),
        Some("host")
    );
    bindings
        .records
        .lock()
        .entries
        .get_mut(&key(&handle))
        .unwrap()
        .expires = 1;
    let mut expired = target.clone();
    expired["expiresAt"] = json!(1);
    assert!(!bindings.valid_selection(&expired, &json!(handle)));
    assert!(bindings.remember_tunnel(&handle, destination).is_err());
    let renewed = bindings.select(&hosts, true).unwrap()[0].2.clone().unwrap();
    assert_ne!(renewed, host);
    assert!(bindings.resolve(&host, true).is_none());
    bindings.revoke(&tunnel).unwrap();
    assert!(load().resolve_tunnel(&tunnel, destination).is_none());
    assert!(bindings.resolve(&renewed, true).is_some());
}

#[test]
fn revoking_one_host_cancels_its_watchers_only_after_persistence() {
    let root = tempfile::tempdir().unwrap();
    let bindings = HostBindings::load(root.path(), "runtime", CancellationToken::new());
    let hosts = [
        ("one".into(), "endpoint".into()),
        ("two".into(), "other".into()),
    ];
    let selected = bindings.select(&hosts, true).unwrap();
    let token = selected[0].2.as_deref().unwrap();
    let one = bindings.watch_host(token).unwrap();
    let two = bindings
        .watch_host(selected[1].2.as_deref().unwrap())
        .unwrap();
    assert!(bindings.watch_host(&selected[0].0).is_none());
    assert_eq!(bindings.revoke(&selected[0].0), Ok(false));
    // Replacing temporary references must not sever existing cancellation links.
    bindings.select(&hosts, false).unwrap();
    let next = bindings.watch_host(token).unwrap();
    let saved = std::fs::read(&bindings.path).unwrap();
    std::fs::remove_file(&bindings.path).unwrap();
    std::fs::create_dir(&bindings.path).unwrap();
    assert!(bindings.revoke(token).is_err());
    assert!(bindings.select(&hosts, true).is_err());
    assert!(bindings.watch_host(token).is_some());
    assert!(!one.is_cancelled());
    std::fs::remove_dir(&bindings.path).unwrap();
    std::fs::write(&bindings.path, saved).unwrap();
    assert_eq!(bindings.revoke(token), Ok(true));
    assert!(one.is_cancelled() && next.is_cancelled());
    assert!(!two.is_cancelled());
    assert!(bindings.watch_host(token).is_none());
}

#[test]
fn legacy_keys_are_readable_but_reissued_grants_store_only_digests() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("host-bindings.json");
    let old = "hb_0123456789abcdef0123456789abcdef";
    let data = serde_json::json!({"owner":"a","entries":{(old):{
        "id":"one","endpoint":key("endpoint"),"expires":0
    }}});
    std::fs::write(&path, data.to_string()).unwrap();
    let load = || HostBindings::load(root.path(), "a", CancellationToken::new());
    let owner = load();
    let watch = owner.watch_host(old).unwrap();
    let hosts = [("one".to_owned(), "endpoint".to_owned())];
    let (handle, _, _) = owner.select(&hosts, false).unwrap().remove(0);
    let first = owner.remember_tunnel(&handle, "tcp://one:10").unwrap();
    let other = owner.remember_tunnel(&handle, "tcp://one:11").unwrap();
    let second = owner.remember_tunnel(&handle, "tcp://one:10").unwrap();
    assert_ne!(first, second);
    assert!(owner.resolve_tunnel(&first, "tcp://one:10").is_none());
    assert!(load().matches(old, "one", "endpoint"));
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains(&key(old)) && !content.contains(old));
    assert!(!watch.is_cancelled());
    let renewed = owner.select(&hosts, true).unwrap()[0].2.clone().unwrap();
    assert!(watch.is_cancelled());
    let restored = load();
    assert!(restored.resolve(old, true).is_none());
    assert!(restored.matches(&renewed, "one", "endpoint"));
    assert!(restored.resolve_tunnel(&other, "tcp://one:11").is_some());
    assert!(restored.resolve_tunnel(&second, "tcp://one:10").is_some());
    let content = std::fs::read_to_string(&path).unwrap();
    for token in [renewed, other, second] {
        assert!(!content.contains(&token));
        let digest = key(&token);
        assert!(content.contains(&digest));
        assert!(restored.review_host(&digest).is_none());
        assert_eq!(restored.revoke(&digest), Ok(false));
    }
}

#[test]
fn keep_only_latest_128_grants_across_worker_restarts() {
    let root = tempfile::tempdir().unwrap();
    let load = || HostBindings::load(root.path(), "a", CancellationToken::new());
    let first = load();
    let issue = |owner: &HostBindings, start: usize, size: usize| {
        let hosts: Vec<_> = (start..start + size)
            .map(|n| (n.to_string(), "endpoint".to_owned()))
            .collect();
        owner.select(&hosts, true).unwrap()
    };
    let initial = issue(&first, 0, 50);
    issue(&first, 50, 50);
    let second = load();
    let first_key = initial[0].2.as_deref().unwrap();
    let next_key = initial[1].2.as_deref().unwrap();
    let removed = second.watch_host(first_key).unwrap();
    let kept = second.watch_host(next_key).unwrap();
    issue(&second, 100, 29);
    assert!(removed.is_cancelled() && !kept.is_cancelled());
    let restored = load();
    assert_eq!(restored.records.lock().entries.len(), 128);
    assert_eq!(restored.resolve(first_key, true), None);
    assert_eq!(restored.resolve(next_key, true).as_deref(), Some("1"));
}
