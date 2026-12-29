use super::*;

impl VaultRuntime {
    /// Import hosts/keys/groups from any of the 7 supported formats and persist atomically.
    pub fn import_from_str(
        &mut self,
        format: ImportFormat,
        input: &str,
    ) -> Result<VaultImportResult, DomainError> {
        self.import_texts(format, &[input], None)
    }

    pub fn import_texts(&mut self, format:ImportFormat, sources:&[&str], group:Option<&str>)->Result<VaultImportResult, DomainError> {
        self.import_texts_with(format, sources, group, None)
    }

    /// Import text, optionally using a MobaXterm master password.
    /// Whitespace in `master_password` is significant. An empty string means
    /// the user left the field blank.
    pub fn import_texts_with(
        &mut self,
        format: ImportFormat,
        sources: &[&str],
        group: Option<&str>,
        master_password: Option<&str>,
    ) -> Result<VaultImportResult, DomainError> {
        let named: Vec<(&str, Option<&str>)> =
            sources.iter().map(|source| (*source, None)).collect();
        self.import_sources(format, &named, group, master_password)
    }

    /// Import named sources. Electron's import worker prefixes every issue with the file it
    /// came from (`${file.name}: ${message}`), so the file name travels with each source.
    pub fn import_named_texts_with(
        &mut self,
        format: ImportFormat,
        sources: &[(String, String)],
        group: Option<&str>,
        master_password: Option<&str>,
    ) -> Result<VaultImportResult, DomainError> {
        let named: Vec<(&str, Option<&str>)> = sources
            .iter()
            .map(|(name, text)| (text.as_str(), Some(name.as_str())))
            .collect();
        self.import_sources(format, &named, group, master_password)
    }

    pub(super) fn import_sources(
        &mut self,
        format: ImportFormat,
        sources: &[(&str, Option<&str>)],
        group: Option<&str>,
        master_password: Option<&str>,
    ) -> Result<VaultImportResult, DomainError> {
        let master_password = master_password.filter(|password| !password.is_empty());
        let mut seen = self.store.load_snapshot()?.payload.hosts;
        let mut result = VaultImportResult::default();
        for &(source, name) in sources {
            let parsed = parse_single_import_source(&seen, format, name, source, master_password)?;
            if format == ImportFormat::Csv {
                seen.extend(parsed.hosts.iter().cloned());
            }
            accumulate_parsed(&mut result, parsed);
        }
        let result = finalize_parsed_import(result, format, group);
        self.commit_import_result(format, result).map_err(|e| match e {
            ImportCommitError::Failed(error) => error,
            ImportCommitError::RollbackFailed(error) => DomainError::SecretStore(
                format!("{error}; restoring previous credentials failed"),
            ),
        })
    }

    pub(crate) fn commit_import_result(
        &mut self,
        format: ImportFormat,
        mut result: VaultImportResult,
    ) -> Result<VaultImportResult, ImportCommitError> {
        let _guard=self.host_credential_lock()?;
        let latest=self.store.load_snapshot()?;
        let applied = netcatty_domain::importers::apply_vault_host_import_as(
            format,
            &latest.payload.hosts,
            &latest.payload.custom_groups,
            &result,
            true,
        );
        managed_ssh::check_import_ids(&latest.payload, &applied.added_hosts)?;
        result.hosts = applied.added_hosts;
        result.csv_passphrases = applied.csv_passphrases;
        let mut incoming=SyncPayload::default();
        incoming.hosts=result.hosts.iter().cloned().map(sanitize_host).collect();
        let mut changes=Vec::new();
        let before=self.snapshot.payload.clone();
        let saved=self.stage_host_payload_secrets(&mut incoming,&mut changes).and_then(|()| {
            for group in &result.groups {
                if !group.is_empty() && !self.snapshot.payload.custom_groups.contains(group) {
                    self.snapshot.payload.custom_groups.push(group.clone());
                }
            }
            self.remember_csv_passphrases(&result.csv_passphrases, &mut changes, &mut result.warnings)?;
            self.snapshot.payload.hosts.extend(incoming.hosts);
            self.snapshot.payload.keys.extend(result.keys.iter().cloned());
            self.snapshot.payload.synced_at = Utc::now().timestamp_millis();
            self.save()
        });
        if let Err(error) = saved {
            self.snapshot.payload = before;
            let mut restored = true;
            for (key, old) in changes.iter().rev() {
                restored &= self.set_optional_host_secret(key, old.as_deref()).is_ok();
            }
            return Err(if restored {
                ImportCommitError::Failed(error)
            } else {
                ImportCommitError::RollbackFailed(error)
            });
        }
        Ok(result)
    }

