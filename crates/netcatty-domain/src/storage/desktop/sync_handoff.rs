//! Read only the installed desktop's sync gate and built-in logins. Never import a
//! remote revision, merge base or a credential from an exported vault.
use super::*;
use crate::models::{MasterKeyConfig, SyncConstants, SyncStorageKeys as Keys};
use std::io::Read;
use zeroize::Zeroizing;

const PASSWORD: &str = "netcatty_cloud_sync_master_password_v1";

pub struct DesktopSync {
    pub config: MasterKeyConfig,
    pub preferences: Value,
    pub drafts: Value,
    pub password: Option<Zeroizing<String>>,
    pub webdav_password: Option<Zeroizing<String>>,
    pub oauth: Vec<DesktopOAuth>,
    pub device_name: Option<String>,
    pub replica: Option<(bool, Vec<String>)>,
}

pub struct DesktopOAuth {
    pub provider: &'static str,
    pub account: String,
    pub resource: String,
    pub access: Zeroizing<String>,
    pub refresh: Zeroizing<String>,
    pub expires: Option<i64>,
}

fn oauth(data: &Desktop, provider: &'static str, row: &Value) -> Option<DesktopOAuth> {
    let tokens = &row["tokens"];
    let account = &row["account"];
    if row["provider"] != provider
        || !matches!(
            row["status"].as_str(),
            Some("connected" | "syncing" | "error")
        )
        || !tokens["tokenType"].as_str()?.eq_ignore_ascii_case("bearer")
    {
        return None;
    }
    let open = |field: &str| {
        let text = tokens[field].as_str()?.strip_prefix("enc:v1:")?;
        if text.len() > 65536 {
            return None;
        }
        open_secret(data, text)
            .filter(|s| !s.is_empty() && !s.starts_with("enc:") && !s.contains(char::is_control))
    };
    let id = account["id"].as_str()?.trim();
    let resource = row["resourceId"].as_str().unwrap_or_default();
    if id.is_empty()
        || !resource
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'!'))
    {
        return None;
    }
    Some(DesktopOAuth {
        provider,
        account: account["email"]
            .as_str()
            .or_else(|| account["name"].as_str())
            .unwrap_or(id)
            .to_owned(),
        resource: resource.into(),
        access: open("accessToken")?,
        refresh: open("refreshToken").unwrap_or_default(),
        expires: tokens["expiresAt"].as_i64(),
    })
}

fn config(raw: &str) -> Result<MasterKeyConfig, DomainError> {
    let key: MasterKeyConfig = serde_json::from_str(raw).map_err(|_| invalid())?;
    let iterations = key.kdf_iterations.unwrap_or_default();
    if !BASE64.decode(&key.salt).is_ok_and(|v| v.len() == 32)
        || !BASE64
            .decode(&key.verification_hash)
            .is_ok_and(|v| v.len() == 32)
        || !match key.kdf.as_str() {
            SyncConstants::KDF_PBKDF2 => iterations <= 2_000_000,
            SyncConstants::KDF_ARGON2ID => iterations <= 32,
            _ => false,
        }
    {
        return Err(invalid());
    }
    Ok(key)
}

fn read(db: &Db, key: &str) -> Option<Value> {
    serde_json::from_str(&db.read(key).ok()??).ok()
}

fn preferences(db: &Db) -> Value {
    // Electron coalesces whole objects. A stale legacy autoSync must not
    // override the default-off setting of a partial split preference object.
    let prefs = read(db, Keys::SYNC_PREFERENCES)
        .filter(Value::is_object)
        .or_else(|| read(db, Keys::SYNC_CONFIG))
        .unwrap_or_default();
    let get = |k: &str| &prefs[k];
    let mut result = json!({});
    if let Some(auto) = get("autoSync").as_bool() {
        result["autoSyncEnabled"] = auto.into();
    }
    if let Some(n) = get("interval").as_u64() {
        result["autoSyncInterval"] = n.clamp(1, 60).into();
    }
    if let Some(strategy @ ("smartMerge" | "smartMergePreserve" | "preferCloud" | "preferLocal")) =
        get("syncStrategy").as_str()
    {
        result["syncStrategy"] = strategy.into();
    }
    result
}

// Electron saves the row before resetting `syncing` to `connected`. Its
// isProviderReadyForSync also keeps `error` with retained connection data.
fn webdav_was_connected(row: &Value) -> bool {
    row["provider"] == "webdav"
        && row["config"].is_object()
        && matches!(
            row["status"].as_str(),
            Some("connected" | "syncing" | "error")
        )
}

