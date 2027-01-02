use super::*;
use crate::models::{MasterKeyConfig, SyncConstants, SyncStorageKeys as Keys};
use std::io::Read;
use zeroize::Zeroizing;

const PASSWORD: &str = "netcatty_cloud_sync_master_password_v1";

mod s3;

const MODE: &str = "netcatty_convergent_sync_config_v2";
const CHAT: &str = "netcatty_cloud_sync_ai_sessions_v1";
const PROVIDERS: [(&str, &str); 5] = [
    ("github", Keys::PROVIDER_GITHUB),
    ("google", Keys::PROVIDER_GOOGLE),
    ("onedrive", Keys::PROVIDER_ONEDRIVE),
    ("webdav", Keys::PROVIDER_WEBDAV),
    ("s3", Keys::PROVIDER_S3),
];
pub struct DesktopSync(pub(super) Arc<Desktop>);
#[derive(Default)]
pub struct Login {
    pub drafts: Value,
    pub oauth: Vec<DesktopOAuth>,
    pub webdav_password: Option<Zeroizing<String>>,
    pub webdav_allow_insecure: bool,
    pub s3: Option<crate::models::S3Config>,
}

fn open_secret(data: &Desktop, encoded: &str) -> Option<Zeroizing<String>> {
    data.fields
        .open_without_prompt(&format!("enc:v1:{encoded}"))
        .ok()
}

fn slot(id: &str, raw: &str) -> String {
    format!("desktop/{id}/{:x}", Sha256::digest(raw.as_bytes()))
}

impl DesktopSync {
    pub const WEBDAV_HTTP_RESTORE: &'static str =
        "Saved WebDAV login cannot be restored over non-loopback HTTP.";

    pub fn webdav_http_blocks_restore(url: &url::Url) -> bool {
        url.scheme() == "http" && !matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
    }

    pub fn at(root: &Path) -> Option<Self> {
        active(root).map(Self)
    }

    pub fn master(&self) -> Result<Option<MasterKeyConfig>, DomainError> {
        self.0
            .db
            .read(Keys::MASTER_KEY_CONFIG)?
            .as_deref()
            .map(config)
            .transpose()
    }

    pub fn state(&self) -> Result<Value, DomainError> {
        let mut state = self.object(Keys::SYNC_CONFIG)?;
        for (name, key) in [
            ("deviceId", Keys::DEVICE_ID),
            ("deviceName", Keys::DEVICE_NAME),
        ] {
            if let Some(raw) = self.0.db.read(key)? {
                state[name] = serde_json::from_str::<String>(&raw)
                    .map_err(|_| invalid())?
                    .into();
            }
        }
        let mode = self.object(MODE)?;
        state["paused"] = json!(mode["initialized"] == true && mode["enabled"] != true);
        state["syncStrategy"] = self.prefs()["syncStrategy"].clone();
        Ok(state)
    }

    pub fn save_state(
        &self,
        state: &Value,
        master: Option<&MasterKeyConfig>,
    ) -> Result<(), DomainError> {
        let mut updates = vec![];
        let mut cfg = self.object(Keys::SYNC_CONFIG)?;
        let mut mode = self.object(MODE)?;
        for k in [
            "localVersion",
            "localUpdatedAt",
            "remoteVersion",
            "remoteUpdatedAt",
        ] {
            if !state[k].is_null() {
                cfg[k] = state[k].clone();
            }
        }
        if mode["initialized"] == true {
            mode["enabled"] = json!(state["paused"] != true);
        }
        for (key, value) in [
            (Keys::DEVICE_ID, &state["deviceId"]),
            (Keys::DEVICE_NAME, &state["deviceName"]),
            (Keys::SYNC_CONFIG, &cfg),
            (MODE, &mode),
        ] {
            if value != &json!({}) && read(&self.0.db, key).as_ref() != Some(value) {
                updates.push((key, Some(value.to_string())));
            }
        }
        if self.master()?.as_ref() != master {
            updates.push((
                Keys::MASTER_KEY_CONFIG,
                master.map(|c| json!(c).to_string()),
            ));
        }
        if !updates.is_empty() {
            self.0.db.commit(&updates)?;
        }
        Ok(())
    }

    pub fn replica(&self) -> Result<Option<String>, DomainError> {
        if self.object(MODE)?["initialized"] != true {
            return Ok(None);
        }
        // An initialized replica cannot be treated as empty after a failed read.
        indexed_db::sync_blob(&self.0.root, Keys::CONVERGENT_REPLICA)?
            .map(Some)
            .ok_or(DomainError::DecryptionFailed)
    }

