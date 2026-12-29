use super::*;
use crate::{BrowserBookmark, BrowserBookmarkScope};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;

#[cfg(target_os = "linux")]
type ProfileSource = super::linux_source::Source;
#[cfg(windows)]
type ProfileSource = super::windows_source::Source;
#[cfg(target_os = "macos")]
type ProfileSource = PathBuf;

pub struct BookmarkRecovery {
    target: PathBuf,
    #[cfg(target_os = "linux")]
    profile: Option<super::linux_source::Source>,
    #[cfg(windows)]
    profile: Option<super::windows_source::Source>,
    #[cfg(target_os = "macos")]
    profile: Option<PathBuf>,
    file: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    shared_hosts: Option<[u8; 32]>,
    revision: Option<[u8; 32]>,
    digest: [u8; 32],
    additions: Vec<BrowserBookmark>,
    pub skipped: usize,
    pub missing_hosts: usize,
}

impl BookmarkRecovery {
    pub fn available() -> bool {
        #[cfg(windows)]
        {
            use crate::profile_directory::{electron_directory, profile_directory};
            electron_directory().is_some_and(|root| profile_directory() == Some(root.join("netcatty-gpui")))
        }
        #[cfg(not(windows))]
        true
    }

    pub fn additions(&self) -> &[BrowserBookmark] {
        &self.additions
    }

    pub fn source_unlocked(&self) -> bool {
        if let Some(path) = &self.file {
            return read_bookmarks_file(path)
                .is_ok_and(|bytes| <[u8; 32]>::from(Sha256::digest(bytes)) == self.digest);
        }
        #[cfg(any(target_os = "linux", windows))]
        { self.profile.as_ref().is_some_and(|source| self.target.parent().is_some_and(|local| source.check(local).is_ok())) }
        #[cfg(target_os = "macos")]
        { self.profile.as_ref().is_some_and(|source| check_source_lock(source).is_ok()) }
    }
}

#[cfg(target_os = "macos")]
fn check_source_lock(root: &Path) -> Result<(), DomainError> {
    match read_lock_record(&root.join("app-lock-settings.json")) {
        Ok(record) if record["enabled"] == false => Ok(()),
        _ => Err(DomainError::Storage(
            "The source is locked or its lock record is missing or invalid. / 来源资料已锁定，或锁记录缺失、无效，无法找回书签。".into(),
        )),
    }
}

fn read_bookmarks_file(path: &Path) -> Result<Vec<u8>, DomainError> {
    let file = File::open(path).map_err(|_| invalid())?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| invalid())?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    Ok(bytes)
}

fn changed() -> DomainError {
    DomainError::Storage(
        "Bookmarks or vault changed. Review again. / 书签或资料库已变化，请重新预览。".into(),
    )
}

#[cfg(target_os = "macos")]
fn source(root: &Path) -> Result<Vec<u8>, DomainError> {
    let unavailable = || {
        DomainError::Storage(
            "No readable, unlocked bookmarks. / 未找到可读取且未锁定的书签。".into(),
        )
    };
    check_source_lock(root)?;
    let bytes = source_bytes(root, BOOKMARKS).ok_or_else(unavailable)?;
    check_source_lock(root)?;
    Ok(bytes)
}

fn key(b: &BrowserBookmark) -> (Option<&str>, String) {
    let owner = match b.scope {
        BrowserBookmarkScope::AllHosts => None,
        BrowserBookmarkScope::Host => b.host_id.as_deref(),
    };
    (
        owner,
        url::Url::parse(b.url.trim())
            .map(String::from)
            .unwrap_or_else(|_| b.url.clone()),
    )
}

impl FileVaultStore {
    #[cfg(target_os = "macos")]
    fn shared_host_revision(&self) -> Result<Option<[u8; 32]>, DomainError> {
        self.desktop
            .as_ref()
            .map(|d| {
                let view = d.view.lock().map_err(|_| changed())?;
                Ok(
                    Sha256::digest(serde_json::to_vec(&view["hosts"]).map_err(|_| changed())?)
                        .into(),
                )
            })
            .transpose()
    }

    #[cfg(target_os = "macos")]
    fn bookmark_source(&self) -> Result<PathBuf, DomainError> {
        if let Some(d) = &self.desktop {
            return Ok(d.root.clone());
        }
        Ok(self
            .root_dir()
            .parent()
            .ok_or_else(changed)?
            .join(ELECTRON_NAME))
    }

