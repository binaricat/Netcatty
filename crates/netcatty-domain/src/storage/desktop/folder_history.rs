//! Electron retained paths but no directory identity or peer binding. These
//! records are display hints only, never input to the RDPDR grant store.
use super::*;
use crate::models::{Host, Identity};

impl FileVaultStore {
    pub fn desktop_folder_history(
        local: &Path,
        id: &str,
    ) -> Option<(Host, Vec<Identity>, Vec<Value>)> {
        if crate::profile_directory::profile_directory().as_deref() != Some(local) {
            return None;
        }
        #[cfg(target_os = "macos")]
        return history(&active(local)?.db, id);
        #[cfg(any(windows, target_os = "linux"))]
        {
            let root = first_run::electron_root()?;
            if !browser::unlocked(&root).ok()? {
                return None;
            }
            let db = Db::open(&root).ok()?;
            let rows = history(&db, id)?;
            browser::unlocked(&root).ok()?.then_some(rows)
        }
    }
}

fn history(db: &Db, id: &str) -> Option<(Host, Vec<Identity>, Vec<Value>)> {
    check_vault_apply(db.read(APPLY_IN_PROGRESS).ok()?).ok()?;
    let raw = db
        .read("netcatty_remote_desktop_shared_folders_v1")
        .ok()??;
    let mut folders: Value = serde_json::from_str(&raw).ok()?;
    let Value::Array(rows) = folders.as_object_mut()?.remove(id)? else {
        return None;
    };
    let hosts: Vec<Value> = serde_json::from_str(&db.read("netcatty_hosts_v1").ok()??).ok()?;
    let mut matching = hosts.into_iter().filter(|row| row["id"] == id);
    let mut row = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    crate::models::sync::legacy_rows::host(&mut row);
    let host: Host = serde_json::from_value(row).ok()?;
    let mut identities = Vec::new();
    for key in [
        host.identity_id.as_deref(),
        host.rdp_config
            .as_ref()
            .and_then(|c| c.identity_id.as_deref()),
    ]
    .into_iter()
    .flatten()
    .filter(|key| !key.is_empty())
    {
        if identities.iter().any(|i: &Identity| i.id == key) {
            continue;
        }
        let entries: Vec<Value> =
            serde_json::from_str(&db.read("netcatty_identities_v1").ok()??).ok()?;
        let mut matching = entries.into_iter().filter(|row| row["id"] == key);
        let mut row = matching.next()?;
        if matching.next().is_some() {
            return None;
        }
        row.as_object_mut()?.remove("password");
        identities.push(serde_json::from_value(row).ok()?);
    }
    Some((host, identities, rows))
}
