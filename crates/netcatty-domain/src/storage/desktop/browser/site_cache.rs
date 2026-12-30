//! Electron and GPUI share one device-local icon file, keyed by host and origin.
use super::*;
use crate::browser_bookmarks::icons::origin;
use std::io::ErrorKind;

const MAX: usize = 1000;

fn invalid_cache() -> DomainError {
    DomainError::Storage("Cannot read or update website icons".into())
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

fn load(local: &Path) -> Result<Vec<Value>, DomainError> {
    match fs::symlink_metadata(local.join(ICONS)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Ok(meta) if meta.is_file() => rows(local, ICONS).ok_or_else(invalid_cache),
        _ => Err(invalid_cache()),
    }
}

fn normalized(raw: &Value) -> Option<SiteIcon> {
    raw.as_object()?;
    SiteIcon::deserialize(raw).ok()?.normalized()
}

pub(super) fn site_icons(root: &Path) -> impl Iterator<Item = SiteIcon> {
    load(root)
        .unwrap_or_default()
        .into_iter()
        .take(MAX)
        .filter_map(|row| normalized(&row))
}

impl FileVaultStore {
    /// Device-local view for the calling host. Run on a background thread.
    pub fn browser_site_icons(root: &Path, host: &str) -> BTreeMap<String, SiteIcon> {
        let Ok(local) = local_root(root) else {
            return BTreeMap::new();
        };
        #[cfg(windows)]
        let Ok(_guard) = cache_lock(&local).and_then(|file| {
            file.lock_shared().map_err(|_| invalid_cache())?;
            Ok(file)
        }) else {
            return BTreeMap::new();
        };
        site_icons(&local)
            .filter(|icon| icon.host_id == host)
            .map(|icon| (icon.origin.clone(), icon))
            .collect()
    }

    /// The caller's host and active page URL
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
        fs::create_dir_all(root).map_err(|_| invalid_cache())?;
        let local = local_root(root)?;
        update(&local, host, origin, icon)
    }
}

fn update(
    local: &Path,
    host: &str,
    origin: String,
    icon: Option<SiteIcon>,
) -> Result<Option<SiteIcon>, DomainError> {
    // Lock the stable file, not the inode replaced by the atomic rename.
    // Never use a possibly stale window cache for this read-modify-write.
    let guard = cache_lock(local)?;
    guard.lock().map_err(|_| invalid_cache())?;
    let mut icons = load(local)?;
    if icons.len() > MAX {
        return Err(invalid_cache());
    }
    let matches =
        |row: &Value| normalized(row).is_some_and(|i| i.host_id == host && i.origin == origin);
    let saved = if let Some(mut input) = icon {
        let index = icons.iter().rposition(matches);
        if let Some(old) = index.and_then(|i| normalized(&icons[i])) {
            if input.mode != "custom" && old.mode == "custom" {
                return Ok(Some(old));
            }
        } else if icons.len() >= MAX {
            return Err(DomainError::Validation("Website icon limit reached".into()));
        }
        input.host_id = host.to_owned();
        input.origin = origin;
        let next = input
            .normalized()
            .ok_or_else(|| DomainError::Validation("Website icon is empty".into()))?;
        if let Some(i) = index {
            if normalized(&icons[i]).as_ref() == Some(&next) {
                return Ok(Some(next));
            }
            for (key, value) in json!(&next).as_object().ok_or_else(invalid_cache)? {
                icons[i][key] = value.clone();
            }
        } else {
            icons.push(json!(&next));
        }
        Some(next)
    } else {
        let count = icons.len();
        icons.retain(|row| !matches(row));
        if icons.len() == count {
            return Ok(None);
        }
        None
    };
    let bytes = serde_json::to_vec(&icons).map_err(|_| invalid_cache())?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid_cache());
    }
    FileVaultStore::write_atomic(&local.join(ICONS), &bytes)?;
    Ok(saved)
}

#[cfg(test)]
mod tests;