    /// Agent-facing host import for the `vault_hosts_import` Catty tool
    /// (`infrastructure/ai/vaultAgentBridgeClient.ts` `host.import`).
    ///
    /// `dry_run` parses and reports without touching the vault; otherwise the parsed
    /// hosts are merged with `skip_duplicates` and persisted atomically.
    pub fn agent_import_hosts(
        &mut self,
        format: ImportFormat,
        text: &str,
        skip_duplicates: bool,
        dry_run: bool,
    ) -> Result<AgentHostImport, DomainError> {
        let known = self.store.load_snapshot()?.payload.hosts;
        let mut result = match format {
            ImportFormat::Csv => netcatty_domain::importers::import_csv_with_existing(text, &known)?,
            _ => {
                let importer: Box<dyn VaultImporter> = match format {
                    ImportFormat::OpenSshConfig => Box::new(OpenSshConfigImporter::default()),
                    ImportFormat::PuttyReg => Box::new(PuttyRegImporter),
                    ImportFormat::MobaxtermIni => Box::new(MobaXtermImporter),
                    ImportFormat::SecureCrt => Box::new(SecureCrtImporter),
                    ImportFormat::FinalShell => Box::new(FinalShellImporter),
                    ImportFormat::RdpFile => Box::new(RdpFileImporter),
                    ImportFormat::NetcattyJson => Box::new(NetcattyJsonImporter),
                    ImportFormat::Csv => unreachable!("csv is parsed above"),
                };
                importer.import_str(text)?
            }
        };
        if dry_run {
            return Ok(AgentHostImport {
                added_count: 0,
                skipped_existing_count: 0,
                added_hosts: Vec::new(),
                parsed: result,
            });
        }

        let _guard = self.host_credential_lock()?;
        let latest = self.store.load_snapshot()?;
        let applied = netcatty_domain::importers::apply_vault_host_import_as(
            format,
            &latest.payload.hosts,
            &latest.payload.custom_groups,
            &result,
            skip_duplicates,
        );
        managed_ssh::check_import_ids(&latest.payload, &applied.added_hosts)?;
        let added_count = applied.added_count;
        let skipped_existing_count = applied.skipped_existing_count;
        let added_hosts = applied.added_hosts.clone();
        result.csv_passphrases = applied.csv_passphrases;

        let mut incoming = SyncPayload::default();
        incoming.hosts = added_hosts.iter().cloned().map(sanitize_host).collect();
        let mut changes = Vec::new();
        let before = self.snapshot.payload.clone();
        let saved = self
            .stage_host_payload_secrets(&mut incoming, &mut changes)
            .and_then(|()| {
                for group in &result.groups {
                    if !group.is_empty() && !self.snapshot.payload.custom_groups.contains(group) {
                        self.snapshot.payload.custom_groups.push(group.clone());
                    }
                }
                self.remember_csv_passphrases(&result.csv_passphrases, &mut changes, &mut result.warnings)?;
                self.snapshot.payload.hosts.extend(incoming.hosts);
                self.snapshot.payload.keys.extend(result.keys.iter().cloned());
                self.snapshot.payload.synced_at = Utc::now().timestamp_millis();
                self.save()
            });
        if let Err(error) = saved {
            self.snapshot.payload = before;
            for (key, old) in changes.iter().rev() {
                let _ = self.set_optional_host_secret(key, old.as_deref());
            }
            return Err(error);
        }
        Ok(AgentHostImport {
            added_count,
            skipped_existing_count,
            added_hosts,
            parsed: result,
        })
    }

