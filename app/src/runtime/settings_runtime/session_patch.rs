//! Active-tab writes use only a full snapshot built by this window. Loading a
//! previous session from disk never establishes a base for an active-tab patch.
use super::*;
use crate::runtime::workspace_runtime::RestoredWorkspace;
use serde_json::value::{RawValue, to_raw_value};
use std::time::SystemTime;

type Snapshot = SessionRestoreSnapshot<RestoredWorkspace>;

// Serialize the expensive fields once, from the live snapshot only. No
// byte offsets or user-controlled JSON fragments are used for later writes.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    #[serde(skip_serializing_if = "Option::is_none")]
    workspaces: Option<Box<RawValue>>,
    saved_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_tab_id: Option<String>,
    tabs: Box<RawValue>,
}

pub(super) struct Published {
    snapshot: Payload,
    ids: Vec<String>,
    stamp: (SystemTime, u64),
}

fn encode_error(error: serde_json::Error) -> DomainError {
    DomainError::Storage(format!("serialize session restore: {error}"))
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((meta.modified().ok()?, meta.len()))
}

fn publish(path: &Path, snapshot: &Payload) -> Result<(), DomainError> {
    let bytes = serde_json::to_vec_pretty(snapshot)
        .map_err(|e| DomainError::Storage(format!("serialize session restore: {e}")))?;
    write_atomic(path, &bytes)
}