    pub fn save_replica(&self, encoded: Option<&str>, paused: bool) -> Result<(), DomainError> {
        let key = Keys::CONVERGENT_REPLICA;
        let mut mode = self.object(MODE)?;
        if encoded.is_none() && mode["initialized"] != true {
            return Ok(());
        }
        mode["initialized"] = encoded.is_some().into();
        mode["enabled"] = (encoded.is_some() && !paused).into();
        indexed_db::write_sync_blob(&self.0.root, key, encoded)?;
        self.0.db.commit(&[(MODE, Some(mode.to_string()))])
    }

    pub fn prefs(&self) -> Value {
        let db = &self.0.db;
        let mut p = preferences(db);
        if p["autoSyncEnabled"].is_null() {
            p["autoSyncEnabled"] = false.into();
        }
        p["chatHistory"] = json!(read(db, CHAT).is_some_and(|v| v["enabled"] == true));
        p["convergentEnabled"] = json!(read(db, MODE).is_some_and(|v| v["enabled"] == true));
        p
    }

    fn object(&self, key: &str) -> Result<Value, DomainError> {
        match self.0.db.read(key)? {
            Some(raw) => serde_json::from_str::<Value>(&raw)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(invalid),
            None => Ok(json!({})),
        }
    }

    pub(super) fn edit_prefs(
        &self,
        before: &Value,
        after: &Value,
        updates: &mut BTreeMap<String, Option<String>>,
    ) -> Result<(), DomainError> {
        let mut prefs = None;
        for (field, key) in [
            ("autoSyncEnabled", "autoSync"),
            ("autoSyncInterval", "interval"),
            ("syncStrategy", "syncStrategy"),
        ] {
            if before[field] != after[field] && !after[field].is_null() {
                if prefs.is_none() {
                    prefs = Some(self.object(Keys::SYNC_PREFERENCES)?);
                }
                prefs.as_mut().unwrap()[key] = after[field].clone();
            }
        }
        if let Some(p) = prefs {
            updates.insert(Keys::SYNC_PREFERENCES.into(), Some(p.to_string()));
        }
        if before["chatHistory"] != after["chatHistory"] && after["chatHistory"].is_boolean() {
            let mut chat = self.object(CHAT)?;
            chat["enabled"] = after["chatHistory"].clone();
            updates.insert(CHAT.into(), Some(chat.to_string()));
        }
        Ok(())
    }

    pub fn drafts(&self) -> Value {
        drafts(&self.0.db)
    }
    pub fn connections(&self) -> Vec<(&'static str, String, Value)> {
        let db = &self.0.db;
        let multi = read(db, MODE).is_some_and(|v| v["initialized"] == true);
        let mut rows = vec![];
        for (id, key) in PROVIDERS {
            let Some(raw) = db.read(key).ok().flatten() else {
                continue;
            };
            let Ok(mut row) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if row["provider"] != id
                || !matches!(
                    row["status"].as_str(),
                    Some("connected" | "syncing" | "error")
                )
                || !(row["config"].is_object() || row["tokens"].is_object())
            {
                continue;
            }
            row.as_object_mut()
                .unwrap()
                .retain(|k, _| matches!(k.as_str(), "account" | "lastSync" | "lastSyncVersion"));
            rows.push((id, slot(id, &raw), row));
            if !multi {
                break;
            }
        }
        rows
    }

    pub fn login(&self, expected: &str) -> Result<Login, DomainError> {
        let data = &self.0;
        let (id, key) = PROVIDERS
            .into_iter()
            .find(|(id, _)| Some(*id) == expected.split('/').nth(1))
            .ok_or_else(invalid)?;
        let raw = data.db.read(key)?.ok_or_else(invalid)?;
        if slot(id, &raw) != expected {
            return Err(invalid());
        }
        let row: Value = serde_json::from_str(&raw).map_err(|_| invalid())?;
        let mut login = Login {
            drafts: self.drafts(),
            ..Default::default()
        };
        match id {
            "s3" => login.s3 = s3::restore(&row, &login.drafts[id], |s| open_secret(data, s)),
            "webdav" => {
                login.webdav_password = webdav_field(&row, &login.drafts[id])?
                    .and_then(|s| open_secret(data, s))
                    .filter(|s| !s.is_empty() && !s.starts_with("enc:"));
                // The exception belongs to the verified local login, never a draft.
                login.webdav_allow_insecure = login.webdav_password.is_some()
                    && row["config"]["allowInsecure"] == true;
            }
            _ => login.oauth.extend(oauth(data, id, &row)),
        }
        Ok(login)
    }