    /// Read each selection by path, even if multiple files have the same name.
    /// Match Electron readTextFile's BOM detection and nonfatal TextDecoder.
    pub(crate) fn read_note_files(
        paths: &[PathBuf],
    ) -> Result<Vec<netcatty_domain::models::MarkdownImportPayload>, DomainError> {
        use netcatty_domain::models::{MarkdownImportPayload, is_supported_note_import_file};
        let mut payloads = Vec::new();
        for path in paths {
            let Some(name) = path.file_name() else { continue };
            let file_name = name.to_string_lossy();
            if !is_supported_note_import_file(&file_name) {
                continue;
            }
            let bytes = fs::read(path).map_err(|e| DomainError::Import(e.to_string()))?;
            let (encoding, offset) = encoding_rs::Encoding::for_bom(&bytes)
                .unwrap_or((encoding_rs::UTF_8, 0));
            let (content, _) = encoding.decode_with_bom_removal(&bytes[offset..]);
            payloads.push(MarkdownImportPayload {
                file_name: file_name.into_owned(),
                content: content.into_owned(),
                title: None,
            });
        }
        Ok(payloads)
    }

    /// Desktop and Catty imports commit one batch against the latest vault snapshot.
    pub(crate) fn import_note_payloads(
        &mut self,
        payloads: &[netcatty_domain::models::MarkdownImportPayload],
        target_group: Option<&str>,
    ) -> Result<(&[Note], usize), DomainError> {
        let now = Utc::now().timestamp_millis();
        let (next_notes, imported) = netcatty_domain::models::import_markdown_payloads_to_vault_notes(
            payloads,
            &self.snapshot.payload.notes,
            target_group,
            now,
        );
        if imported > 0 {
            let payload = &mut self.snapshot.payload;
            let notes = std::mem::replace(&mut payload.notes, next_notes);
            let synced_at = std::mem::replace(&mut payload.synced_at, now);
            if let Err(error) = self.save() {
                self.snapshot.payload.notes = notes;
                self.snapshot.payload.synced_at = synced_at;
                return Err(error);
            }
        }
        Ok((&self.snapshot.payload.notes, imported))
    }

    /// Export all vault hosts to Netcatty JSON, OpenSSH config, or CSV.
    pub fn export_hosts(&self, format: ExportFormat) -> Result<String, DomainError> {
        Ok(self.export_hosts_with_stats(format)?.text)
    }

    pub(crate) fn export_hosts_with_stats(
        &self,
        format: ExportFormat,
    ) -> Result<netcatty_domain::importers::HostExport, DomainError> {
        use netcatty_domain::importers::{export_csv_with_stats, export_vault_ssh_config, HostExport};
        match format {
            ExportFormat::NetcattyJson => Ok(HostExport {
                text: netcatty_domain::importers::export_vault_json(&self.portable_payload()?)?,
                exported: self.snapshot.payload.hosts.len(),
                ..Default::default()
            }),
            ExportFormat::OpenSshConfig => export_vault_ssh_config(&self.snapshot.payload),
            ExportFormat::Csv => {
                let payload = self.payload_for_export(true)?;
                let (phrases, unreadable) = self.csv_export_passphrases(&payload);
                let mut report = export_csv_with_stats(&payload.hosts, &payload.group_configs,
                    &payload.keys, &payload.proxy_profiles, &payload.identities, &phrases);
                report.unreadable_passphrases = unreadable;
                Ok(report)
            }
        }
    }

    /// Import an official Netcatty backup file (plaintext JSON or encrypted `SyncedFile`).
    pub fn import_official_backup(
        &mut self,
        raw_json: &str,
        master_password: Option<&str>,
    ) -> Result<usize, DomainError> {
        let imported = import_official_netcatty_backup(raw_json, master_password)?;
        let host_count = imported.hosts.len();
        self.replace_payload(imported)?;
        Ok(host_count)
    }

    pub fn create_local_backup(&self, label: &str) -> Result<Option<PathBuf>, DomainError> {
        self.create_backup_with_versions(label, None)
    }

