//! Read configured mirrors before enabling chat export on this device.
use super::*;
use crate::runtime::{
    cloud_connections,
    settings_runtime::SettingsRuntime,
    vault_runtime::{chat_sessions::ChatSessionStore, VaultRuntime},
};
use netcatty_domain::DomainError;

impl SettingsWindowView {
    pub(super) fn toggle_chat_sync(&mut self, cx: &mut Context<Self>) {
        if self.state.sync_chat_loading {
            return;
        }
        if self.state.sync_chat_history {
            self.state.sync_chat_history = false;
            self.state.sync_prefs_dirty_keys.insert("chatHistory");
            self.persist_settings(cx);
            cx.notify();
            return;
        }
        let connected_ids: Vec<String> = self
            .state
            .sync_providers
            .iter()
            .filter(|p| p.connected)
            .map(|p| p.id.clone())
            .collect();
        if connected_ids.is_empty() {
            self.state.sync_chat_history = true;
            self.state.sync_prefs_dirty_keys.insert("chatHistory");
            self.persist_settings(cx);
            cx.notify();
            return;
        }
        let (Some(password), Some(vault), Some(settings)) = (
            self.sync_credentials().map(|(_, password)| password),
            self.vault_runtime.as_ref(),
            self.settings_runtime.as_ref(),
        ) else {
            self.state.sync_last_status =
                crate::chrome::i18n::Messages::current(cx).text("cloudSync.unlock.empty").into();
            cx.notify();
            return;
        };
        let Ok(generation) = self.sync_runtime.try_lock().map(|rt| rt.security_generation()) else {
            return;
        };
        self.state.sync_chat_loading = true;
        let profile_dir = settings.root_dir().to_owned();
        let vault_dir = vault.root_dir().to_owned();
        let sync = self.sync_runtime.clone();
        let task = TokioRuntime::spawn(cx, async move {
            let mut remotes = Vec::new();
            let mut runtime = sync.lock().await;
            runtime.assert_security_generation(generation)?;
            runtime.require_unpaused_sync()?;
            let mut disk_settings = SettingsRuntime::open_in_dir(profile_dir.clone())?;
            let disk_vault = VaultRuntime::open_in_dir(vault_dir.clone(), true)?;
            let mut connections = cloud_connections::list(&disk_settings);

            for id in connected_ids {
                let Some(mut connection) = connections.remove(&id) else {
                    continue;
                };
                let Some(mut creds) = disk_vault.cloud_credentials::<SyncProviderCredentials>(
                    &connection.credential_slot,
                )?
                else {
                    return Err(DomainError::Storage(
                        "Saved cloud credentials are missing".into(),
                    ));
                };
                let mut refreshed = false;
                if cloud_connections::is_oauth_provider(&id)
                    && cloud_connections::oauth_token_needs_proactive_refresh(
                        &id,
                        &creds,
                        chrono::Utc::now().timestamp_millis(),
                    )
                {
                    refreshed = cloud_connections::refresh_and_persist_oauth_connection(
                        &id,
                        &mut connection,
                        &mut creds,
                        &mut disk_settings,
                        &disk_vault,
                    )
                    .await?;
                }
                let build = |creds: &SyncProviderCredentials| -> Result<Arc<dyn netcatty_transport::traits::CloudSyncService>, DomainError> {
                    let config = cloud_connections::build_sync_provider_config(&id, creds)
                        .map_err(DomainError::Validation)?;
                    let provider = SyncRuntime::build_provider(&config)?;
                    #[cfg(test)]
                    let provider: Arc<dyn netcatty_transport::traits::CloudSyncService> = match (creds.drive_loopback_port, config) {
                        (Some(port), SyncProviderConfig::GoogleDrive { access_token, file_id, filename }) =>
                            Arc::new(netcatty_transport::sync::GoogleDriveSyncProvider::new(access_token, file_id, filename).unwrap().with_loopback_port(port)),
                        (Some(port), SyncProviderConfig::OneDrive { access_token, filename }) =>
                            Arc::new(netcatty_transport::sync::OneDriveSyncProvider::new(access_token, filename).unwrap().with_loopback_port(port)),
                        _ => provider,
                    };
                    Ok(provider)
                };
                let provider = build(&creds)?;
                runtime.finish_remote_key_update(provider.as_ref()).await?;
                let snapshot = match SyncRuntime::remote_snapshot(provider.as_ref(), &password).await {
                    Err(error)
                        if !refreshed
                            && cloud_connections::is_oauth_provider(&id)
                            && cloud_connections::is_oauth_unauthorized_error(&error.to_string()) =>
                    {
                        if cloud_connections::refresh_and_persist_oauth_connection(
                            &id,
                            &mut connection,
                            &mut creds,
                            &mut disk_settings,
                            &disk_vault,
                        )
                        .await?
                        {
                            let retry_provider = build(&creds)?;
                            runtime.finish_remote_key_update(retry_provider.as_ref()).await?;
                            SyncRuntime::remote_snapshot(retry_provider.as_ref(), &password).await?
                        } else {
                            return Err(error);
                        }
                    }
                    other => other?,
                };
                if let Some(remote) = snapshot {
                    remotes.push(remote);
                }
            }
            let strategy = runtime.state().strategy;
            let store = ChatSessionStore::new(vault_dir);
            store.merge_cloud_histories(
                &remotes,
                netcatty_domain::sync::is_preserve_deletions_strategy(strategy),
            )?;
            // Persist opt-in atomically on disk even if the Settings window closed mid-fetch.
            disk_settings.update_settings(|s| {
                let entry = s
                    .extras
                    .entry("syncPrefs".to_owned())
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert("chatHistory".to_owned(), serde_json::Value::Bool(true));
                } else {
                    *entry = serde_json::json!({ "chatHistory": true });
                }
            })?;
            Ok::<(), DomainError>(())
        });
        self.bg_tasks.push(cx.spawn(async move |this, cx| {
            let result = task
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |view, cx| {
                view.state.sync_chat_loading = false;
                match result {
                    Ok(()) => {
                        view.state.sync_chat_history = true;
                        if let Some(root) = view
                            .settings_runtime
                            .as_ref()
                            .map(|sr| sr.root_dir().to_owned())
                        {
                            if let Ok(fresh) = SettingsRuntime::open_in_dir(root) {
                                view.settings_runtime = Some(fresh);
                            }
                        }
                    }
                    Err(error) => {
                        view.state.sync_last_status = super::sync_feedback::failure(
                            &error,
                            crate::chrome::i18n::Messages::current(cx),
                        )
                    }
                }
                cx.notify();
            });
        }));
    }
}