    // An active transfer already has the secret. Verify it without restoring
    // credentials to the caller (in particular, never restore over HTTP).
    pub fn active_webdav_slot(&self, active: &Value) -> Option<String> {
        let raw = self.0.db.read(Keys::PROVIDER_WEBDAV).ok()??;
        let row: Value = serde_json::from_str(&raw).ok()?;
        if !webdav_was_connected(&row) || !same_webdav_connection(&row, active) {
            return None;
        }
        let field = if row["config"]["authType"] == "token" { "token" } else { "password" };
        let encoded = row["config"][field].as_str()?.strip_prefix("enc:v1:")?;
        let secret = open_secret(&self.0, encoded)?;
        (!secret.is_empty() && !secret.starts_with("enc:")
            && active["config"][field].as_str() == Some(secret.as_str()))
            .then(|| slot("webdav", &raw))
    }

    pub fn save_connection(
        &self,
        id: &str,
        expected: Option<&str>,
        next: Option<Value>,
    ) -> Result<(), DomainError> {
        static WRITER: Mutex<()> = Mutex::new(());
        let _guard = WRITER.lock().unwrap();
        let (_, key) = PROVIDERS
            .into_iter()
            .find(|(name, _)| *name == id)
            .ok_or_else(invalid)?;
        let raw = self.0.db.read(key)?;
        if expected.is_some_and(|s| raw.as_ref().is_none_or(|r| slot(id, r) != s)) {
            return Err(DomainError::SyncBlocked(
                "Cloud connection changed during synchronization".into(),
            ));
        }
        let Some(mut next) = next else {
            return self.0.db.commit(&[(key, None)]);
        };
        let mut row = self.object(key)?;
        let mut retained_credentials = BTreeMap::new();
        // A working server login does not prove this device can still open
        // the original local credential. Preserve unreadable ciphertext.
        if id == "webdav" {
            // A cached Mac key can still decrypt this session after Keychain loss.
            #[cfg(target_os = "macos")]
            self.0.fields.verify_key(false)?;
            // Recording a successful sync does not require sealing an unchanged login.
            let same_connection = expected.is_some() && same_webdav_connection(&row, &next);
            for field in ["password", "token"] {
                if let Some(old) = row["config"][field].as_str().filter(|s| s.starts_with("enc:")) {
                    let secret = Zeroizing::new(self.0.fields.open(old)?);
                    if same_connection
                        && !secret.is_empty()
                        && !secret.starts_with("enc:")
                        && next["config"][field].as_str() == Some(secret.as_str())
                    {
                        retained_credentials.insert(field, old.to_owned());
                    }
                }
            }
        }
        if expected.is_none() {
            row = json!({});
        }
        for (kind, fields) in [
            ("tokens", &["accessToken", "refreshToken"][..]),
            (
                "config",
                &["password", "token", "secretAccessKey", "sessionToken"][..],
            ),
        ] {
            if !next[kind].is_object() {
                continue;
            }
            for &field in fields {
                if let Some(value) = next[kind][field].as_str().filter(|s| !s.is_empty()) {
                    let sealed = match retained_credentials.remove(field) {
                        Some(saved) => saved,
                        None => self.0.fields.seal(value)?,
                    };
                    next[kind][field] = sealed.into();
                } else {
                    next[kind].as_object_mut().unwrap().remove(field);
                }
            }
        }
        row.as_object_mut().unwrap().remove("error");
        row.as_object_mut()
            .unwrap()
            .extend(next.as_object().ok_or_else(invalid)?.clone());
        row["status"] = "connected".into();
        row["provider"] = id.into();
        self.0.db.commit(&[(key, Some(row.to_string()))])
    }
}