    fn create_backup_with_versions(
        &self, label: &str, change: Option<(&str, &str)>,
    ) -> Result<Option<PathBuf>, DomainError> {
        let _host_lock = self.store.shares_desktop().then(|| self.host_credential_lock()).transpose()?;
        let key = self.local_backup_key()?;
        let versions = netcatty_domain::models::BackupVersions {
            sync_data_version: crate::runtime::sync_runtime::SyncRuntime::persisted_local_version(
                &self.root_dir().join("checkpoints"),
            ),
            source_app_version: change.map(|(from, _)| from.to_owned()),
            target_app_version: change.map(|(_, to)| to.to_owned()),
        };
        self.store.create_backup_with_settings(label, self.local_backup_retention(), &key, versions,
            |payload| self.collect_backup_settings(payload, false))
    }

    fn collect_backup_settings(&self, payload: &mut SyncPayload, before_restore: bool) -> Result<(), DomainError> {
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(self.root_dir().into())?
            .export_preferences(payload, before_restore)
    }

    fn backup_key_unavailable(_: DomainError) -> DomainError {
        DomainError::Storage(
            "Secure storage is unavailable on this platform; vault backups cannot be created or read safely.".into(),
        )
    }

    fn existing_backup_key(&self) -> Result<Option<netcatty_domain::storage::BackupKey>, DomainError> {
        self.secrets.get_secret(LOCAL_BACKUP_KEY_SECRET).map_err(Self::backup_key_unavailable)?
            .map(|encoded| netcatty_domain::storage::decode_backup_key(&encoded)
                .ok_or_else(|| DomainError::Storage("The local backup key is damaged.".into())))
            .transpose()
    }

    pub(super) fn local_backup_key(&self) -> Result<netcatty_domain::storage::BackupKey, DomainError> {
        if let Some(key) = self.existing_backup_key()? {
            return Ok(key);
        }
        self.store.check_backup_key(None)?;
        let key = netcatty_domain::storage::generate_backup_key();
        self.secrets
            .set_secret(LOCAL_BACKUP_KEY_SECRET, &netcatty_domain::storage::encode_backup_key(&key))
            .map_err(Self::backup_key_unavailable)?;
        Ok(key)
    }

    pub fn local_backup_encryption_available(&self) -> bool {
        // Previewing history is read-only. An absent key can be valid for a legacy
        // plaintext backup. Only an explicit write/restore may provision a key.
        self.existing_backup_key().is_ok()
    }

    pub fn list_local_backups(&self) -> Result<Vec<VaultBackupInfo>, DomainError> {
        self.store.list_backups()
    }

    pub fn local_backups_dir(&self) -> PathBuf {
        self.store.backups_dir()
    }

    pub fn clear_local_backups(&self) -> Result<usize, DomainError> {
        self.store.clear_backups()
    }

    pub fn local_backup_retention(&self) -> usize {
        let saved = if self.store.shares_desktop() {
            self.store.desktop_backup_retention().ok().flatten()
        } else {
            fs::read_to_string(self.root_dir().join(LOCAL_BACKUP_RETENTION_FILE)).ok()
                .and_then(|raw| raw.trim().parse::<usize>().ok())
        };
        saved.unwrap_or(DEFAULT_LOCAL_BACKUP_RETENTION)
            .clamp(MIN_LOCAL_BACKUP_RETENTION, MAX_LOCAL_BACKUP_RETENTION)
    }

    pub fn set_local_backup_retention(&self, count: usize) -> Result<usize, DomainError> {
        let count = count.clamp(MIN_LOCAL_BACKUP_RETENTION, MAX_LOCAL_BACKUP_RETENTION);
        if self.store.list_backups()?.len() > count {
            self.store.check_backup_key(self.existing_backup_key()?.as_ref())?;
        }
        if self.store.shares_desktop() {
            self.store.set_desktop_backup_retention(count)?;
        } else {
            let path = self.root_dir().join(LOCAL_BACKUP_RETENTION_FILE);
            fs::write(&path, count.to_string())
                .map_err(|err| DomainError::Storage(format!("save backup retention: {err}")))?;
        }
        self.store.prune_backups(count)?;
        Ok(count)
    }

    /// Replace the vault with a backup. The backup is read and validated before the
    /// protective copy of the current vault is written, so a bad file changes nothing.
    pub fn restore_local_backup(&mut self, path: &Path) -> Result<(), DomainError> {
        self.restore_selected_backup(path, None)
    }

