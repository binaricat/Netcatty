use super::*;
use netcatty_domain::storage::DesktopSync;
use serde_json::{Value, json};

fn connections(handoff: &DesktopSync) -> BTreeMap<String, (SyncProviderCredentials, Connection)> {
    let mut rows = BTreeMap::new();
    for login in &handoff.oauth {
        let mut creds = SyncProviderCredentials::default();
        let name = match login.provider {
            "github" => {
                creds.github_token = login.access.to_string();
                creds.github_gist_id = login.resource.clone();
                "GitHub Gist"
            }
            "google" => {
                creds.google_access_token = login.access.to_string();
                creds.google_refresh_token = login.refresh.to_string();
                creds.google_token_expires_at_ms = login.expires;
                creds.google_file_id = login.resource.clone();
                "Google Drive"
            }
            "onedrive" => {
                creds.onedrive_access_token = login.access.to_string();
                creds.onedrive_refresh_token = login.refresh.to_string();
                creds.onedrive_token_expires_at_ms = login.expires;
                // Graph's cached item ID may point outside approot after a move.
                // Native reads and writes both resolve the authorized app path.
                creds.onedrive_folder_or_file = "netcatty-vault.json".into();
                "OneDrive"
            }
            _ => continue,
        };
        rows.insert(
            login.provider.into(),
            (
                creds,
                Connection {
                    name: name.into(),
                    account: Some(login.account.clone()),
                    ..Default::default()
                },
            ),
        );
    }
    let draft = &handoff.drafts["webdav"];
    if let Some(secret) = &handoff.webdav_password {
        let mut creds = SyncProviderCredentials {
            webdav_url: draft["endpoint"].as_str().unwrap_or_default().into(),
            webdav_username: draft["username"].as_str().unwrap_or_default().into(),
            webdav_auth: serde_json::from_value(draft["authType"].clone()).unwrap_or_default(),
            ..Default::default()
        };
        if creds.webdav_auth == WebDavAuthType::Token {
            let target = format!(
                "{}/{}",
                creds.webdav_url.trim_end_matches('/'),
                creds.webdav_resource_id()
            );
            creds.webdav_bearer_scope = Some(netcatty_transport::sync::WebDavBearerScope::new(
                &target, secret,
            ));
            creds.webdav_token = secret.to_string();
        } else {
            creds.webdav_password = secret.to_string();
        }
        let connection = Connection {
            name: "WebDAV".into(),
            account: Some(creds.webdav_username.clone()),
            ..Default::default()
        };
        rows.insert("webdav".into(), (creds, connection));
    }
    if let Some(s3) = &handoff.s3 {
        let creds = SyncProviderCredentials {
            s3_endpoint: s3.endpoint.clone(),
            s3_bucket: s3.bucket.clone(),
            s3_region: s3.region.clone(),
            s3_prefix: s3.prefix.clone(),
            s3_access_key: s3.access_key_id.clone(),
            s3_secret_key: s3.secret_access_key.clone(),
            s3_session_token: s3.session_token.clone().unwrap_or_default(),
            s3_force_path_style: s3.force_path_style.unwrap_or(true),
            s3_allow_insecure: s3.allow_insecure.unwrap_or(false),
            ..Default::default()
        };
        let connection = Connection {
            name: "S3 Compatible".into(),
            account: Some(format!("{} ({})", s3.bucket, s3.region)),
            ..Default::default()
        };
        rows.insert("s3".into(), (creds, connection));
    }
    rows
}

pub(crate) fn inherit(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    handoff: &DesktopSync,
) -> Result<(), DomainError> {
    if settings.root_dir() != vault.root_dir() {
        return Err(DomainError::DecryptionFailed);
    }
    let mut roster = BTreeMap::new();
    let result = settings.try_update_envelope(|disk| {
        // An empty roster records an explicit disconnect. RC3 stored the same
        // destination fields without the later `wasConnected` display hint.
        if disk.local_ui.contains_key(KEY)
            || !disk.local_ui.contains_key("desktopSyncDrafts")
            || disk.local_ui.get("desktopConnectionsChecked") == Some(&Value::Bool(true))
        {
            return Err(DomainError::DecryptionFailed);
        }
        let saved = &disk.local_ui["desktopSyncDrafts"];
        for (id, (credentials, mut connection)) in connections(handoff) {
            let mut draft = handoff.drafts[&id].clone();
            if let Some(fields) = draft.as_object_mut() {
                if saved[&id].get("wasConnected").is_none() {
                    fields.remove("wasConnected");
                }
            }
            if saved[&id] != draft {
                continue;
            }
            connection.credential_slot = format!("{id}/{}", uuid::Uuid::new_v4());
            vault.store_cloud_credentials(&connection.credential_slot, &credentials)?;
            roster.insert(id, connection);
        }
        if !roster.is_empty() {
            disk.local_ui.insert(KEY.into(), json!(roster));
        }
        if let Some(enabled) = handoff.preferences["chatHistory"].as_bool() {
            let prefs = disk
                .settings
                .extras
                .entry("syncPrefs".into())
                .or_insert_with(|| json!({}));
            if let Some(fields) = prefs.as_object_mut() {
                fields.entry("chatHistory").or_insert(enabled.into());
            }
        }
        disk.local_ui
            .insert("desktopConnectionsChecked".into(), Value::Bool(true));
        Ok(())
    });
    if result.is_err() {
        for connection in roster.values() {
            let _ = vault.remove_cloud_credentials(&connection.credential_slot);
        }
    }
    result.map(|_| ())
}