fn drafts(db: &Db) -> Value {
    let mut drafts = json!({});
    for (name, key, fields) in [
        (
            "webdav",
            Keys::PROVIDER_WEBDAV,
            &["endpoint", "authType", "username"][..],
        ),
        (
            "s3",
            Keys::PROVIDER_S3,
            &["endpoint", "bucket", "region", "prefix"][..],
        ),
    ] {
        let Some(row) = read(db, key).filter(|v| v["provider"] == name) else {
            continue;
        };
        for field in fields {
            let Some(text) = row["config"][*field].as_str().filter(|s| {
                s.len() <= 2048 && !s.starts_with("enc:") && !s.contains(char::is_control)
            }) else {
                continue;
            };
            if *field == "endpoint"
                && !url::Url::parse(text).is_ok_and(|u| {
                    matches!(u.scheme(), "https" | "http")
                        && u.username().is_empty()
                        && u.password().is_none()
                        && u.query().is_none()
                        && u.fragment().is_none()
                })
            {
                continue;
            }
            drafts[name][*field] = text.into();
        }
        if webdav_was_connected(&row) {
            drafts[name]["wasConnected"] = true.into();
        }
        if name == "s3" && row["config"]["forcePathStyle"] == true {
            drafts[name]["forcePathStyle"] = true.into();
        }
    }
    drafts
}

// Electron's password ciphertext does not contain the destination. Require the
// original connection, including the account label produced by WebDAVAdapter.
fn webdav_field<'a>(row: &'a Value, draft: &Value) -> Option<&'a str> {
    let cfg = &row["config"];
    let endpoint = draft["endpoint"].as_str()?;
    let user = draft["username"].as_str().unwrap_or_default();
    let token = cfg["authType"] == "token";
    let url = url::Url::parse(endpoint).ok()?;
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    let secure = url.scheme() == "https"
        || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]")));
    if !webdav_was_connected(row)
        || row["resourceId"] != "/netcatty-vault.json"
        || row["account"]["id"] != host
        || row["account"]["name"]
            != (if user.is_empty() {
                host.to_owned()
            } else {
                format!("{user}@{host}")
            })
        || !secure
        || endpoint.contains('\\')
        || endpoint.trim() != endpoint
        || (!token && user.is_empty())
        || user.trim() != user
        || user.contains(':')
        || cfg["endpoint"] != endpoint
        || cfg["username"] != draft["username"]
        || cfg["authType"] != draft["authType"]
        || !matches!(cfg["authType"].as_str(), Some("basic" | "digest" | "token"))
        || !matches!(cfg.get("allowInsecure"), None | Some(Value::Bool(false)))
    {
        return None;
    }
    cfg[if token { "token" } else { "password" }]
        .as_str()?
        .strip_prefix("enc:v1:")
        .filter(|s| !s.is_empty() && s.len() <= 65536)
}

fn password(data: &Desktop) -> Option<Zeroizing<String>> {
    let mut encoded = String::new();
    indexed_db::open(&data.root.join(PASSWORD))
        .ok()?
        .take(65537)
        .read_to_string(&mut encoded)
        .ok()?;
    if encoded.len() > 65536 {
        return None;
    }
    open_secret(data, &encoded)
}

fn open_secret(data: &Desktop, encoded: &str) -> Option<Zeroizing<String>> {
    #[cfg(target_os = "macos")]
    {
        let sealed = format!("enc:v1:{encoded}");
        data.fields.open_without_prompt(&sealed).ok()
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        let blob = BASE64.decode(encoded).ok()?;
        first_run::open_sync_password(&data.root, &blob).ok()
    }
}

