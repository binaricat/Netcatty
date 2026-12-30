use super::*;
use netcatty_domain::storage::DesktopLogin;
use serde_json::{Value, json};

pub(crate) fn credentials(handoff: &DesktopLogin) -> Result<SyncProviderCredentials, DomainError> {
    for login in &handoff.oauth {
        let mut creds = SyncProviderCredentials::default();
        match login.provider {
            "github" => {
                creds.github_token = login.access.to_string();
                creds.github_gist_id = login.resource.clone();
            }
            "google" => {
                creds.google_access_token = login.access.to_string();
                creds.google_refresh_token = login.refresh.to_string();
                creds.google_token_expires_at_ms = login.expires;
                creds.google_file_id = login.resource.clone();
            }
            "onedrive" => {
                creds.onedrive_access_token = login.access.to_string();
                creds.onedrive_refresh_token = login.refresh.to_string();
                creds.onedrive_token_expires_at_ms = login.expires;
                // Graph's cached item ID may point outside approot after a move.
                // Native reads and writes both resolve the authorized app path.
                creds.onedrive_folder_or_file = "netcatty-vault.json".into();
            }
            _ => continue,
        };
        return Ok(creds);
    }
    let draft = &handoff.drafts["webdav"];
    if let Some(secret) = &handoff.webdav_password {
        let mut creds = SyncProviderCredentials {
            webdav_url: draft["endpoint"].as_str().unwrap_or_default().into(),
            webdav_username: draft["username"].as_str().unwrap_or_default().into(),
            webdav_auth: serde_json::from_value(draft["authType"].clone()).unwrap_or_default(),
            webdav_allow_insecure: handoff.webdav_allow_insecure,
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
        return Ok(creds);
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
        return Ok(creds);
    }
    Err(DomainError::SavedCredentialsUnavailable)
}

pub(super) fn row(
    id: &str,
    c: &SyncProviderCredentials,
    state: &Connection,
    existing: bool,
) -> Result<Value, DomainError> {
    let mut row = json!({});
    if let Some(v) = state.last_version {
        row["lastSyncVersion"] = v.into();
    }
    if let Some(v) = state.last_sync_ms {
        row["lastSync"] = v.into();
    }
    match id {
        "webdav" => {
            let endpoint = normalize_endpoint(&c.webdav_url);
            let url = url::Url::parse(&endpoint)
                .map_err(|_| DomainError::Validation("Invalid WebDAV URL".into()))?;
            let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
            let user = c.webdav_username.trim();
            let name = if user.is_empty() {
                host.to_string()
            } else {
                format!("{user}@{host}")
            };
            row["account"] = json!({"id":host,"name":name});
            row["resourceId"] = format!("/{}", c.webdav_resource_id()).into();
            row["config"] = json!({"endpoint":endpoint,"authType":c.webdav_auth,"username":user,"allowInsecure":c.webdav_allow_insecure});
            if c.webdav_auth == WebDavAuthType::Token {
                row["config"]["token"] = json!(c.webdav_token);
            } else {
                row["config"]["password"] = json!(c.webdav_password);
            }
        }
        "s3" => {
            let endpoint = normalize_endpoint(&c.s3_endpoint);
            row["account"] = json!({"id":format!("{}@{}",c.s3_bucket,endpoint),"name":format!("{} ({})",c.s3_bucket,c.s3_region)});
            row["resourceId"] = c.s3_backup_key().into();
            row["config"] = json!({"endpoint":endpoint,"bucket":c.s3_bucket,"region":c.s3_region,"prefix":c.s3_prefix,"accessKeyId":c.s3_access_key,"secretAccessKey":c.s3_secret_key,"sessionToken":c.s3_session_token,"forcePathStyle":c.s3_force_path_style,"allowInsecure":c.s3_allow_insecure});
        }
        _ => {
            let (access, refresh, expires, resource) = match id {
                "github" => (c.github_token.as_str(), "", None, c.github_gist_id.as_str()),
                "google" => (
                    c.google_access_token.as_str(),
                    c.google_refresh_token.as_str(),
                    c.google_token_expires_at_ms,
                    c.google_file_id.as_str(),
                ),
                "onedrive" => (
                    c.onedrive_access_token.as_str(),
                    c.onedrive_refresh_token.as_str(),
                    c.onedrive_token_expires_at_ms,
                    "",
                ),
                _ => return Err(DomainError::Validation("Unknown sync provider".into())),
            };
            if !existing {
                let name = state
                    .account
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(id);
                row["account"] = json!({"id":name,"name":name});
            }
            if !resource.is_empty() {
                row["resourceId"] = resource.into();
            }
            row["tokens"] =
                json!({"accessToken":access,"refreshToken":refresh,"tokenType":"Bearer"});
            if let Some(n) = expires {
                row["tokens"]["expiresAt"] = n.into();
            }
        }
    }
    Ok(row)
}

#[cfg(test)]
#[test]
fn missing_desktop_login_is_a_local_credential_error() {
    let error = credentials(&DesktopLogin::default()).err().unwrap();
    assert!(matches!(error, DomainError::SavedCredentialsUnavailable));
    for locale in ["zh-CN", "en"] {
        let m = crate::chrome::i18n::Messages::for_locale(locale);
        let shown = crate::chrome::settings::sync_feedback::failure(&error.to_string(), m);
        assert_eq!(shown, m.text("cloudSync.provider.savedCredentialsUnavailable"));
        assert_ne!(shown, m.text("cloudSync.conflict.decryptFailed"));
    }
}

#[cfg(test)]
#[test]
fn saved_webdav_login_credentials_preserve_the_verified_endpoint() {
    for endpoint in [
        "https://example.invalid/dav",
        "http://127.0.0.1:8080/dav",
        "http://[::1]:8080/dav",
    ] {
        let login = DesktopLogin {
            drafts: json!({"webdav":{"endpoint":endpoint,"username":"alice","authType":"basic"}}),
            webdav_password: Some(zeroize::Zeroizing::new("fixture-password".into())),
            ..Default::default()
        };
        let restored = credentials(&login).unwrap();
        assert_eq!(restored.webdav_url, endpoint);
        assert_eq!(restored.webdav_username, "alice");
        assert_eq!(restored.webdav_password, "fixture-password");
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn shared_connections_preferences_and_disconnect_survive_reopen() {
    use crate::runtime::vault_runtime::desktop_tests::open;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    let vault = open(&root, &root);
    let mut settings = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    let before = settings.settings_modified();
    settings.update_settings(|s|{
        s.extras.insert("syncPrefs".into(),json!({"autoSyncEnabled":false,"autoSyncInterval":17,"syncStrategy":"preferCloud","chatHistory":true}));
    }).unwrap();
    assert_ne!(before, settings.settings_modified());
    let creds = SyncProviderCredentials {
        github_token: "fixture-pat".into(),
        github_gist_id: "lab1".into(),
        google_access_token: "fixture-google".into(),
        google_refresh_token: "fixture-refresh".into(),
        google_file_id: "lab2".into(),
        google_token_expires_at_ms: Some(123),
        onedrive_access_token: "fixture-drive".into(),
        onedrive_refresh_token: "fixture-rotate".into(),
        webdav_url: "https://example.invalid:8443/folder".into(),
        webdav_auth: WebDavAuthType::Token,
        webdav_token: "fixture-bearer".into(),
        webdav_allow_insecure: true,
        s3_endpoint: "https://store.invalid".into(),
        s3_bucket: "bucket".into(),
        s3_region: "west".into(),
        s3_access_key: "fixture-id".into(),
        s3_secret_key: "fixture-secret".into(),
        s3_session_token: "fixture-session".into(),
        s3_prefix: Some("lab".into()),
        ..Default::default()
    };
    for id in ["github", "google", "onedrive", "webdav", "s3"] {
        remember(&mut settings, &vault, id, &creds, Connection::default()).unwrap();
        let slot = list(&settings)[id].credential_slot.clone();
        let saved = vault
            .cloud_credentials::<SyncProviderCredentials>(&slot)
            .unwrap()
            .unwrap();
        match id {
            "github" => assert!(
                saved.github_token == creds.github_token
                    && saved.github_gist_id == creds.github_gist_id
            ),
            "google" => assert!(
                saved.google_refresh_token == creds.google_refresh_token
                    && saved.google_file_id == creds.google_file_id
                    && saved.google_token_expires_at_ms == Some(123)
            ),
            "onedrive" => assert!(saved.onedrive_refresh_token == creds.onedrive_refresh_token),
            "webdav" => assert!(
                saved.webdav_token == creds.webdav_token && saved.webdav_bearer_scope.is_some()
                    && saved.webdav_allow_insecure
            ),
            _ => assert!(
                saved.s3_session_token == creds.s3_session_token
                    && saved.s3_backup_key() == "lab/netcatty-vault.json"
            ),
        }
        disconnect(&mut settings, &vault, id).unwrap();
        assert!(
            save_connection(
                &mut settings,
                &vault,
                id,
                &creds,
                Connection::default(),
                Some(&slot)
            )
            .is_err()
        );
    }
    drop(vault);
    let mut reopened_vault = open(&root, &root);
    let reopened = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    assert!(list(&reopened).is_empty());
    assert!(!reopened.auto_sync_enabled());
    let p = &reopened.settings().extras["syncPrefs"];
    assert_eq!(p["autoSyncInterval"], 17);
    assert_eq!(p["syncStrategy"], "preferCloud");
    assert_eq!(p["chatHistory"], true);
    settings.update_settings(|s| {
        s.ai.global_permission_mode = "observer".into();
        s.ai.tool_integration_mode = "disabled".into();
        s.ai.command_blocklist = Some(vec!["fixture-blocked".into()]);
    }).unwrap();
    let incoming = json!({"hosts":[], "keys":[], "snippets":[], "syncedAt":1, "settings":{
        "theme":"light", "externalMcpEnabled":true,
        "external_mcp_stdio_profile":uuid::Uuid::new_v4().to_string(),
        "ai":{"globalPermissionMode":"auto","commandBlocklist":[],"toolIntegrationMode":"mcp","commandTimeout":71},
        "netcatty_ai_external_mcp_http":{"enabled":true,"allowCustomBind":true},
        "netcatty_ai_external_mcp_http_enabled_v1":true,
        "cloudProviderConnections":{"webdav":{"config":{"allowInsecure":true}}}
    }});
    let check = |timeout| {
        let imported = SettingsRuntime::open_in_dir(root.clone()).unwrap();
        assert_eq!(imported.settings().theme, "light");
        assert_eq!(imported.settings().ai.command_timeout, timeout);
        assert_eq!(imported.settings().ai.global_permission_mode, "observer");
        assert_eq!(imported.settings().ai.tool_integration_mode, "disabled");
        assert_eq!(imported.settings().ai.command_blocklist, Some(vec!["fixture-blocked".into()]));
        assert_eq!(imported.client_profile(), None);
        assert!(!imported.settings().external_mcp_enabled);
        assert!(!imported.http_preferences().enabled && !imported.http_preferences().allow_custom_bind);
        assert!(list(&imported).is_empty());
    };
    for timeout in [69, 70] {
        let mut wire = incoming["settings"].clone();
        wire["ai"]["commandTimeout"] = timeout.into();
        let payload = netcatty_domain::models::SyncPayload { raw_settings_json: Some(wire), ..Default::default() };
        let expected = reopened_vault.payload().clone();
        if timeout == 69 {
            reopened_vault.restore_empty_vault_if_chats_unchanged(payload, &expected).unwrap();
        } else {
            reopened_vault.replace_payload_if_chats_unchanged(payload, &expected).unwrap();
        }
        check(timeout);
    }
    reopened_vault.import_official_backup(&incoming.to_string(), None).unwrap();
    check(71);
    settings.update_settings(|s| {
        s.ai.global_permission_mode = "auto".into();
        s.ai.command_blocklist = Some(vec![]);
    }).unwrap();
    let local = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    assert_eq!(local.settings().ai.global_permission_mode, "auto");
    assert_eq!(local.settings().ai.command_blocklist, Some(vec![]));
    for protective in [false, true] {
        let mut payload = netcatty_domain::models::SyncPayload {
            raw_settings_json: Some(incoming["settings"].clone()), ..Default::default()
        };
        local.export_preferences(&mut payload, protective).unwrap();
        let wire = payload.raw_settings_json.unwrap();
        assert_eq!(wire["ai"]["commandTimeout"], 71);
        for key in ["globalPermissionMode", "commandBlocklist", "toolIntegrationMode"] {
            assert!(wire["ai"].get(key).is_none());
        }
        assert!(wire.get("external_mcp_stdio_profile").is_none());
        assert!(wire.get("netcatty_ai_external_mcp_http_enabled_v1").is_none());
    }
    assert!(!root.join("settings.json").exists());
}