impl SettingsRuntime {
    // Called while holding the settings lock. Preserve the timestamp when a
    // shell invalidates and then reports the same cwd before the debounce.
    pub(super) fn publish_session_base(&self, mut snapshot: Snapshot) -> Result<(), DomainError> {
        if netcatty_domain::FileVaultStore::desktop_profile_attached(&self.root_dir) {
            // File stamps cannot validate a Chromium record. Active-tab changes
            // therefore rebuild from live panes rather than patching a stale base.
            self.session_base.lock().take();
            if snapshot.tabs.is_empty() {
                return self.clear_session_restore();
            }
            // Compare the same allowlisted projection on both sides. A quit
            // alone must not normalize the original record or drop fields
            // that are deliberately excluded from native launches.
            let next = desktop_session::encode(&snapshot);
            if let Some(mut current) =
                netcatty_domain::FileVaultStore::desktop_session_restore(&self.root_dir)?
                    .and_then(|raw| desktop_session::convert(&raw))
            {
                current.saved_at_ms = snapshot.saved_at_ms;
                if desktop_session::encode(&current) == next {
                    return Ok(());
                }
            }
            return netcatty_domain::FileVaultStore::save_desktop_session_restore(
                &self.root_dir,
                Some(next),
            );
        }
        let path = self.root_dir.join(SESSION_RESTORE_FILE_NAME);
        let unchanged = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok())
            .filter(|old| {
                old.active_tab_id == snapshot.active_tab_id
                    && old.tabs == snapshot.tabs
                    && old.workspaces == snapshot.workspaces
            });
        let changed = unchanged.is_none();
        if let Some(old) = unchanged {
            snapshot.saved_at_ms = old.saved_at_ms;
        }
        let payload = Payload {
            workspaces: (!snapshot.workspaces.is_empty())
                .then(|| to_raw_value(&snapshot.workspaces))
                .transpose()
                .map_err(encode_error)?,
            saved_at_ms: snapshot.saved_at_ms,
            active_tab_id: snapshot.active_tab_id,
            tabs: to_raw_value(&snapshot.tabs).map_err(encode_error)?,
        };
        if changed {
            publish(&path, &payload)?;
        }
        *self.session_base.lock() = stamp(&path).map(|stamp| {
            Box::new(Published {
                snapshot: payload,
                ids: snapshot.tabs.into_iter().map(|tab| tab.tab_id).collect(),
                stamp,
            })
        });
        Ok(())
    }

    /// False requests a full rebuild from live panes, never a disk-based patch.
    pub(crate) fn patch_active_tab<'a>(
        &self,
        id: &str,
        visible: impl Iterator<Item = &'a str>,
    ) -> Result<bool, DomainError> {
        let _lock = self.lock_settings()?;
        if netcatty_domain::FileVaultStore::desktop_profile_attached(&self.root_dir) {
            return Ok(false);
        }
        let Some(mut base) = self.session_base.lock().take() else {
            return Ok(false);
        };
        let path = self.root_dir.join(SESSION_RESTORE_FILE_NAME);
        let snapshot = &mut base.snapshot;
        if stamp(&path) != Some(base.stamp)
            || !visible.eq(base.ids.iter().map(String::as_str))
            || (!matches!(id, crate::model::VAULT_TAB_ID | crate::model::SFTP_TAB_ID)
                && !base.ids.iter().any(|tab| tab == id))
        {
            return Ok(false);
        }
        if snapshot.active_tab_id.as_deref() != Some(id) {
            if !Self::open_in_dir(self.root_dir.clone())?.restore_previous_session() {
                self.clear_session_restore()?;
                return Ok(true);
            }
            snapshot.active_tab_id = Some(id.into());
            snapshot.saved_at_ms = Utc::now().timestamp_millis();
            publish(&path, snapshot)?;
            let Some(updated) = stamp(&path) else {
                return Ok(true);
            };
            base.stamp = updated;
        }
        *self.session_base.lock() = Some(base);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires disposable Electron with mock keychain"]
    fn desktop_session_unchanged_quit_keeps_the_original_record() {
        use crate::runtime::vault_runtime::desktop_tests::{open, run};
        use netcatty_domain::FileVaultStore;
        let profile = tempfile::tempdir().unwrap();
        let local = tempfile::tempdir().unwrap();
        fs::write(profile.path().join("fixture-only"), "Netcatty").unwrap();
        run(profile.path(), "seed-session-local", 0);
        let _vault = open(profile.path(), local.path());
        let runtime = SettingsRuntime::open_in_dir(local.path().into()).unwrap();
        let read = || {
            FileVaultStore::desktop_session_restore(local.path())
                .unwrap()
                .unwrap()
        };
        let original = read();
        let mut snapshot = runtime.load_session_restore().unwrap();
        assert_eq!(snapshot.workspaces["grid"].root.collect_session_ids(), ["a", "b"]);
        snapshot.saved_at_ms += 1;
        runtime.publish_session_base(snapshot).unwrap();
        assert_eq!(read(), original);
        let mut changed = runtime.load_session_restore().unwrap();
        changed.active_tab_id = Some("empty".into());
        runtime.publish_session_base(changed).unwrap();
        assert_eq!(
            runtime
                .load_session_restore()
                .unwrap()
                .active_tab_id
                .as_deref(),
            Some("empty")
        );
        assert!(!read().contains("localShellArgs"));
    }

    #[test]
    fn active_patch_keeps_launch_data_and_never_recreates_a_disabled_session() {
        let root = tempfile::tempdir().unwrap();
        let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        let runtime = open();
        let id = "work-一";
        let tab = WorkTabItem {
            id: id.into(),
            title: "server \"A\"".into(),
            kind: WorkTabKind::Ssh,
            distro: None,
            host_id: Some("host".into()),
            address: Some("test.example".into()),
            status: crate::model::SessionStatus::Disconnected,
        };
        runtime.save_session_restore(Some("vault"), &[tab]).unwrap();
        let mut snapshot = open().load_session_restore().unwrap();
        let layout = RestoredWorkspace::from_single_tab(&snapshot.tabs[0]);
        snapshot.workspaces.insert(id.into(), layout);
        runtime.publish_session_base(snapshot.clone()).unwrap();
        assert!(runtime.patch_active_tab(id, [id].into_iter()).unwrap());
        let patched = open().load_session_restore().unwrap();
        assert_eq!(patched.active_tab_id.as_deref(), Some(id));
        assert_eq!(patched.tabs, snapshot.tabs);
        assert_eq!(patched.workspaces, snapshot.workspaces);
        open()
            .update_settings(|s| {
                s.extras.insert(
                    "systemPrefs".into(),
                    serde_json::json!({"restorePreviousSession":false}),
                );
            })
            .unwrap();
        assert!(!runtime.patch_active_tab("vault", [id].into_iter()).unwrap());
        assert!(!root.path().join(SESSION_RESTORE_FILE_NAME).exists());
    }

    #[test]
    fn only_a_live_full_save_can_supply_an_active_tab_patch() {
        let root = tempfile::tempdir().unwrap();
        let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        let runtime = open();
        runtime.save_session_restore(Some("vault"), &[]).unwrap();
        let cold = open();
        cold.load_session_restore().unwrap();
        assert!(!cold.patch_active_tab("sftp", std::iter::empty()).unwrap());
        assert!(
            !runtime
                .patch_active_tab("sftp", ["new-tab"].into_iter())
                .unwrap()
        );
        assert_eq!(
            cold.load_session_restore()
                .unwrap()
                .active_tab_id
                .as_deref(),
            Some("vault")
        );
        runtime.save_session_restore(Some("vault"), &[]).unwrap();
        assert!(
            runtime
                .patch_active_tab("sftp", std::iter::empty())
                .unwrap()
        );
        let saved = cold.load_session_restore().unwrap();
        assert_eq!(saved.active_tab_id.as_deref(), Some("sftp"));
        assert!(
            runtime
                .patch_active_tab("sftp", std::iter::empty())
                .unwrap()
        );
        assert_eq!(cold.load_session_restore().unwrap(), saved);
        let path = root.path().join(SESSION_RESTORE_FILE_NAME);
        fs::write(&path, "external change").unwrap();
        assert!(
            !runtime
                .patch_active_tab("vault", std::iter::empty())
                .unwrap()
        );
        assert_eq!(fs::read_to_string(path).unwrap(), "external change");
    }
}
