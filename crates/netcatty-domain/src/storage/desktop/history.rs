//! Only an initial attachment can schedule history. Existing sidecars (even
//! empty ones) are authoritative. Do not hold a vault lock while waiting.
use super::*;
use std::collections::HashSet;

const PENDING: &str = ".history-pending";

pub(super) fn pending(local: &Path) -> bool {
    local.join(PENDING).try_exists().unwrap_or(true)
}

impl FileVaultStore {
    pub fn desktop_history_pending(&self) -> bool {
        pending(&self.root_dir)
    }

    pub(super) fn defer_history(&self, root: &Path, doc: &Value) -> Result<(), DomainError> {
        if self.desktop_history_pending() {
            return Ok(());
        }
        let ids: Vec<_> = doc["payload"]["aiSessions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["id"].as_str())
            .collect();
        let lock = backup_codec::digest(browser::lock_record(root)?.to_string().as_bytes());
        Self::write_atomic(
            &self.root_dir.join(PENDING),
            &serde_json::to_vec(&(lock, ids)).map_err(|_| invalid())?,
        )
    }

    pub fn finish_desktop_history(&self) -> Result<bool, DomainError> {
        if !self.desktop_history_pending() {
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        let data = self.desktop.as_deref().ok_or_else(invalid)?;
        #[cfg(target_os = "macos")]
        let root = &data.root;
        #[cfg(any(target_os = "linux", windows))]
        let root = &first_run::electron_root().ok_or_else(invalid)?;
        deferred::wait(root)?;
        let path = self.root_dir.join(PENDING);
        let _guard = self.write_lock()?;
        if !self.desktop_history_pending() {
            return Ok(false);
        }
        let (lock, mut seen): ([u8; 32], HashSet<String>) =
            serde_json::from_slice(&fs::read(&path).map_err(|_| invalid())?)
                .map_err(|_| invalid())?;
        let authorized = || {
            Ok::<_, DomainError>(
                lock == backup_codec::digest(browser::lock_record(root)?.to_string().as_bytes()),
            )
        };
        if !authorized()? {
            return Err(invalid());
        }
        #[cfg(any(target_os = "linux", windows))]
        let data = &Desktop {
            db: Db::open(root)?,
            root: root.clone(),
        };
        check_vault_apply(data.db.read(APPLY_IN_PROGRESS)?)?;
        let mut doc = self.current_doc()?;
        let current = doc["payload"]["aiSessions"].take();
        let mut partial = false;
        deferred::read(data, &mut doc, &mut partial)?;
        if !authorized()? {
            return Err(invalid());
        }
        if let Value::Array(mut rows) = current {
            seen.extend(
                rows.iter()
                    .filter_map(|r| r["id"].as_str().map(str::to_owned)),
            );
            if !rows.is_empty() {
                if let Value::Array(old) = doc["payload"]["aiSessions"].take() {
                    rows.extend(old.into_iter().filter(|r| {
                        r["id"]
                            .as_str()
                            .is_some_and(|id| seen.insert(id.to_owned()))
                    }));
                }
            }
            doc["payload"]["aiSessions"] = rows.into();
        }
        let _: VaultSnapshot = serde_json::from_value(doc.clone()).map_err(|_| invalid())?;
        self.write_json(doc)?;
        if !partial {
            fs::remove_file(path).map_err(|_| invalid())?;
        }
        Ok(true)
    }
}
