//! Profile-local connection labels. Each secret revision lives in the vault.
use super::{settings_runtime::SettingsRuntime, vault_runtime::VaultRuntime};
use netcatty_domain::DomainError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod cleanup;
pub(crate) mod plugin;
pub(crate) use cleanup::publish_plugin;

const KEY: &str = "cloudProviderConnections";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub name: String,
    pub account: Option<String>,
    pub last_version: Option<u64>,
    pub last_sync_ms: Option<u64>,
    #[serde(default)]
    pub credential_slot: String,
}

pub fn list(settings: &SettingsRuntime) -> BTreeMap<String, Connection> {
    settings.local_ui(KEY).unwrap_or_default()
}

pub(super) fn inherit_webdav(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    draft: serde_json::Value,
    password: zeroize::Zeroizing<String>,
) -> Result<(), DomainError> {
    if settings.root_dir() != vault.root_dir() {
        return Err(DomainError::DecryptionFailed);
    }
    let creds = SyncProviderCredentials {
        webdav_url: draft["endpoint"].as_str().ok_or(DomainError::DecryptionFailed)?.into(),
        webdav_username: draft["username"].as_str().ok_or(DomainError::DecryptionFailed)?.into(),
        webdav_auth: serde_json::from_value(draft["authType"].clone()).map_err(|_| DomainError::DecryptionFailed)?,
        webdav_password: password.to_string(),
        ..Default::default()
    };
    let slot = format!("webdav/{}", uuid::Uuid::new_v4());
    vault.store_cloud_credentials(&slot, &creds)?;
    let result = settings.try_update_envelope(|disk| {
        // Check under settings.lock, not against the window's cached copy.
        if disk.local_ui.contains_key(KEY)
            || disk.local_ui.get("desktopSyncDrafts").and_then(|d| d.get("webdav")) != Some(&draft)
        {
            return Err(DomainError::DecryptionFailed);
        }
        let connection = Connection {
            name: "WebDAV".into(),
            account: Some(creds.webdav_username),
            credential_slot: slot.clone(),
            ..Default::default()
        };
        disk.local_ui.insert(KEY.into(), serde_json::json!({"webdav": connection}));
        Ok(())
    });
    if result.is_err() {
        vault.remove_cloud_credentials(&slot)?;
    }
    result.map(|_| ())
}

/// Imported auto-sync preferences don't authorize a first transfer. Independent
/// providers can continue, but a replica must never run with a partial roster.
pub(crate) fn automatic(settings: &SettingsRuntime, replica: bool) -> BTreeMap<String, Connection> {
    let mut connections = list(settings);
    if settings.local_ui::<serde_json::Value>("desktopSyncDrafts").is_some() {
        let total = connections.len();
        connections.retain(|_, c| c.last_sync_ms.is_some() && c.last_version.is_some());
        if replica && connections.len() != total { connections.clear(); }
    }
    connections
}

#[test]
fn desktop_sync_waits_only_for_unverified_independent_connections() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings.update_local_ui::<BTreeMap<String, Connection>>(KEY, |rows| {
        rows.insert("webdav".into(), Connection::default());
        rows.insert("s3".into(), Connection { last_sync_ms: Some(42), last_version: Some(7), ..Default::default() });
    }).unwrap();
    assert_eq!(automatic(&settings, false).len(), 2);
    settings.update_local_ui::<serde_json::Value>("desktopSyncDrafts", |v| *v = serde_json::json!({"webdav":{}})).unwrap();
    assert_eq!(automatic(&settings, false).into_keys().collect::<Vec<_>>(), ["s3"]);
    assert!(automatic(&settings, true).is_empty());
    assert_eq!(list(&settings).len(), 2);
}

#[cfg(test)]
pub fn remember<T: Serialize>(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    id: &str,
    credentials: &T,
    state: Connection,
) -> Result<(), DomainError> {
    save_connection(settings,vault,id,credentials,state,None)
}

