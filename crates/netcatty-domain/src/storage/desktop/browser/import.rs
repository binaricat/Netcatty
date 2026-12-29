use super::*;
use crate::{BrowserBookmark, BrowserBookmarkScope};

pub struct BookmarkImport {
    target: PathBuf,
    file: PathBuf,
    revision: [u8; 32],
    digest: [u8; 32],
    additions: Vec<BrowserBookmark>,
    pub skipped: usize,
    pub missing_hosts: usize,
}

impl BookmarkImport {
    pub fn additions(&self) -> &[BrowserBookmark] {
        &self.additions
    }

    pub fn file_unchanged(&self) -> bool {
        read_bookmarks_file(&self.file)
            .is_ok_and(|bytes| <[u8; 32]>::from(Sha256::digest(bytes)) == self.digest)
    }
}

fn read_bookmarks_file(path: &Path) -> Result<Vec<u8>, DomainError> {
    let file = File::open(path).map_err(|_| invalid())?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    Ok(bytes)
}

fn changed() -> DomainError {
    DomainError::Storage(
        "Bookmark file or vault changed. Review again. / 书签文件或资料库已变化，请重新预览。"
            .into(),
    )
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
    fn bookmark_target(&self) -> Result<([u8; 32], Value), DomainError> {
        if let Some(desktop) = &self.desktop {
            let doc = desktop.installed_doc()?;
            // Both the bookmark list and the hosts that authorize scoped additions
            // must still match the preview on every platform.
            let payload = &doc["payload"];
            let bytes = serde_json::to_vec(&(&payload["browserBookmarks"], &payload["hosts"]))
                .map_err(|_| changed())?;
            return Ok((Sha256::digest(bytes).into(), doc));
        }
        let bytes = fs::read(self.vault_file_path()).map_err(|_| changed())?;
        Ok((
            Sha256::digest(&bytes).into(),
            serde_json::from_slice(&bytes).map_err(|_| changed())?,
        ))
    }

    /// Only the file explicitly selected by the user may supply new bookmarks.
    pub fn preview_browser_bookmarks_from_file(
        &self,
        path: &Path,
    ) -> Result<BookmarkImport, DomainError> {
        let bytes = read_bookmarks_file(path)?;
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
        Ok(BookmarkImport {
            target: self.root_dir().to_owned(),
            file: path.to_owned(),
            revision,
            digest: Sha256::digest(bytes).into(),
            skipped: total - additions.len() - missing_hosts,
            missing_hosts,
            additions,
        })
    }

    pub fn append_browser_bookmarks(
        &self,
        plan: BookmarkImport,
    ) -> Result<Vec<BrowserBookmark>, DomainError> {
        if plan.target != self.root_dir() || plan.additions.is_empty() {
            return Err(changed());
        }
        let _lock = self.write_lock()?;
        let (revision, mut doc) = self.bookmark_target()?;
        if revision != plan.revision || !plan.file_unchanged() {
            return Err(changed());
        }
        let rows = &mut doc["payload"]["browserBookmarks"];
        if rows.is_null() {
            *rows = json!([]);
        }
        rows.as_array_mut()
            .ok_or_else(changed)?
            .extend(plan.additions.iter().map(|b| json!(b)));
        let result = serde_json::from_value(rows.clone()).map_err(|_| changed())?;
        if self.shares_desktop() {
            self.write_json(doc)?;
        } else {
            // Preserve sealed fields in an already packed standalone document.
            let bytes = serde_json::to_vec_pretty(&doc).map_err(|_| changed())?;
            Self::write_atomic(&self.vault_file_path(), &bytes)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_bookmark_import_rechecks_file_and_hosts_before_appending() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        let store = FileVaultStore::with_dir(base.clone());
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
        fs::write(&file, format!("{} ", fs::read_to_string(&file).unwrap())).unwrap();
        assert!(store.append_browser_bookmarks(plan).is_err());
        let plan = store.preview_browser_bookmarks_from_file(&file).unwrap();
        store
            .edit_snapshot(|s| {
                s.payload.hosts.clear();
                Ok(())
            })
            .unwrap();
        assert!(store.append_browser_bookmarks(plan).is_err());
        store.save_snapshot(&snap).unwrap();
        let plan = store.preview_browser_bookmarks_from_file(&file).unwrap();
        store.append_browser_bookmarks(plan).unwrap();
        let saved = store
            .load_snapshot()
            .unwrap()
            .payload
            .browser_bookmarks
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, "one");
        let plan = store.preview_browser_bookmarks_from_file(&file).unwrap();
        assert!(plan.additions().is_empty());
        let _ = fs::remove_dir_all(base);
    }
}
