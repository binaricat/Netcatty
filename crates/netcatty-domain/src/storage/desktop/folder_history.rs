//! Electron retained paths but no directory identity or peer binding. These
//! records are display hints only, never input to the RDPDR grant store.
use super::*;
use crate::models::Host;

impl FileVaultStore {
    pub fn desktop_folder_history(local: &Path, id: &str) -> Option<(Host, Vec<Value>)> {
        if crate::profile_directory::profile_directory().as_deref() != Some(local) {
            return None;
        }
        #[cfg(target_os = "macos")]
        return history(&active(local)?.db, id);
        #[cfg(any(windows, target_os = "linux"))]
        {
            let root = first_run::electron_root()?;
            if root != dirs::config_dir()?.join(ELECTRON_NAME) || !browser::unlocked(&root).ok()? {
                return None;
            }
            let db = Db::open(&root).ok()?;
            let rows = history(&db, id)?;
            browser::unlocked(&root).ok()?.then_some(rows)
        }
    }
}

fn history(db: &Db, id: &str) -> Option<(Host, Vec<Value>)> {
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
    let host = serde_json::from_value(matching.next()?).ok()?;
    matching.next().is_none().then_some((host, rows))
}