pub(crate) fn save_connection<T: Serialize>(
    settings: &mut SettingsRuntime, vault: &VaultRuntime, id: &str,
    credentials: &T, mut state: Connection, expected_slot: Option<&str>,
) -> Result<(), DomainError> {
    if netcatty_domain::models::is_plugin_cloud_provider_id(id) {
        let snapshot = list(settings).remove(id);
        let expected = expected_slot.or_else(|| snapshot.as_ref().map(|c| c.credential_slot.as_str()));
        return cleanup::publish(settings, vault, id, expected, Some((credentials, state)));
    }
    let slot = format!("{id}/{}", uuid::Uuid::new_v4());
    vault.store_cloud_credentials(&slot, credentials)?;
    state.credential_slot = slot.clone();
    let mut previous_slot = None;
    let result = settings.update_local_ui::<BTreeMap<String, Connection>>(KEY, |connections| {
        if expected_slot.is_some_and(|slot| connections.get(id).is_none_or(|entry|entry.credential_slot != slot)) {
            return;
        }
        if let Some(previous) = connections.get(id) {
            if state.last_version.is_none() && state.account == previous.account {
                state.last_version = previous.last_version;
                state.last_sync_ms = previous.last_sync_ms;
            }
            previous_slot = Some(previous.credential_slot.clone());
        }
        connections.insert(id.into(), state);
    });
    match result {
        Err(error) => {vault.remove_cloud_credentials(&slot)?;return Err(error);}
        Ok(connections) if connections.get(id).is_none_or(|entry|entry.credential_slot!=slot) => {
            vault.remove_cloud_credentials(&slot)?;
            return Err(DomainError::SyncBlocked("The cloud connection changed during synchronization.".into()));
        }
        Ok(_) => {}
    }
    if let Some(previous) = previous_slot {
        vault.remove_cloud_credentials(&previous)?;
    }
    Ok(())
}

pub fn disconnect(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    id: &str,
) -> Result<(), DomainError> {
    let snapshot = list(settings).remove(id);
    let expected = snapshot.as_ref().map(|c| c.credential_slot.as_str());
    if netcatty_domain::models::is_plugin_cloud_provider_id(id) {
        return publish_plugin(settings, vault, id, expected, None);
    }
    cleanup::remove_builtin(settings, vault, id, expected)
}

use super::sync_runtime::SyncProviderConfig;
use netcatty_domain::models::WebDavAuthType;

#[derive(Clone, Default, serde::Serialize,serde::Deserialize)]
#[serde(default)]
pub struct SyncProviderCredentials {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<plugin::SavedPluginConnection>,
    // GitHub Gist
    pub github_token: String,
    pub github_gist_id: String,
    pub github_filename: String,
    pub github_api_base: String,
    // WebDAV
    pub webdav_url: String,
    pub webdav_username: String,
    pub webdav_password: String,
    pub webdav_auth: WebDavAuthType,
    pub webdav_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webdav_bearer_scope: Option<netcatty_transport::sync::WebDavBearerScope>,
    pub webdav_path: String,
    pub webdav_allow_insecure: bool,
    // S3
    pub s3_endpoint: String,
    pub s3_bucket: String,
    pub s3_region: String,
    pub s3_access_key: String,
    pub s3_secret_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s3_prefix: Option<String>,
    pub s3_session_token: String,
    pub s3_force_path_style: bool,
    pub s3_allow_insecure: bool,
    // Google Drive
    pub google_access_token: String,
    pub google_refresh_token: String,
    pub google_token_expires_at_ms: Option<i64>,
    pub google_file_id: String,
    pub google_folder_or_file: String,
    // OneDrive
    pub onedrive_access_token: String,
    pub onedrive_refresh_token: String,
    pub onedrive_token_expires_at_ms: Option<i64>,
    pub onedrive_folder_or_file: String,
    #[cfg(test)]
    pub drive_loopback_port: Option<u16>,
    #[cfg(test)]
    pub oauth_token_url_override: Option<String>,
    #[cfg(test)]
    pub oauth_client_id_override: Option<String>,
}

