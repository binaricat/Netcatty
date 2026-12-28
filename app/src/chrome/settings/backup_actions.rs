use super::*;
use crate::chrome::i18n::Messages;

impl SettingsWindowView {
    pub(crate) fn confirm_local_restore(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.state.pending_restore.take() else {
            return;
        };
        let path = selected.path.clone();
        let m = Messages::current(cx);
        let restored = match self.sync_runtime.try_lock() {
            Ok(_) if !self.state.sync_backups.contains(&selected) => Err(
                netcatty_domain::DomainError::Storage("Backup changed. Refresh and select it again.".into()),
            ),
            #[cfg(any(windows, target_os = "linux"))]
            Ok(sync)
                if path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("vault-backup-"))
                    && (!self.state.backup_encryption_available
                        || sync.unlocked_credentials().is_none()
                        || !self
                            .state
                            .sync_backups
                            .iter()
                            .any(|b| b.path == path && b.is_electron())) =>
            {
                Err(netcatty_domain::DomainError::Storage(
                    "Unlock the destination vault and system keyring, then refresh and retry."
                        .into(),
                ))
            }
            Ok(_sync) => match self.vault_runtime.as_mut() {
                Some(vault) => vault
                    .restore_selected_backup(&path, Some(selected.file_digest))
                    .map(|()| PathBuf::from(vault.root_dir())),
                None => Err(netcatty_domain::DomainError::Storage(
                    "Vault storage is unavailable.".into(),
                )),
            },
            Err(_) => Err(netcatty_domain::DomainError::Storage(
                "Sync is running. Try the restore again when it finishes.".into(),
            )),
        };
        match restored {
            Ok(root) => {
                #[cfg(all(target_os = "linux", feature = "ui-tests", not(test)))]
                if root == std::path::Path::new("/home/lab/data/netcatty-gpui")
                    && std::env::current_dir().is_ok_and(|dir| dir == std::path::Path::new("/home/lab"))
                    && std::env::var("NC_LAB_EXIT_AFTER_RESTORE").as_deref() == Ok("1")
                {
                    std::process::exit(73);
                }
                self.state.sync_last_status = "Restored the selected local backup.".into();
                self.reload_local_backups();
                cx.set_global(sync_overview::VaultBackupsChanged);
                cx.set_global(sync_overview::VaultSyncApplied(root));
                crate::chrome::overlays::toast_success(
                    m.text("cloudSync.localBackups.restoreSuccess"),
                    None,
                );
            }
            Err(error) => {
                use netcatty_domain::DomainError;
                let message = match error {
                    DomainError::IncompleteBackup => {
                        self.backup_controls.incomplete.insert(selected.file_digest);
                        m.text("cloudSync.localBackups.incomplete").to_owned()
                    }
                    DomainError::InterruptedVaultApply => m.text("cloudSync.localBackups.interrupted").to_owned(),
                    DomainError::Crypto(_) | DomainError::DecryptionFailed => {
                        m.text("cloudSync.localBackups.decryptFailed").to_owned()
                    }
                    _ if selected.is_electron() => m.text("cloudSync.localBackups.unavailable").to_owned(),
                    _ => error.to_string(),
                };
                crate::chrome::overlays::toast_error(
                    message,
                    Some(m.text("cloudSync.localBackups.restoreFailedTitle").into()),
                );
            }
        }
        cx.notify();
    }

    pub(crate) fn clear_local_backups(&mut self, cx: &mut Context<Self>) {
        let m = Messages::current(cx);
        let cleared = self
            .vault_runtime
            .as_ref()
            .map(|vault| vault.clear_local_backups());
        match cleared {
            Some(Ok(_)) => {
                self.state.pending_clear_backups = false;
                self.state
                    .sync_backups
                    .retain(|backup| backup.is_electron());
                crate::chrome::overlays::toast_success(
                    m.text("cloudSync.localBackups.clearSuccess"),
                    None,
                );
            }
            error => {
                // Keep the confirmation open so the user can cancel or retry.
                let message = match error {
                    Some(Err(netcatty_domain::DomainError::SyncBlocked(_))) => {
                        "cloudSync.localBackups.clearBusy"
                    }
                    _ => "cloudSync.localBackups.clearFailed",
                };
                crate::chrome::overlays::toast_error(
                    m.text(message),
                    Some(m.text("sync.toast.errorTitle").into()),
                );
            }
        }
        self.reload_local_backups();
        cx.set_global(sync_overview::VaultBackupsChanged);
        cx.notify();
    }

    pub(crate) fn open_local_backup_folder(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        let dir = vault.local_backups_dir();
        if let Err(error) = std::fs::create_dir_all(&dir) {
            crate::chrome::overlays::toast_error(
                error.to_string(),
                Some(Messages::current(cx).text("sync.toast.errorTitle").into()),
            );
            return;
        }
        cx.reveal_path(&dir);
    }
}
