//! A complete private snapshot, not an overlay: even an empty array after
//! reset is authoritative. Never fall back to Electron for missing entries
//! once a native snapshot exists.
use super::*;
use crate::browser_bookmarks::icons::origin;
use std::io::ErrorKind;

const CACHE: &str = "browser-site-icons-v1.json";
const MAX: usize = 1000;
type Icons = BTreeMap<(String, String), SiteIcon>;

fn invalid_cache() -> DomainError {
    DomainError::Storage("Cannot read or update website icons".into())
}

fn source(root: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(desktop) = active(root) {
        return desktop.root.clone();
    }
    root.to_owned()
}

fn local_root(root: &Path) -> Result<PathBuf, DomainError> {
    // Canonicalize platform aliases such as /var in temporary profiles, but
    // never use a link at the profile itself to redirect cache writes.
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return Err(invalid_cache());
    }
    #[cfg(windows)]
    super::super::windows_io::check_directory(root).map_err(|_| invalid_cache())?;
    root.canonicalize().map_err(|_| invalid_cache())
}

// Independent of vault.lock: a large favicon refresh must not block a vault save.
fn cache_lock(root: &Path) -> Result<File, DomainError> {
    let path = root.join("browser-site-icons.lock");
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(&path) {
        Ok(_) => (),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        _ => return Err(invalid_cache()),
    }
    indexed_db::open(&path).map_err(|_| invalid_cache())
}

fn load(local: &Path, fallback: &Path) -> Result<Icons, DomainError> {
    let icons = match fs::symlink_metadata(local.join(CACHE)) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            match fs::symlink_metadata(fallback.join(ICONS)) {
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Icons::new()),
                Ok(meta) if meta.is_file() => (),
                _ => return Err(invalid_cache()),
            }
            rows(fallback, ICONS)
                .ok_or_else(invalid_cache)?
                .into_iter()
                .take(MAX)
                .filter_map(|v| serde_json::from_value::<SiteIcon>(v).ok()?.normalized())
                .collect::<Vec<_>>()
        }
        Ok(meta) if meta.is_file() => {
            let raw = rows(local, CACHE).ok_or_else(invalid_cache)?;
            if raw.len() > MAX {
                return Err(invalid_cache());
            }
            raw.into_iter()
                .map(|v| {
                    serde_json::from_value::<SiteIcon>(v)
                        .ok()
                        .and_then(SiteIcon::normalized)
                        .ok_or_else(invalid_cache)
                })
                .collect::<Result<_, _>>()?
        }
        _ => return Err(invalid_cache()),
    };
    Ok(icons
        .into_iter()
        .map(|icon| ((icon.host_id.clone(), icon.origin.clone()), icon))
        .collect())
}

impl FileVaultStore {
    /// Device-local view for the calling host. Run on a background thread.
    pub fn browser_site_icons(root: &Path, host: &str) -> BTreeMap<String, SiteIcon> {
        let Ok(local) = local_root(root) else {
            return BTreeMap::new();
        };
        let fallback = source(root);
        let fallback = if fallback == root { &local } else { &fallback };
        #[cfg(windows)]
        let Ok(_guard) = cache_lock(&local).and_then(|file| {
            file.lock_shared().map_err(|_| invalid_cache())?;
            Ok(file)
        }) else {
            return BTreeMap::new();
        };
        load(&local, fallback)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|((id, origin), icon)| (id == host).then_some((origin, icon)))
            .collect()
    }

    /// Write only to the GPUI root. The caller's host and active page URL
    /// are authoritative, regardless of identifiers embedded in a draft.
    pub fn set_browser_site_icon(
        root: &Path,
        host: &str,
        url: &str,
        icon: Option<SiteIcon>,
    ) -> Result<Option<SiteIcon>, DomainError> {
        let origin = origin(url)
            .filter(|_| !host.is_empty() && host.encode_utf16().count() <= 256)
            .ok_or_else(|| DomainError::Validation("Invalid website address".into()))?;
        let fallback = source(root);
        fs::create_dir_all(root).map_err(|_| invalid_cache())?;
        let local = local_root(root)?;
        let fallback = if fallback == root { &local } else { &fallback };
        update(&local, fallback, host, origin, icon)
    }
}

fn update(
    local: &Path,
    fallback: &Path,
    host: &str,
    origin: String,
    icon: Option<SiteIcon>,
) -> Result<Option<SiteIcon>, DomainError> {
    // Lock the stable file, not the inode replaced by the atomic rename.
    // Never use a possibly stale window cache for this read-modify-write.
    let guard = cache_lock(local)?;
    guard.lock().map_err(|_| invalid_cache())?;
    let mut icons = load(local, fallback)?;
    let key = (host.to_owned(), origin);
    let saved = if let Some(mut input) = icon {
        if let Some(old) = icons.get(&key) {
            if input.mode != "custom" && old.mode == "custom" {
                return Ok(Some(old.clone()));
            }
        } else if icons.len() >= MAX {
            return Err(DomainError::Validation("Website icon limit reached".into()));
        }
        input.host_id.clone_from(&key.0);
        input.origin.clone_from(&key.1);
        let next = input
            .normalized()
            .ok_or_else(|| DomainError::Validation("Website icon is empty".into()))?;
        if icons.get(&key) == Some(&next) {
            return Ok(Some(next));
        }
        icons.insert(key, next.clone());
        Some(next)
    } else {
        if icons.remove(&key).is_none() {
            return Ok(None);
        }
        None
    };
    let bytes = serde_json::to_vec(&icons.into_values().collect::<Vec<_>>())
        .map_err(|_| invalid_cache())?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid_cache());
    }
    FileVaultStore::write_atomic(&local.join(CACHE), &bytes)?;
    Ok(saved)
}

#[cfg(test)]
mod tests;