impl SyncProviderCredentials {
    pub(crate) fn edit_webdav_token(&mut self, token: String) {
        // Disconnect resets the credentials. An in-place edit is a rotation.
        if !self.webdav_token.trim().is_empty()
            && self.webdav_token.trim() != token.trim()
        {
            let url = normalize_endpoint(&self.webdav_url);
            let target = format!("{}/{}", url.trim_end_matches('/'), self.webdav_resource_id());
            let current = netcatty_transport::sync::WebDavBearerScope::new(&target, self.webdav_token.trim());
            if self.webdav_bearer_scope.as_ref().is_none_or(|scope| !scope.same_target(&current)) {
                self.webdav_bearer_scope = Some(current);
            }
        }
        self.webdav_token = token;
    }

    /// Use the same resource identity when committing and inspecting a download.
    pub(crate) fn sync_resource_id(&self, provider_key: &str) -> Option<String> {
        let id = match provider_key {
            "github" => &self.github_gist_id,
            "googleDrive" => &self.google_file_id,
            "oneDrive" => &self.onedrive_folder_or_file,
            "webdav" => return Some(self.webdav_resource_id()),
            "s3" => return Some(self.s3_backup_key()),
            _ => return None,
        };
        (!id.is_empty()).then(|| id.clone())
    }

    pub(crate) fn webdav_resource_id(&self) -> String {
        match self.webdav_path.trim() {
            "" => "netcatty-vault.json".to_owned(),
            path => path.trim_start_matches('/').to_owned(),
        }
    }

    pub(crate) fn s3_backup_key(&self) -> String {
        match self.s3_prefix.as_deref().unwrap_or_default().trim().trim_matches('/') {
            "" => "netcatty-vault.json".into(),
            prefix => format!("{prefix}/netcatty-vault.json"),
        }
    }
}

fn normalize_endpoint(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() || ["http://", "https://"].iter().any(|prefix| {
        value.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    }) {
        value.to_owned()
    } else {
        format!("https://{value}")
    }
}

pub fn build_sync_provider_config(
    provider_id: &str,
    creds: &SyncProviderCredentials,
) -> Result<SyncProviderConfig, String> {
    match provider_id {
        "github" => {
            let token = creds.github_token.trim();
            if token.is_empty() {
                return Err("GitHub Personal Access Token is required".to_string());
            }
            let gist_id = creds.github_gist_id.trim();
            let filename = creds.github_filename.trim();
            let api_base = creds.github_api_base.trim();
            Ok(SyncProviderConfig::GithubGist {
                token: token.to_string(),
                gist_id: (!gist_id.is_empty()).then(|| gist_id.to_string()),
                filename: (!filename.is_empty()).then(|| filename.to_string()),
                api_base: (!api_base.is_empty()).then(|| api_base.to_string()),
            })
        }
        "webdav" => {
            let base_url = normalize_endpoint(&creds.webdav_url);
            if base_url.is_empty() {
                return Err("WebDAV Server URL is required".to_string());
            }
            let remote_path = creds.webdav_path.trim();
            let username = creds.webdav_username.trim();
            let password = &creds.webdav_password;
            let token = creds.webdav_token.trim();
            let use_token = creds.webdav_auth == WebDavAuthType::Token;
            let digest = creds.webdav_auth == WebDavAuthType::Digest;
            if !use_token && (username.is_empty() || password.is_empty()) {
                return Err("WebDAV username and password are required".into());
            }
            if use_token && token.is_empty() {
                return Err("WebDAV token is required".into());
            }
            Ok(SyncProviderConfig::WebDav {
                base_url,
                remote_path: if remote_path.is_empty() {
                    "/netcatty-vault.json".to_string()
                } else {
                    remote_path.to_string()
                },
                username: (!use_token).then(|| username.to_owned()),
                password: (!use_token).then(|| password.to_owned()),
                token: use_token.then(|| token.to_owned()),
                digest,
                bearer_scope: creds.webdav_bearer_scope.clone(),
                allow_insecure: creds.webdav_allow_insecure,
            })
        }
        "s3" => {
            let endpoint = normalize_endpoint(&creds.s3_endpoint);
            let bucket = creds.s3_bucket.trim();
            let region = creds.s3_region.trim();
            let access_key = creds.s3_access_key.trim();
            let secret_key = &creds.s3_secret_key;
            let session_token = creds.s3_session_token.trim();
            if endpoint.is_empty() || bucket.is_empty() {
                return Err("S3 Endpoint and Bucket are required".to_string());
            }
            if region.is_empty() {
                return Err("S3 Region is required".into());
            }
            if access_key.is_empty() || secret_key.is_empty() {
                return Err("S3 Access Key ID and Secret Access Key are required".to_string());
            }
            Ok(SyncProviderConfig::S3 {
                endpoint,
                region: region.to_owned(),
                bucket: bucket.to_string(),
                object_key: creds.s3_backup_key(),
                session_token: (!session_token.is_empty()).then(|| session_token.to_owned()),
                access_key_id: access_key.to_string(),
                secret_access_key: secret_key.to_string(),
                force_path_style: creds.s3_force_path_style,
                allow_insecure: creds.s3_allow_insecure,
            })
        }
        "google" => {
            let token = creds.google_access_token.trim();
            if token.is_empty() {
                return Err("Google Drive OAuth access token is required".to_string());
            }
            let file_id = creds.google_file_id.trim();
            let filename = creds.google_folder_or_file.trim();
            Ok(SyncProviderConfig::GoogleDrive {
                access_token: token.to_string(),
                file_id: (!file_id.is_empty()).then(|| file_id.to_string()),
                filename: (!filename.is_empty()).then(|| filename.to_string()),
            })
        }
        "onedrive" => {
            let token = creds.onedrive_access_token.trim();
            if token.is_empty() {
                return Err("OneDrive OAuth access token is required".to_string());
            }
            let filename = creds.onedrive_folder_or_file.trim();
            Ok(SyncProviderConfig::OneDrive {
                access_token: token.to_string(),
                filename: (!filename.is_empty()).then(|| filename.to_string()),
            })
        }
        other => Err(format!("Unknown cloud sync provider: {other}")),
    }
}