    pub(crate) fn restore_selected_backup(&mut self, path: &Path, expected: Option<[u8; 32]>) -> Result<(), DomainError> {
        let _host_lock = self.store.shares_desktop().then(|| self.host_credential_lock()).transpose()?;
        let from_electron = self.store.is_desktop_backup(path);
        // Electron decoding may provision a provider field key. Refuse a lost
        // rollback slot before that step, without creating one on source denial.
        let source_key = if from_electron {
            self.store.check_backup_key(self.existing_backup_key()?.as_ref())?;
            None
        } else {
            self.existing_backup_key()?
        };
        let versions = netcatty_domain::models::BackupVersions {
            sync_data_version: crate::runtime::sync_runtime::SyncRuntime::persisted_local_version(
                &self.root_dir().join("checkpoints"),
            ),
            ..Default::default()
        };
        let snapshot = self.store.restore_with_settings(path, expected, source_key.as_ref(),
            || self.local_backup_key(), self.local_backup_retention(), versions,
            |payload| self.collect_backup_settings(payload, true), |latest, snapshot| {
            if from_electron {
                #[cfg(target_os = "macos")]
                self.protect_provider_preferences(&mut snapshot.payload)?;
                for group in &mut snapshot.payload.group_configs {
                    group.sanitize_for_vault();
                }
                for host in &mut snapshot.payload.hosts {
                    host.apply_local_host_defaults();
                }
            }
            {
                let wire = &mut snapshot.payload.raw_settings_json;
                if wire.as_ref().is_some_and(|value| !value.is_object()) {
                    return Err(DomainError::Validation("Invalid local backup settings".into()));
                }
                netcatty_domain::storage::provider_fields::verify_local_restore(
                    latest.payload.raw_settings_json.as_ref(), wire.as_ref(), self.provider_keys.as_ref(),
                    |id| self.cloud_credentials::<String>(&format!("ai-search/{id}"))
                        .map(|value| value.is_some_and(|key| !key.trim().is_empty())),
                )?;
                #[cfg(any(windows, target_os = "linux"))]
                if from_electron {
                    if let Some(quick) = wire.as_mut().and_then(|v| v.pointer_mut("/ai/quickMessages")).filter(|v| v.is_array()) {
                        *quick = crate::runtime::settings_runtime::chat_preferences::quick_messages(quick);
                    }
                }
                netcatty_domain::cloud_preferences::prepare_local_restore(
                    latest.payload.raw_settings_json.as_ref(), wire,
                );
                snapshot.payload.settings = wire.as_ref()
                    .and_then(|value| serde_json::from_value(value.clone()).ok());
            }
            chat_proof::forget_all(self.store.root_dir())?;
            netcatty_domain::importers::managed_sources::retain_local_managed_sources(
                &latest.payload, &mut snapshot.payload,
            );
            Ok(())
        })?;
        self.snapshot = snapshot.into();
        self.last_saved.get_mut().clone_from(&self.snapshot);
        Ok(())
    }

    /// Write one protective backup when the app version changes and the vault
    /// has data worth keeping. The version stamp advances only after that
    /// backup is on disk, so a failed write is retried on the next launch.
    pub fn ensure_app_version_backup(&mut self, version: &str) -> Result<bool, DomainError> {
        // A shared Electron profile must not create or prompt for a native backup key.
        if self.shares_desktop() { return Ok(false); }
        let version = version.trim();
        if version.is_empty() {
            return Ok(false);
        }
        let stamp_path = self.root_dir().join("local-vault-backup-last-app-version");
        let previous = fs::read_to_string(&stamp_path).unwrap_or_default();
        let previous = previous.trim();
        if previous.is_empty() {
            fs::write(&stamp_path, version)
                .map_err(|err| DomainError::Storage(format!("save app version stamp: {err}")))?;
            return Ok(false);
        }
        if previous == version || self.create_backup_with_versions(
            "app_version_change", Some((previous, version)),
        )?.is_none() {
            return Ok(false);
        }
        fs::write(&stamp_path, version)
            .map_err(|err| DomainError::Storage(format!("save app version stamp: {err}")))?;
        Ok(true)
    }

    // -----------------------------------------------------------------------
    // Real SSH Key Generation, Key Import & ~/.ssh/known_hosts Import
    // -----------------------------------------------------------------------

}
