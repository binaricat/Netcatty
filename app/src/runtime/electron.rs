//! Interoperability probes. Only operate on disposable test profiles.
//! These routines must not become a second persisted copy of an Electron profile.
mod local;
use netcatty_domain::{models::VaultSnapshot, AppLockVerifier};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Error {
    Source,
}
type Result<T> = std::result::Result<T, Error>;

pub(crate) struct DesktopProfile {
    pub snapshot: VaultSnapshot,
    pub lock: Option<(AppLockVerifier, u64)>,
}

fn legacy_directory(base: &Path) -> Result<Option<PathBuf>> {
    let root = base.join("netcatty");
    let exists = root
        .join("Local Storage/leveldb/CURRENT")
        .try_exists()
        .map_err(|_| Error::Source)?;
    Ok(exists.then_some(root))
}

fn timeout(record: &Value) -> u64 {
    record["timeoutMinutes"]
        .as_u64()
        .filter(|m| matches!(m, 0 | 1 | 5 | 15 | 30 | 60))
        .unwrap_or(15)
}

fn checked(doc: Value, lock: Option<(AppLockVerifier, u64)>) -> Result<Option<DesktopProfile>> {
    if doc["payload"].as_object().is_none_or(|p| p.is_empty())
        && lock.is_none()
        && doc.as_object().is_some_and(|o| o.len() == 1)
    {
        return Ok(None);
    }
    let snapshot: VaultSnapshot = serde_json::from_value(doc).map_err(|_| Error::Source)?;
    let mut ids = std::collections::HashSet::new();
    for h in &snapshot.payload.hosts {
        if h.id.trim().is_empty() || !ids.insert(&h.id) {
            return Err(Error::Source);
        }
    }
    Ok(Some(DesktopProfile { snapshot, lock }))
}

#[cfg(test)]
mod tests;