/// Proactive refresh buffer (60 seconds before token expiry, matching Electron OAuthPKCEAdapterBase).
pub(crate) const OAUTH_PROACTIVE_REFRESH_BUFFER_MS: i64 = 60_000;

pub(crate) fn is_oauth_provider(id: &str) -> bool {
    matches!(id, "google" | "onedrive")
}

pub(crate) fn is_oauth_unauthorized_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("http 401") || lower.contains("401 unauthorized")
}

pub(crate) fn is_onedrive_reauth_required(msg: &str) -> bool {
    msg.contains(netcatty_transport::sync::ONEDRIVE_REAUTH_REQUIRED_MARKER)
}

pub(crate) fn oauth_token_needs_proactive_refresh(
    id: &str,
    creds: &SyncProviderCredentials,
    now_ms: i64,
) -> bool {
    match id {
        "google" => {
            !creds.google_refresh_token.trim().is_empty()
                && (creds.google_access_token.trim().is_empty()
                    || creds
                        .google_token_expires_at_ms
                        .is_some_and(|exp| exp <= now_ms + OAUTH_PROACTIVE_REFRESH_BUFFER_MS))
        }
        "onedrive" => {
            !creds.onedrive_refresh_token.trim().is_empty()
                && (creds.onedrive_access_token.trim().is_empty()
                    || creds
                        .onedrive_token_expires_at_ms
                        .is_some_and(|exp| exp <= now_ms + OAUTH_PROACTIVE_REFRESH_BUFFER_MS))
        }
        _ => false,
    }
}