    // current_doc may seed history and write a sidecar. A preview must not.
    fn bookmark_target(&self) -> Result<(Option<[u8; 32]>, Value), DomainError> {
        if let Some(desktop) = &self.desktop {
            if let Some(doc) = desktop.installed_doc(self.root_dir())? {
                let bytes = serde_json::to_vec(&doc["payload"]["browserBookmarks"]).map_err(|_| changed())?;
                return Ok((Some(Sha256::digest(bytes).into()), doc));
            }
        }
        #[cfg(target_os = "macos")]
        if db::attached(self.root_dir())? != self.shares_desktop() {
            return Err(changed());
        }
        #[cfg(target_os = "macos")]
        if self
            .root_dir()
            .join("desktop-state.pending")
            .try_exists()
            .map_err(|_| changed())?
        {
            return Err(changed());
        }
        match fs::read(self.vault_file_path()) {
            Ok(bytes) => Ok((
                Some(Sha256::digest(&bytes).into()),
                serde_json::from_slice(&bytes).map_err(|_| changed())?,
            )),
            #[cfg(target_os = "macos")]
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.shares_desktop() => {
                let mut doc = json!(VaultSnapshot::default());
                if self.device.is_some() {
                    electron::pack(&mut doc)?;
                }
                Ok((None, doc))
            }
            _ => Err(changed()),
        }
    }

    pub fn preview_browser_bookmarks(&self) -> Result<BookmarkRecovery, DomainError> {
        #[cfg(target_os = "linux")]
        let source = super::linux_source::Source::new(self.root_dir())?;
        #[cfg(windows)]
        let source = super::windows_source::Source::new(self.root_dir())?;
        #[cfg(any(target_os = "linux", windows))]
        let bytes = source.read(self.root_dir())?;
        #[cfg(target_os = "macos")]
        let root = self.bookmark_source()?;
        #[cfg(target_os = "macos")]
        let bytes = source(&root)?;
        #[cfg(target_os = "macos")]
        let shared_hosts = self.shared_host_revision()?;
        #[cfg(not(target_os = "macos"))]
        let shared_hosts = None;
        #[cfg(target_os = "macos")]
        { self.build_recovery(bytes, Some(root), None, shared_hosts) }
        #[cfg(not(target_os = "macos"))]
        { self.build_recovery(bytes, Some(source), None, shared_hosts) }
    }

    /// Import a user-selected bookmark JSON file. The file picker is the
    /// explicit authorization; no legacy profile directory is read.
    pub fn preview_browser_bookmarks_from_file(
        &self,
        path: &Path,
    ) -> Result<BookmarkRecovery, DomainError> {
        let bytes = read_bookmarks_file(path)?;
        #[cfg(target_os = "macos")]
        let shared_hosts = self.shared_host_revision()?;
        #[cfg(not(target_os = "macos"))]
        let shared_hosts = None;
        self.build_recovery(bytes, None, Some(path.to_owned()), shared_hosts)
    }

