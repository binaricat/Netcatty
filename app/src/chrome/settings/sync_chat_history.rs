//! Read configured mirrors before enabling chat export on this device.
use super::*;
use crate::runtime::{
    cloud_connections,
    settings_runtime::SettingsRuntime,
    vault_runtime::chat_sessions::ChatSessionStore,
};
use netcatty_domain::DomainError;

impl SettingsWindowView {
    fn chat_sync_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.state.sync_chat_error = Some(message.clone());
        self.state.sync_last_status = message;
        cx.notify();
    }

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
        let messages = crate::chrome::i18n::Messages::current(cx);
        let (Some(vault), Some(settings)) = (&self.vault_runtime, &self.settings_runtime) else {
            self.chat_sync_failed(messages.text("cloudSync.provider.vaultUnavailable").into(), cx);
            return;
        };
        let sync = self.sync_runtime.clone();
        let Ok(runtime) = sync.try_lock() else {
            self.chat_sync_failed(messages.text("cloudSync.task.busy").into(), cx);
            return;
        };
        let Some((_, password)) = runtime.unlocked_credentials() else {
            self.chat_sync_failed(messages.text("cloudSync.unlock.empty").into(), cx);
            return;
        };
        let generation = runtime.security_generation();
        drop(runtime);
        // Reuse the profile's credential store, including its OS keyring or test store.
        let disk_vault = match vault.reopen() {
            Ok(vault) => vault,
            Err(error) => {
                self.chat_sync_failed(super::sync_feedback::failure(&error.to_string(), messages), cx);
                return;
            }
        };
        self.state.sync_chat_error = None;
        self.state.sync_chat_loading = true;
        let profile_dir = settings.root_dir().to_owned();
        let task = TokioRuntime::spawn(cx, async move {
            let mut remotes = Vec::new();
            let mut runtime = sync.lock().await;
            runtime.assert_security_generation(generation)?;
            runtime.require_unpaused_sync()?;
            let mut disk_settings = SettingsRuntime::open_in_dir(profile_dir)?;
            // The provider cards may still be restoring their credentials asynchronously.
            for (id, mut connection) in cloud_connections::list(&disk_settings) {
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
            let store = ChatSessionStore::new(disk_vault.root_dir().to_owned());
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
                        view.state.sync_last_status = "Ready".into();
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
                        let messages = crate::chrome::i18n::Messages::current(cx);
                        let reason = super::sync_feedback::failure(&error, messages);
                        view.chat_sync_failed(reason, cx);
                    }
                }
                cx.notify();
            });
        }));
    }
}