impl DesktopSync {
    /// Call from the application-lock-checked restore worker only. None is a
    /// confirmed absence; errors must not expose the new-key form.
    pub fn load(
        local: &Path,
        verifier: Option<&crate::crypto::AppLockVerifier>,
        source: Option<[u8; 32]>,
        receipts: &Value,
        hosts: &[String],
        credentials: bool,
    ) -> Result<Option<Self>, DomainError> {
        if crate::profile_directory::profile_directory().as_deref() != Some(local) {
            return Err(invalid());
        }
        #[cfg(target_os = "macos")]
        let Some(data) = active(local) else {
            return Ok(None);
        };
        #[cfg(any(windows, target_os = "linux"))]
        let data = {
            let root = first_run::electron_root().ok_or_else(invalid)?;
            if !root
                .join("Local Storage/leveldb")
                .try_exists()
                .map_err(|_| invalid())?
            {
                return if source.is_none()
                    && !root.join(PASSWORD).try_exists().map_err(|_| invalid())?
                {
                    Ok(None)
                } else {
                    Err(invalid())
                };
            }
            Desktop {
                db: Db::open(&root)?,
                root,
                #[cfg(target_os = "linux")]
                lock_deadline: None,
            }
        };
        check_vault_apply(data.db.read(APPLY_IN_PROGRESS)?)?;
        let Some(raw) = data.db.read(Keys::MASTER_KEY_CONFIG)? else {
            return if source.is_none()
                && !data
                    .root
                    .join(PASSWORD)
                    .try_exists()
                    .map_err(|_| invalid())?
            {
                Ok(None)
            } else {
                Err(invalid())
            };
        };
        let config = config(&raw)?;
        let lock = browser::lock_record(&data.root)?;
        #[cfg(target_os = "macos")]
        let trusted = {
            let _ = (hosts, receipts);
            lock["enabled"] == false
                || (lock["enabled"] == true
                    && verifier.is_some_and(|v| json!(v) == lock["passwordVerifier"]))
        };
        #[cfg(any(windows, target_os = "linux"))]
        let trusted = {
            if lock["enabled"] != false
                && Some(&FileVaultStore::import_verifier(&lock)?) != verifier
            {
                return Err(invalid());
            }
            // 2.0.0 consumed its first-window receipt. Require a matching
            // imported host ID before using remembered credentials there.
            if let Some(hash) = source {
                if hash != backup_codec::digest(raw.as_bytes()) {
                    return Err(invalid());
                }
                true
            } else {
                let ids: std::collections::HashSet<_> = hosts.iter().map(String::as_str).collect();
                read(&data.db, "netcatty_hosts_v1")
                    .and_then(|v| {
                        v.as_array().map(|rows| {
                            rows.iter().any(|r| {
                                r["id"]
                                    .as_str()
                                    .is_some_and(|id| !id.is_empty() && ids.contains(id))
                            })
                        })
                    })
                    .unwrap_or(false)
            }
        };
        let trusted = trusted && credentials;
        let password = trusted
            .then(|| password(&data))
            .flatten()
            .filter(|p| !p.is_empty());
        let drafts = drafts(&data.db);
        let mut preferences = preferences(&data.db);
        let mut oauth_rows = Vec::new();
        let mut replica = None;
        let mut legacy_selected = false;
        // The initialized flag protects causal history even without a remembered key.
        let mode = read(&data.db, "netcatty_convergent_sync_config_v2").unwrap_or_default();
        if mode["initialized"] == true {
            let key = "netcatty_convergent_sync_replica_v2";
            // Either mirror may be newer. Keep the pending replica fence if
            // we cannot establish which copies exist or safely compare them.
            let local = data.db.read(key).map_err(|_| ()).and_then(|raw| {
                raw.map(|s| serde_json::from_str::<String>(&s).map_err(|_| ())).transpose()
            });
            // Omit only confirmed absences. An empty ciphertext records an
            // unreadable slot without discarding its independently usable peer
            // or persisting arbitrary malformed input in the native profile.
            let copies = [local, indexed_db::sync_blob(&data.root, key)]
                .into_iter()
                .filter_map(Result::transpose)
                .map(|copy| copy.ok().filter(|s| BASE64.decode(s).is_ok_and(|b| b.len() >= 28)).unwrap_or_default())
                .collect();
            replica = Some((mode["enabled"] == true, copies));
        }
        if password.is_some() {
            if let Some(enabled) = read(&data.db, "netcatty_cloud_sync_ai_sessions_v1")
                .and_then(|v| v["enabled"].as_bool())
            {
                preferences["chatHistory"] = enabled.into();
            }
            // Match enforceLegacySingleProviderConnected even if the first
            // selected login cannot be opened. Never activate its fallback.
            for (name, key) in [
                ("github", Keys::PROVIDER_GITHUB),
                ("google", Keys::PROVIDER_GOOGLE),
                ("onedrive", Keys::PROVIDER_ONEDRIVE),
            ] {
                let Some(raw) = data.db.read(key).ok().flatten() else {
                    continue;
                };
                let Ok(row) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                if row["tokens"].is_null() {
                    continue;
                }
                if replica.is_none() && legacy_selected {
                    break;
                }
                legacy_selected = replica.is_none();
                #[cfg(any(windows, target_os = "linux"))]
                if receipts["oauth"].is_object()
                    && receipts["oauth"][name] != json!(backup_codec::digest(raw.as_bytes()))
                {
                    continue;
                }
                if let Some(login) = oauth(&data, name, &row) {
                    oauth_rows.push(login);
                }
            }
        }
        let webdav_password = password
            .as_ref()
            .filter(|_| !legacy_selected)
            .and_then(|_| {
                let raw = data.db.read(Keys::PROVIDER_WEBDAV).ok()??;
                // RC3 pinned the master configuration and destination draft but
                // did not hash the WebDAV row. Never ignore a newer receipt.
                #[cfg(any(windows, target_os = "linux"))]
                if if receipts["webdav"].is_null() {
                    source.is_some() && !receipts["drafts"]["webdav"].is_object()
                } else {
                    receipts["webdav"] != json!(backup_codec::digest(raw.as_bytes()))
                }
                {
                    return None;
                }
                let row = serde_json::from_str(&raw).ok()?;
                open_secret(&data, webdav_field(&row, &drafts["webdav"])?)
                    .filter(|p| !p.is_empty() && !p.starts_with("enc:"))
            });
        if browser::lock_record(&data.root)? != lock {
            return Err(invalid());
        }
        Ok(Some(Self {
            config,
            preferences,
            device_name: read(&data.db, Keys::DEVICE_NAME)
                .and_then(|v| v.as_str().map(str::to_owned))
                .filter(|s| !s.trim().is_empty() && !s.contains(char::is_control)),
            oauth: oauth_rows,
            replica,
            drafts,
            password,
            webdav_password,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webdav_requires_the_original_connected_account_and_resource() {
        let draft = json!({"endpoint":"https://example.invalid:8443/a","authType":"basic","username":"alice"});
        let mut row = json!({
            "provider":"webdav", "status":"connected", "resourceId":"/netcatty-vault.json",
            "account":{"id":"example.invalid:8443","name":"alice@example.invalid:8443"},
            "config": draft
        });
        row["config"]["password"] = json!("enc:v1:YWJj");
        for status in ["connected", "error", "syncing"] {
            row["status"] = json!(status);
            assert!(webdav_field(&row, &draft).is_some(), "{status}");
        }
        for (path, value) in [
            ("/status", json!("disconnected")),
            ("/status", json!("connecting")),
            ("/status", json!("unknown")),
            ("/status", Value::Null),
            ("/config", Value::Null),
            ("/resourceId", json!("/other")),
            ("/account/name", json!("bob@example.invalid:8443")),
            ("/account/id", json!("example.invalid")),
            ("/config/endpoint", json!("https://example.invalid:8443/b")),
            ("/config/password", json!("plaintext")),
            ("/config/authType", json!("token")),
        ] {
            let mut changed = row.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(webdav_field(&changed, &draft).is_none(), "{path}");
        }
        row["config"]["endpoint"] = json!("http://example.invalid:8443/a");
        assert!(webdav_field(&row, &row["config"]).is_none());
        row["config"]["endpoint"] = draft["endpoint"].clone();
        row["config"]["allowInsecure"] = true.into();
        assert!(webdav_field(&row, &draft).is_none());
        row["config"] = json!({"endpoint":draft["endpoint"],"authType":"token","token":"enc:v1:YWJj"});
        row["account"]["name"] = json!("example.invalid:8443");
        assert_eq!(webdav_field(&row, &row["config"]), Some("YWJj"));
        row["config"]["token"] = json!("plaintext");
        assert!(webdav_field(&row, &row["config"]).is_none());
    }

    #[test]
    fn only_the_gate_and_non_secret_provider_fields_survive() {
        let root = std::env::temp_dir().join(format!("netcatty-sync-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        db::install_fixture(
            &root,
            &[
                (
                    Keys::SYNC_PREFERENCES,
                    r#"{"autoSync":false,"syncStrategy":"preferCloud"}"#,
                ),
                (
                    Keys::SYNC_CONFIG,
                    r#"{"autoSync":true,"interval":17,"localVersion":9000}"#,
                ),
                (
                    Keys::PROVIDER_WEBDAV,
                    r#"{"provider":"webdav","status":"syncing","config":{"endpoint":"https://example.invalid/dav","username":"alice","password":"never-copy","allowInsecure":true}}"#,
                ),
                (
                    Keys::PROVIDER_S3,
                    r#"{"provider":"s3","config":{"endpoint":"https://example.invalid/?token=private","secretAccessKey":"secret","bucket":"test"}}"#,
                ),
            ],
        );
        let db = Db::open(&root).unwrap();
        assert_eq!(
            preferences(&db),
            json!({"autoSyncEnabled":false,"syncStrategy":"preferCloud"})
        );
        assert_eq!(
            drafts(&db),
            json!({"webdav":{"endpoint":"https://example.invalid/dav","username":"alice","wasConnected":true},"s3":{"bucket":"test"}})
        );
        let mut raw = json!({"kdf":"PBKDF2","salt":BASE64.encode([2;32]),"verificationHash":BASE64.encode([3;32]),"createdAt":123,"unknown":true});
        assert!(config(&raw.to_string()).is_ok());
        raw["kdfIterations"] = u32::MAX.into();
        assert!(config(&raw.to_string()).is_err());
        assert!(config("{}").is_err());
        drop(db);
        fs::remove_dir_all(root).unwrap();
    }
}