/// Refresh Google Drive or OneDrive OAuth tokens in-place on `creds`.
/// Returns `Ok(true)` if tokens were refreshed, `Ok(false)` if no refresh token / client ID is configured.
pub(crate) async fn refresh_oauth_tokens(
    id: &str,
    creds: &mut SyncProviderCredentials,
    token_url_override: Option<&str>,
    client_id_override: Option<&str>,
) -> Result<bool, DomainError> {
    if !is_oauth_provider(id) {
        return Ok(false);
    }
    #[cfg(test)]
    let token_url_override = token_url_override.or(creds.oauth_token_url_override.as_deref());
    #[cfg(test)]
    let client_id_override = client_id_override.or(creds.oauth_client_id_override.as_deref());

    let (refresh_token, client_id, client_secret) = match id {
        "google" => (
            creds.google_refresh_token.trim().to_string(),
            client_id_override
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(crate::chrome::settings::sync_oauth::google_oauth_client_id),
            crate::chrome::settings::sync_oauth::google_oauth_client_secret(),
        ),
        "onedrive" => (
            creds.onedrive_refresh_token.trim().to_string(),
            client_id_override
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(crate::chrome::settings::sync_oauth::onedrive_oauth_client_id),
            None,
        ),
        _ => return Ok(false),
    };

    if refresh_token.is_empty() || client_id.trim().is_empty() {
        return Ok(false);
    }

    let tokens = match id {
        "google" => {
            let mut client = netcatty_transport::sync::GoogleOAuthClient::new()
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            if let Some(url) = token_url_override.filter(|s| !s.trim().is_empty()) {
                client = client.with_token_url(url);
            }
            client
                .refresh_token(&client_id, client_secret.as_deref(), &refresh_token)
                .await
                .map_err(|e| DomainError::Storage(e.to_string()))?
        }
        "onedrive" => {
            let mut client = netcatty_transport::sync::OneDriveOAuthClient::new()
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            if let Some(url) = token_url_override.filter(|s| !s.trim().is_empty()) {
                client = client.with_token_url(url);
            }
            client
                .refresh_token(&client_id, &refresh_token, None)
                .await
                .map_err(|e| DomainError::Storage(e.to_string()))?
        }
        _ => return Ok(false),
    };

    match id {
        "google" => {
            creds.google_access_token = tokens.access_token;
            if let Some(rt) = tokens.refresh_token.filter(|s| !s.trim().is_empty()) {
                creds.google_refresh_token = rt;
            }
            creds.google_token_expires_at_ms = Some(tokens.expires_at_ms);
        }
        "onedrive" => {
            creds.onedrive_access_token = tokens.access_token;
            if let Some(rt) = tokens.refresh_token.filter(|s| !s.trim().is_empty()) {
                creds.onedrive_refresh_token = rt;
            }
            creds.onedrive_token_expires_at_ms = Some(tokens.expires_at_ms);
        }
        _ => {}
    }
    Ok(true)
}

