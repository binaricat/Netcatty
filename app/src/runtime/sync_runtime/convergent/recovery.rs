use super::*;

impl SyncRuntime {
    pub(crate) fn replica_status(
        &self,
        key: &DerivedMasterKey,
    ) -> Result<(bool, bool), DomainError> {
        let initialized = self.read_replica_store(key)?.replica.is_some()
            || self.awaiting_download == Some(reset::Recovery::Replica);
        Ok((initialized, initialized && !self.replica_paused))
    }

    /// Hydrate only from authenticated provider documents. Projecting a diff
    /// from the pre-reset local snapshot would export mass deletions.
    pub(super) async fn recover_after_reset(
        &mut self,
        providers: &Providers,
        vault: &mut VaultRuntime,
        password: &str,
        key: &DerivedMasterKey,
    ) -> Result<Vec<VerifiedProvider>, DomainError> {
        use netcatty_domain::convergent_sync::state::merge_convergent_sync_states;
        self.validate_key(key)?;
        let before = vault.cloud_payload_with_chats(self.include_chat_history)?;
        let mut records = Records::default();
        let mut copies = Vec::new();
        let mut canonical = None;
        for provider in providers {
            self.finish_remote_key_update(provider.as_ref()).await?;
            let id = provider_key(provider.as_ref());
            let (Some(copy), _) = self
                .read_cloud_copy(provider.as_ref(), password, &records)
                .await?
            else {
                continue;
            };
            canonical = Some(match canonical {
                None => copy.state.clone(),
                Some(state) => {
                    merge_convergent_sync_states(&state, &copy.state).map_err(blocked)?
                }
            });
            copies.push((id.to_owned(), Some(copy)));
        }
        let canonical =
            canonical.ok_or_else(|| blocked("No cloud replica was available to download."))?;
        let local = self.migration_local(&before)?;
        let document = self.shared_document(
            &canonical,
            &local,
            &copies,
            &records,
            CloudSyncStrategy::PreferCloud,
        )?;
        if !legacy::same_cloud_content(&self.migration_local(&vault.cloud_payload_with_chats(self.include_chat_history)?)?, &local) {
            return Err(blocked(
                "Local data changed during recovery. Review the vault again.",
            ));
        }
        let downloaded: SyncPayload = serde_json::from_value(strip(document)).map_err(storage)?;
        // Keep the remote baseline separate. Local additions are edits for
        // the next sync, never deletions inferred from the reset itself.
        records.local_snapshot = Some(self.migration_local(&downloaded)?);
        let restored = reset::restore_collections(&before, &downloaded);
        self.apply_replica_payload(
            vault,
            &before,
            &serde_json::to_value(restored).map_err(storage)?,
            key,
        )?;
        records.replica = Some(canonical);
        let mut verified = Vec::new();
        for (id, copy) in copies {
            let Some(copy) = copy else { continue };
            self.state.local_version = self.state.local_version.max(copy.version);
            records.providers.insert(
                id.clone(),
                Observation {
                    payload: strip(copy.document),
                    state: Some(copy.state),
                },
            );
            verified.push(VerifiedProvider {
                version: copy.version,
                resource_id: None,
                local_applied: true,
                id,
            });
        }
        self.awaiting_download = None;
        if let Err(error) = self.write_replica_store(&records, key) {
            self.awaiting_download = Some(reset::Recovery::Replica);
            return Err(error);
        }
        for record in &verified {
            self.record_history(
                &record.id,
                SyncHistoryAction::Download,
                record.version,
                None,
                None,
            );
        }
        Ok(verified)
    }
}
