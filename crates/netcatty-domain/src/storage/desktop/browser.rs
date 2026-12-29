//! Browser bookmarks are a separate Electron JSON collection, not a
//! localStorage key. Never put the host-local site cache in the sync payload.
use super::*;
use crate::browser_bookmarks::{
    icons::{color, valid_image, SiteIcon},
    limited, new_browser_bookmark,
};
use crate::BrowserBookmarkIconMode;
use std::{collections::HashSet, io::Read};

const ICONS: &str = "host-browser-site-icons.json";
const BOOKMARKS: &str = "host-browser-bookmarks.json";

const LIMIT: u64 = 96 << 20; // 1,000 base64 icons of at most 64 KiB plus metadata

#[cfg(target_os = "linux")]
mod linux_source;
#[cfg(windows)]
mod windows_source;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod recovery;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use recovery::BookmarkRecovery;

fn rows(root: &Path, name: &str) -> Option<Vec<Value>> {
    serde_json::from_slice(&source_bytes(root, name)?).ok()
}

fn source_bytes(root: &Path, name: &str) -> Option<Vec<u8>> {
    let file = indexed_db::open(&root.join(name)).ok()?;
    if file.metadata().ok()?.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    Some(bytes)
}

pub(super) fn load_installed(root: &Path, view: &mut Value) {
    let Some(bytes) = source_bytes(root, BOOKMARKS) else { return };
    let Ok(raw) = serde_json::from_slice::<Vec<Value>>(&bytes) else { return };
    if raw.len() > 1000 { return; }
    let rows = parse_bookmarks(&raw);
    // A lossy projection can be displayed, but must never replace its source.
    if stable_ids(&raw, &rows) {
        view["bookmarkRevision"] = format!("{:x}", Sha256::digest(bytes)).into();
    }
    view["browserBookmarks"] = json!(rows);
}

fn stable_ids(raw: &[Value], rows: &[crate::BrowserBookmark]) -> bool {
    raw.len() == rows.len() && rows.iter().zip(raw).all(|(b, r)| r["id"] == b.id)
}

pub(super) fn commit(
    root: &Path, current: &Value, next: &mut Value, rows: Value,
    save_rest: impl FnOnce() -> Result<(), DomainError>,
) -> Result<(), DomainError> {
    let before = &current["browserBookmarks"];
    // An omitted optional sync collection is not an explicit clear.
    if rows.is_null() || rows == *before {
        for key in ["browserBookmarks", "bookmarkRevision"] {
            if let Some(value) = current.get(key) { next[key] = value.clone(); }
        }
        return save_rest();
    }
    let path = root.join(BOOKMARKS);
    let mut encoded = rows.clone();
    let original = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && before.is_null() => None,
        Ok(_) => {
            let bytes = source_bytes(root, BOOKMARKS).ok_or_else(invalid)?;
            if current["bookmarkRevision"] != format!("{:x}", Sha256::digest(&bytes)) {
                return Err(invalid());
            }
            let raw = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
            records::preserve(&raw, before, "browserBookmarks", &mut encoded)?;
            Some(bytes)
        }
        _ => return Err(invalid()),
    };
    let items = encoded.as_array().ok_or_else(invalid)?;
    if items.len() > 1000 || !stable_ids(items, &parse_bookmarks(items)) {
        return Err(invalid());
    }
    let bytes = serde_json::to_vec(&encoded).map_err(|_| invalid())?;
    if bytes.len() as u64 > LIMIT { return Err(invalid()); }
    FileVaultStore::write_atomic(&path, &bytes)?;
    if let Err(error) = save_rest() {
        match original {
            Some(old) => FileVaultStore::write_atomic(&path, &old)?,
            None => fs::remove_file(path).map_err(|_| invalid())?,
        }
        return Err(error);
    }
    next["browserBookmarks"] = rows;
    next["bookmarkRevision"] = format!("{:x}", Sha256::digest(bytes)).into();
    Ok(())
}

fn parse_bookmarks(records: &[Value]) -> Vec<crate::BrowserBookmark> {
    let mut seen = HashSet::new();
    records
        .iter()
        .filter_map(|raw| {
            let now = chrono::Utc::now().timestamp_millis();
            let mut row = new_browser_bookmark(
                raw["hostId"].as_str().unwrap_or_default(),
                raw["scope"] == "all-hosts",
                raw["title"].as_str().unwrap_or_default(),
                raw["url"].as_str()?,
                now,
            )
            .ok()?;
            if let Some(id) = raw["id"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && s.encode_utf16().count() <= 128)
            {
                row.id = id.to_string();
            }
            if !seen.insert(row.id.clone()) {
                return None;
            }
            if let Some(glyph) = raw["icon"].as_str().filter(|s| !s.is_empty()) {
                row.icon = limited(glyph.trim(), 4);
                if row.icon.is_empty() {
                    row.icon = "◇".into();
                }
            }
            if raw["iconMode"] == "custom" {
                row.icon_mode = Some(BrowserBookmarkIconMode::Custom);
            }
            row.icon_data_url = raw["iconDataUrl"]
                .as_str()
                .filter(|s| valid_image(s))
                .map(String::from);
            row.color = color(raw["color"].as_str().unwrap_or_default()).into();
            row.order = raw["order"].as_i64().unwrap_or_default();
            row.created_at = raw["createdAt"].as_i64().filter(|t| *t > 0).unwrap_or(now);
            row.updated_at = raw["updatedAt"].as_i64().filter(|t| *t > 0).unwrap_or(now);
            Some(row)
        })
        .collect()
}

mod site_cache;

// Unknown lock states must not be treated as an unlocked source.
#[cfg(any(target_os = "linux", windows))]
pub(super) fn unlocked(root: &Path) -> Result<bool, DomainError> {
    Ok(lock_record(root)?["enabled"] == false)
}

pub(super) fn lock_record(root: &Path) -> Result<Value, DomainError> {
    let path = root.join("app-lock-settings.json");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"enabled":false})),
        Err(_) => return Err(invalid()),
        Ok(_) => (),
    }
    read_lock_record(&path)
}

fn read_lock_record(path: &Path) -> Result<Value, DomainError> {
    let file = indexed_db::open(path).map_err(|_| invalid())?;
    let mut buf = Vec::new();
    file.take(8192)
        .read_to_end(&mut buf)
        .map_err(|_| invalid())?;
    if buf.len() >= 8192 {
        return Err(invalid());
    }
    serde_json::from_slice(&buf).map_err(|_| invalid())
}