/// Refresh OAuth tokens, atomically persist rotated tokens to `settings`/`vault`, and
/// wipe revoked OneDrive credentials on `ONEDRIVE_REAUTH_REQUIRED`.
pub(crate) async fn refresh_and_persist_oauth_connection(
    id: &str,
    connection: &mut Connection,
    creds: &mut SyncProviderCredentials,
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
) -> Result<bool, DomainError> {
    match refresh_oauth_tokens(id, creds, None, None).await {
        Ok(true) => {
            save_connection(
                settings,
                vault,
                id,
                creds,
                connection.clone(),
                Some(&connection.credential_slot),
            )?;
            if let Some(updated) = list(settings).get(id) {
                connection.credential_slot = updated.credential_slot.clone();
            }
            Ok(true)
        }
        Ok(false) => Ok(false),
        Err(err) => {
            let raw = err.to_string();
            if id == "onedrive" && is_onedrive_reauth_required(&raw) {
                let _ = disconnect(settings, vault, "onedrive");
                return Err(DomainError::SyncBlocked(
                    netcatty_domain::models::clean_onedrive_error_message(&raw),
                ));
            }
            Err(err)
        }
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    use crate::runtime::sync_runtime::SyncRuntime;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    #[test]
    fn webdav_auth_matches_electron_schemes() {
        assert_eq!(SyncProviderCredentials::default().webdav_auth, WebDavAuthType::Basic);
        for (name, auth) in [
            ("basic", WebDavAuthType::Basic),
            ("digest", WebDavAuthType::Digest),
            ("token", WebDavAuthType::Token),
        ] {
            let creds = SyncProviderCredentials { webdav_auth: auth, ..Default::default() };
            let saved = serde_json::to_value(creds).unwrap();
            assert_eq!(saved["webdav_auth"], name);
            assert_eq!(serde_json::from_value::<SyncProviderCredentials>(saved).unwrap().webdav_auth, auth);
        }
        for invalid in [serde_json::json!(true), serde_json::json!("unknown")] {
            assert!(serde_json::from_value::<SyncProviderCredentials>(
                serde_json::json!({"webdav_auth": invalid})
            ).is_err());
        }
    }

    #[test]
    fn endpoints_follow_the_form_and_secrets_remain_verbatim() {
        for (input, expected) in [
            ("", ""), ("   ", ""), (" cloud.invalid/dav ", "https://cloud.invalid/dav"),
            (" HTTP://cloud.invalid ", "HTTP://cloud.invalid"), ("https://主机.invalid", "https://主机.invalid"),
        ] {
            assert_eq!(normalize_endpoint(input), expected);
        }
        let creds = SyncProviderCredentials {
            s3_endpoint: " storage.invalid ".into(), s3_bucket: " storage ".into(),
            s3_region: " test ".into(), s3_access_key: " id ".into(),
            s3_secret_key: " secret with spaces ".into(), ..Default::default()
        };
        let SyncProviderConfig::S3 { endpoint, secret_access_key, access_key_id, .. } =
            build_sync_provider_config("s3", &creds).unwrap() else { panic!("expected S3") };
        assert_eq!(endpoint, "https://storage.invalid");
        assert_eq!(access_key_id, "id");
        assert_eq!(secret_access_key, " secret with spaces ");
    }

    #[test]
    fn s3_backup_key_uses_electron_prefix_and_filename() {
        for (prefix, expected) in [
            ("", "netcatty-vault.json"),
            (" // ", "netcatty-vault.json"),
            (" /a/b/ ", "a/b/netcatty-vault.json"),
            ("//同步 A/#?%//", "同步 A/#?%/netcatty-vault.json"),
        ] {
            let creds = SyncProviderCredentials { s3_prefix: Some(prefix.into()), ..Default::default() };
            assert_eq!(creds.s3_backup_key(), expected);
        }
    }

    #[tokio::test]
    async fn webdav_checks_the_vault_with_the_exact_saved_password() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let creds = SyncProviderCredentials {
            webdav_url: format!(" http://{}/webdav/ ", listener.local_addr().unwrap()),
            webdav_username: " 用户 ".into(), webdav_password: " ö保留空格 ".into(),
            ..Default::default()
        };
        let provider = SyncRuntime::build_provider(&build_sync_provider_config("webdav", &creds).unwrap()).unwrap();
        let auth = format!("Basic {}", STANDARD.encode("用户: ö保留空格 "));
        for (status, inner, expected) in [
            ("207 Multi-Status", "200 OK", true), ("404 Not Found", "", true),
            ("207 Multi-Status", "404 Not Found", true), ("207 Multi-Status", "403 Forbidden", false),
            ("200 OK", "", false), ("405 Method Not Allowed", "", false), ("401 Unauthorized", "", false),
        ] {
            let serve = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut input = BufReader::new(&mut socket).lines();
                assert_eq!(input.next_line().await.unwrap().unwrap(), "PROPFIND /webdav/netcatty-vault.json HTTP/1.1");
                let mut headers = BTreeMap::new();
                while let Some(line) = input.next_line().await.unwrap() {
                    if line.is_empty() { break; }
                    let (key, value) = line.split_once(": ").unwrap();
                    headers.insert(key.to_lowercase(), value.to_owned());
                }
                assert_eq!(headers["depth"], "0");
                assert_eq!(headers["authorization"], auth);
                let body = if inner.is_empty() { "<html>login</html>".into() } else {
                    format!(r#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop/><d:status>HTTP/1.1 {inner}</d:status></d:propstat></d:response></d:multistatus>"#)
                };
                let response = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            };
            let (outcome, ()) = tokio::join!(provider.test_connection(), serve);
            assert_eq!(outcome.is_ok(), expected, "{status}, {inner}");
        }
    }
}