impl SecretStore for DesktopSync {
    fn get_secret(&self, _: &str) -> Result<Option<String>, DomainError> {
        Ok(password(&self.0).map(|p| p.to_string()))
    }
    fn set_secret(&self, _: &str, value: &str) -> Result<(), DomainError> {
        let sealed = self.0.fields.seal(value)?;
        FileVaultStore::write_atomic(
            &self.0.root.join(PASSWORD),
            sealed
                .strip_prefix("enc:v1:")
                .ok_or_else(invalid)?
                .as_bytes(),
        )
    }
    fn delete_secret(&self, _: &str) -> Result<(), DomainError> {
        match fs::remove_file(self.0.root.join(PASSWORD)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(invalid()),
        }
    }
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
    let prefs = read(db, Keys::SYNC_PREFERENCES)
        .filter(Value::is_object)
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

fn same_webdav_connection(row: &Value, next: &Value) -> bool {
    let old = &row["config"];
    let new = &next["config"];
    // Token connections may omit the empty username emitted by the form.
    let unnamed = |v: &Value| v.is_null() || v == "";
    row["account"] == next["account"]
        && row["resourceId"] == next["resourceId"]
        && (old["allowInsecure"] == true) == (new["allowInsecure"] == true)
        && old["endpoint"] == new["endpoint"]
        && old["authType"] == new["authType"]
        && (old["username"] == new["username"]
            || (old["authType"] == "token" && unnamed(&old["username"]) && unnamed(&new["username"])))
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
fn webdav_field<'a>(row: &'a Value, draft: &Value) -> Result<Option<&'a str>, DomainError> {
    let cfg = &row["config"];
    let endpoint = draft["endpoint"].as_str().unwrap_or_default();
    let user = draft["username"].as_str().unwrap_or_default();
    let token = cfg["authType"] == "token";
    let Ok(url) = url::Url::parse(endpoint) else { return Ok(None) };
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    if DesktopSync::webdav_http_blocks_restore(&url) {
        return Err(DomainError::SyncBlocked(DesktopSync::WEBDAV_HTTP_RESTORE.into()));
    }
    if !webdav_was_connected(row)
        || row["resourceId"] != "/netcatty-vault.json"
        || row["account"]["id"] != host
        || row["account"]["name"]
            != (if user.is_empty() {
                host.to_owned()
            } else {
                format!("{user}@{host}")
            })
        || !matches!(url.scheme(), "https" | "http")
        || endpoint.contains('\\')
        || endpoint.trim() != endpoint
        || (!token && user.is_empty())
        || user.trim() != user
        || user.contains(':')
        || cfg["endpoint"] != endpoint
        || cfg["username"] != draft["username"]
        || cfg["authType"] != draft["authType"]
        || !matches!(cfg["authType"].as_str(), Some("basic" | "digest" | "token"))
    {
        return Ok(None);
    }
    Ok(cfg[if token { "token" } else { "password" }]
        .as_str()
        .and_then(|s| s.strip_prefix("enc:v1:"))
        .filter(|s| !s.is_empty() && s.len() <= 65536))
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
            assert!(webdav_field(&row, &draft).unwrap().is_some(), "{status}");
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
            assert!(webdav_field(&changed, &draft).unwrap().is_none(), "{path}");
        }
        row["config"]["endpoint"] = json!("http://example.invalid:8443/a");
        row["config"]["allowInsecure"] = true.into();
        assert!(matches!(webdav_field(&row, &row["config"]),
            Err(DomainError::SyncBlocked(reason)) if reason == DesktopSync::WEBDAV_HTTP_RESTORE));
        for host in ["127.0.0.1:8443", "[::1]:8443"] {
            let mut local = row.clone();
            local["config"]["endpoint"] = format!("http://{host}/a").into();
            local["account"] = json!({"id":host,"name":format!("alice@{host}")});
            assert_eq!(webdav_field(&local, &local["config"]).unwrap(), Some("YWJj"));
        }
        row["config"]["endpoint"] = draft["endpoint"].clone();
        row["config"]["allowInsecure"] = true.into();
        assert_eq!(webdav_field(&row, &draft).unwrap(), Some("YWJj"));
        row["account"]["name"] = json!("bob@example.invalid:8443");
        assert!(webdav_field(&row, &draft).unwrap().is_none());
        row["config"] =
            json!({"endpoint":draft["endpoint"],"authType":"token","token":"enc:v1:YWJj"});
        row["account"]["name"] = json!("example.invalid:8443");
        assert_eq!(webdav_field(&row, &row["config"]).unwrap(), Some("YWJj"));
        let mut active = row.clone();
        active["config"]["username"] = "".into();
        assert!(same_webdav_connection(&row, &active));
        active["config"]["username"] = "alice".into();
        assert!(!same_webdav_connection(&row, &active));
        row["config"]["token"] = json!("plaintext");
        assert!(webdav_field(&row, &row["config"]).unwrap().is_none());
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