    fn build_recovery(
        &self,
        bytes: Vec<u8>,
        profile: Option<ProfileSource>,
        file: Option<PathBuf>,
        #[allow(unused_variables)]
        shared_hosts: Option<[u8; 32]>,
    ) -> Result<BookmarkRecovery, DomainError> {
        let mut records: Vec<Value> = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        let total = records.len();
        if total > 1000 {
            return Err(invalid());
        }
        let (revision, mut doc) = self.bookmark_target()?;
        electron::unpack(&mut doc)?;
        if !doc["payload"].is_object() {
            return Err(changed());
        }
        #[cfg(target_os = "macos")]
        if let Some(d) = self.desktop.as_ref().filter(|d| d.root != self.root_dir()) {
            d.attach(&mut doc)?;
        }
        let existing: Option<Vec<BrowserBookmark>> =
            serde_json::from_value(doc["payload"]["browserBookmarks"].take())
                .map_err(|_| changed())?;
        let existing = existing.unwrap_or_default();
        let hosts: HashSet<_> = doc["payload"]["hosts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["id"].as_str())
            .collect();
        let mut ids: HashSet<_> = existing.iter().map(|b| b.id.as_str()).collect();
        let mut urls: HashSet<_> = existing.iter().map(key).collect();
        // Reject ambiguous IDs on both sides of a collision. Never truncate an
        // owner to a different, existing host or promote it to a shared entry.
        let mut seen = HashSet::new();
        let mut duplicate = HashSet::new();
        for id in records.iter().filter_map(|v| v["id"].as_str()) {
            if !seen.insert(id.to_owned()) {
                duplicate.insert(id.to_owned());
            }
        }
        records.retain(|r| {
            (r["id"].is_null()
                || r["id"].as_str().is_some_and(|id| {
                    !duplicate.contains(id)
                        && !id.trim().is_empty()
                        && id.encode_utf16().count() <= 128
                }))
                && (r["scope"] == "all-hosts"
                    || ((r["scope"].is_null() || r["scope"] == "host")
                        && r["hostId"]
                            .as_str()
                            .is_some_and(|h| h.encode_utf16().count() <= 256)))
        });
        let parsed = parse_bookmarks(&records);
        let mut additions = Vec::new();
        let mut missing_hosts = 0;
        for b in &parsed {
            if b.host_id.as_deref().is_some_and(|id| !hosts.contains(id)) {
                missing_hosts += 1;
                continue;
            }
            if !ids.insert(&b.id) || !urls.insert(key(b)) {
                continue;
            }
            if existing.len() + additions.len() >= 1000 {
                return Err(DomainError::Validation(
                    "Bookmark limit reached / 书签数量超限".into(),
                ));
            }
            additions.push(b.clone());
        }
        Ok(BookmarkRecovery {
            target: self.vault_file_path(),
            profile,
            file,
            #[cfg(target_os = "macos")]
            shared_hosts,
            revision,
            digest: Sha256::digest(bytes).into(),
            skipped: total - additions.len() - missing_hosts,
            missing_hosts,
            additions,
        })
    }

    pub fn append_browser_bookmarks(
        &self,
        plan: BookmarkRecovery,
    ) -> Result<Vec<BrowserBookmark>, DomainError> {
        if plan.target != self.vault_file_path() || plan.additions.is_empty() {
            return Err(changed());
        }
        let _lock = self.write_lock()?;
        let (revision, mut doc) = self.bookmark_target()?;
        if revision != plan.revision {
            return Err(changed());
        }
        #[cfg(target_os = "macos")]
        if plan.shared_hosts != self.shared_host_revision()? {
            return Err(changed());
        }
        if plan.file.is_none() {
            #[cfg(target_os = "macos")]
            if plan.profile.as_ref() != Some(&self.bookmark_source()?) {
                return Err(changed());
            }
        }
        let rows = &mut doc["payload"]["browserBookmarks"];
        if rows.is_null() {
            *rows = json!([]);
        }
        rows.as_array_mut()
            .ok_or_else(changed)?
            .extend(plan.additions.iter().map(|b| json!(b)));
        let result = serde_json::from_value(rows.clone()).map_err(|_| changed())?;
        let current = if let Some(path) = &plan.file {
            read_bookmarks_file(path)?
        } else {
            #[cfg(any(target_os = "linux", windows))]
            { plan.profile.as_ref().ok_or_else(changed)?.read(self.root_dir())? }
            #[cfg(target_os = "macos")]
            { source(&self.bookmark_source()?)? }
        };
        let digest: [u8; 32] = Sha256::digest(current).into();
        if digest != plan.digest {
            return Err(changed());
        }
        if self.desktop.as_ref().is_some_and(|d| d.root == self.root_dir()) {
            self.write_json(doc)?;
        } else {
            let bytes = serde_json::to_vec_pretty(&doc).map_err(|_| changed())?;
            Self::write_atomic(&plan.target, &bytes)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_bookmark_recovery_requires_explicit_plan_and_rejects_changed_file() {
        let base = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
        fs::create_dir_all(&base).unwrap();
        let local = base.join("native");
        fs::create_dir_all(&local).unwrap();
        let store = FileVaultStore::with_dir(local);
        let mut snap = store.initialize_if_absent(Default::default()).unwrap();
        snap.payload.hosts.push(crate::Host {
            id: "west".into(),
            label: "West".into(),
            hostname: "west.invalid".into(),
            ..Default::default()
        });
        store.save_snapshot(&snap).unwrap();
        let file = base.join("bookmarks.json");
        fs::write(&file, r#"[{"id":"one","hostId":"west","url":"https://lab.invalid"},{"id":"missing","hostId":"missing","url":"https://x.invalid"}]"#).unwrap();
        let plan = store.preview_browser_bookmarks_from_file(&file).unwrap();
        assert_eq!(plan.additions().len(), 1);
        assert_eq!(plan.missing_hosts, 1);
        assert!(plan.source_unlocked());
        fs::write(&file, format!("{} ", fs::read_to_string(&file).unwrap())).unwrap();
        assert!(!plan.source_unlocked());
        assert!(store.append_browser_bookmarks(plan).is_err());
        let plan = store.preview_browser_bookmarks_from_file(&file).unwrap();
        store.append_browser_bookmarks(plan).unwrap();
        let saved = store.load_snapshot().unwrap().payload.browser_bookmarks.unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, "one");
        let plan = store.preview_browser_bookmarks_from_file(&file).unwrap();
        assert!(plan.additions().is_empty());
        let _ = fs::remove_dir_all(base);
    }
}
