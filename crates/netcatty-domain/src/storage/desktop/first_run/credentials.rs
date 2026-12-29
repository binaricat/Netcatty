use super::*;
use crate::models::{HostAuthMethod, IdentityAuthMethod, KeyCategory, KeySource};
use std::collections::HashSet;
use zeroize::Zeroizing;

pub(super) mod recovery;
pub(super) use recovery::open_file_passphrases;

pub(in crate::storage::desktop) fn open_backup(root: &Path, blob: &[u8]) -> Result<Zeroizing<String>, DomainError> {
    let state = load(root)?;
    state.decrypt(blob).map(Zeroizing::new)
}

pub(super) fn validate(payload: &SyncPayload) -> Result<(), DomainError> {
    validate_checked(payload, false)
}

#[cfg(test)]
pub(super) fn validate_same_profile(payload: &SyncPayload) -> Result<(), DomainError> {
    validate_checked(payload, true)
}

fn valid_key(key: &crate::models::SshKey, same_profile: bool) -> bool {
    if !key.extras.is_empty() && (!same_profile || !key.extras.iter().all(|(k, v)| address_book::metadata(k, v))) {
        return false;
    }
    if key.source != KeySource::Reference {
        return !key.private_key.is_empty();
    }
    same_profile && key.category == KeyCategory::Key && key.private_key.is_empty()
        && key.file_path.as_deref().is_some_and(address_book::valid_reference_path)
}

fn validate_checked(payload: &SyncPayload, same_profile: bool) -> Result<(), DomainError> {
    let mut keys = HashSet::new();
    for key in &payload.keys {
        if key.id.trim().is_empty()
            || !keys.insert(key.id.as_str())
            || !valid_key(key, same_profile)
        {
            return Err(invalid());
        }
    }
    let mut identities = HashSet::new();
    for identity in &payload.identities {
        if identity.id.trim().is_empty()
            || !identities.insert(identity.id.as_str())
            || !identity.extras.is_empty()
            || identity
                .key_id
                .as_deref()
                .is_some_and(|id| !keys.contains(id))
            || (identity.auth_method != IdentityAuthMethod::Password && identity.key_id.is_none())
        {
            return Err(invalid());
        }
    }
    let hosts = payload.hosts.iter().map(|h| {
        (
            &h.identity_id,
            &h.telnet_identity_id,
            &h.identity_file_id,
            &h.identity_file_paths,
            h.auth_method,
        )
    });
    let groups = payload.group_configs.iter().map(|g| {
        (
            &g.identity_id,
            &g.telnet_identity_id,
            &g.identity_file_id,
            &g.identity_file_paths,
            g.auth_method,
        )
    });
    for (identity, telnet, key, paths, method) in hosts.chain(groups) {
        if [identity, telnet].into_iter().any(|v| {
            v.as_deref()
                .is_some_and(|id| !id.is_empty() && !identities.contains(id))
        }) || key
            .as_deref()
            .is_some_and(|id| !id.is_empty() && !keys.contains(id))
            || (matches!(
                method,
                Some(HostAuthMethod::Key | HostAuthMethod::Certificate)
            ) && key.as_deref().unwrap_or_default().is_empty()
                && identity.as_deref().unwrap_or_default().is_empty()
                && !(same_profile && method == Some(HostAuthMethod::Key)
                    && paths.as_ref().is_some_and(|v| !v.is_empty()
                        && v.iter().all(|p| address_book::valid_reference_path(p)))))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

// Only provider records, their selected model and web-search config are carried.
// External agent commands, executable definitions, and cloud sign-ins remain local.
pub(super) fn reprotect_ai(
    root: &Path, mut ai: Value, envelope: &mut SettingsDiskEnvelope, device: Option<&std::sync::Arc<Device>>,
    partial: &mut bool,
) -> Result<(), DomainError> {
    if ai.as_object().is_some_and(|map| map.is_empty()) { return Ok(()); }
    let device = device.ok_or_else(invalid)?;
    let source = recovery::SourceCache::new();
    recovery::filter_ai(root, &source, &mut ai, partial)?;
    let target = ProfileSecrets::new(device.clone(), "ai");
    let mut payload = SyncPayload::default();
    payload.raw_settings_json = Some(json!({"ai": ai}));
    super::super::backups::isolated::providers::reprotect(&mut payload, &SyncPayload::default(), &target, |blob| {
        source.get().and_then(Option::as_ref).ok_or_else(invalid)?.decrypt(blob).map(Zeroizing::new)
    })?;
    let incoming = payload.raw_settings_json.as_ref().and_then(|settings| settings.get("ai"))
        .and_then(Value::as_object).ok_or_else(invalid)?;
    // Keep the native security defaults and settings already seeded separately.
    let mut local = serde_json::to_value(&envelope.settings.ai).map_err(|_| invalid())?;
    let local = local.as_object_mut().ok_or_else(invalid)?;
    for &(_, field) in electron::AI {
        if let Some(value) = incoming.get(field) { local.insert(field.into(), value.clone()); }
    }
    envelope.settings.ai = serde_json::from_value(Value::Object(local.clone())).map_err(|_| invalid())?;
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
const COLLECTIONS: [&str; 5] = ["hosts", "groupConfigs", "keys", "identities", "proxyProfiles"];
const FIELDS: [&str; 6] = ["/password", "/telnetPassword", "/proxyConfig/password", "/config/password", "/privateKey", "/passphrase"];

fn paths(collection: &str) -> impl Iterator<Item = &'static str> {
    FIELDS.into_iter().chain((collection == "hosts").then_some("/totp/uri"))
}

fn check_totp(row: &Value) -> Result<(), DomainError> {
    use crate::totp::TotpEngine;
    let Some(config) = row.get("totp").filter(|v| !v.is_null()) else { return Ok(()) };
    let config: crate::models::HostTotpConfig = serde_json::from_value(config.clone()).map_err(|_| invalid())?;
    if !config.extras.is_empty() || !config.uri.starts_with("otpauth://totp/")
        || TotpEngine::parse_otpauth_uri(&config.uri).is_err()
    {
        return Err(invalid());
    }
    if let Some(pattern) = config.prompt_pattern.as_deref() {
        if !TotpEngine::valid_prompt_pattern(pattern) {
            if TotpEngine::unsupported_prompt_syntax(pattern) {
                return Err(DomainError::UnsupportedTotpPrompt);
            }
            return Err(invalid());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn open(root: &Path, doc: &mut Value, protected: bool) -> Result<(), DomainError> {
    let source = recovery::SourceCache::new();
    for name in COLLECTIONS {
        if let Some(rows) = doc["payload"].get_mut(name).and_then(Value::as_array_mut) {
            for row in rows {
                if !recovery::open_row(root, &source, protected, name, row)? {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(super) struct Source(Vec<u8>);

#[cfg(windows)]
fn load(root: &Path) -> Result<Source, DomainError> {
    use std::io::Read;
    let file = windows_io::open(&root.join("Local State")).map_err(|_| invalid())?;
    let mut state = Vec::new();
    file.take(4_194_305)
        .read_to_end(&mut state)
        .map_err(|_| invalid())?;
    if state.len() > 4_194_304 {
        return Err(invalid());
    }
    Ok(Source(state))
}

#[cfg(windows)]
impl Source {
    fn decrypt(&self, blob: &[u8]) -> Result<String, DomainError> {
        windows_io::decrypt_field(&self.0, blob).map_err(|_| invalid())
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Source {
    keys: Vec<Zeroizing<[u8; 16]>>,
}

#[cfg(target_os = "linux")]
impl Source {
    fn decrypt(&self, blob: &[u8]) -> Result<String, DomainError> {
        // v11 has no authentication tag. Never break a tie by lookup order.
        let mut matches = self.keys.iter().filter_map(|key| decrypt(key, blob).ok());
        let plain = matches.next().ok_or_else(unavailable)?;
        if matches.next().is_some() {
            return Err(unavailable());
        }
        Ok(plain)
    }
}

#[cfg(target_os = "linux")]
const CHROME_SAFE_STORAGE_SCHEMA: &str = "chrome_libsecret_os_crypt_password_v2";

#[cfg(target_os = "linux")]
fn derive_key(password: &[u8]) -> Zeroizing<[u8; 16]> {
    let mut key = Zeroizing::new([0; 16]);
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, b"saltysalt", 1, &mut *key);
    key
}

#[cfg(target_os = "linux")]
fn unavailable() -> DomainError {
    DomainError::SecretStore("Unlock the original Netcatty keyring or KWallet and retry.".into())
}

#[cfg(target_os = "linux")]
pub(in crate::storage::desktop) fn initialize_fresh() -> Result<(), DomainError> {
    use secret_service::{blocking::SecretService, EncryptionType};
    // Only the exclusive creator of a new profile may provision an item.
    // A failed read, an existing wallet or a locked collection is not consent.
    if !kwallet_passwords()?.is_empty() {
        return Ok(());
    }
    let service = SecretService::connect(EncryptionType::Dh).map_err(|_| unavailable())?;
    let attributes = [
        ("application", ELECTRON_NAME),
        ("xdg:schema", CHROME_SAFE_STORAGE_SCHEMA),
    ];
    let items = service.search_items(attributes.into()).map_err(|_| unavailable())?;
    if !items.locked.is_empty() || !items.unlocked.is_empty() {
        return Ok(());
    }
    let collection = service.get_default_collection().map_err(|_| unavailable())?;
    if collection.is_locked().map_err(|_| unavailable())? {
        return Err(unavailable());
    }
    let random = Zeroizing::new(rand::random::<[u8; 16]>());
    let password = Zeroizing::new(BASE64.encode(&*random));
    collection.create_item("Chromium Safe Storage", attributes.into(), password.as_bytes(), false, "text/plain")
        .map_err(|_| unavailable())?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(in crate::storage::desktop) fn profile_key() -> Result<Zeroizing<[u8; 16]>, DomainError> {
    // Never select a write key by trial decryption or by the display label
    // (libsecret labels Netcatty's own item "Chromium Safe Storage").
    std::thread::spawn(|| {
        let mut passwords = secret_service_passwords(&[ELECTRON_NAME])?;
        passwords.extend(kwallet_passwords()?);
        let [password] = passwords.as_slice() else { return Err(unavailable()) };
        Ok(derive_key(password))
    })
    .join()
    .map_err(|_| unavailable())?
}

#[cfg(target_os = "linux")]
fn load(_: &Path) -> Result<Source, DomainError> {
    // Electron on Linux stores its v11 safeStorage key in the desktop keyring.
    // Depending on the backend it lives under Netcatty's own entry or Chromium's
    // shared entry (KWallet keeps the latter in "Chromium Keys"). Collect every
    // candidate from this user's session; actual decryption selects the key.
    // The blocking D-Bus clients own their runtime. Never unlock or create a key here.
    let passwords = std::thread::spawn(|| {
        let mut passwords = secret_service_passwords(&[ELECTRON_NAME, "chromium"])?;
        passwords.extend(kwallet_passwords()?);
        Ok::<_, DomainError>(passwords)
    })
    .join()
    .map_err(|_| unavailable())??;
    if passwords.is_empty() {
        return Err(unavailable());
    }
    let mut keys: Vec<Zeroizing<[u8; 16]>> = Vec::new();
    for password in passwords {
        let key = derive_key(&password);
        if !keys.iter().any(|existing| **existing == *key) {
            keys.push(key);
        }
    }
    Ok(Source { keys })
}

#[cfg(target_os = "linux")]
fn secret_service_passwords(applications: &[&str]) -> Result<Vec<Zeroizing<Vec<u8>>>, DomainError> {
    use secret_service::{EncryptionType, blocking::SecretService};
    use zbus::blocking::{Connection, fdo::DBusProxy};
    const SERVICE: &str = "org.freedesktop.secrets";
    let connection = Connection::session().map_err(|_| unavailable())?;
    let bus = DBusProxy::new(&connection).map_err(|_| unavailable())?;
    let name = SERVICE.try_into().map_err(|_| unavailable())?;
    // Only a genuinely absent backend contributes no candidates. Session setup
    // errors must not turn a partial lookup into a successful migration.
    if !bus.name_has_owner(name).map_err(|_| unavailable())?
        && !bus.list_activatable_names().map_err(|_| unavailable())?
            .iter().any(|name| name.as_str() == SERVICE)
    {
        return Ok(Vec::new());
    }
    let service = SecretService::connect_with_existing(EncryptionType::Dh, connection)
        .map_err(|_| unavailable())?;
    let mut passwords = Vec::new();
    for &application in applications {
        let expected = [
            ("application", application),
            ("xdg:schema", CHROME_SAFE_STORAGE_SCHEMA),
        ];
        // Dropping a match could make an unrelated fallback look unique.
        let items = service.search_items(expected.into()).map_err(|_| unavailable())?;
        if !items.locked.is_empty() {
            return Err(unavailable());
        }
        for item in items.unlocked {
            if item.is_locked().unwrap_or(true) {
                return Err(unavailable());
            }
            let attributes = item.get_attributes().map_err(|_| unavailable())?;
            if !expected.iter().all(|(name, value)| {
                attributes.get(*name).map(String::as_str) == Some(*value)
            }) {
                return Err(unavailable());
            }
            let password = Zeroizing::new(item.get_secret().map_err(|_| unavailable())?);
            if password.is_empty() {
                return Err(unavailable());
            }
            passwords.push(password);
        }
    }
    Ok(passwords)
}

#[cfg(target_os = "linux")]
fn kwallet_passwords() -> Result<Vec<Zeroizing<Vec<u8>>>, DomainError> {
    use zbus::blocking::{Connection, Proxy, fdo::DBusProxy};
    const APP: &str = ELECTRON_NAME;
    const ENTRIES: [(&str, &str); 2] = [
        ("netcatty Keys", "netcatty Safe Storage"),
        ("Chromium Keys", "Chromium Safe Storage"),
    ];
    let connection = Connection::session().map_err(|_| unavailable())?;
    let bus = DBusProxy::new(&connection).map_err(|_| unavailable())?;
    let mut passwords = Vec::new();
    for (service, path) in [
        ("org.kde.kwalletd6", "/modules/kwalletd6"),
        ("org.kde.kwalletd5", "/modules/kwalletd5"),
    ] {
        // A stopped, activatable wallet may still hold the original entry.
        // Never start it implicitly, even if its owner exits between calls.
        let name = zbus::names::BusName::try_from(service).map_err(|_| unavailable())?;
        if !bus.name_has_owner(name.clone()).map_err(|_| unavailable())? {
            if bus.list_activatable_names().map_err(|_| unavailable())?
                .iter().any(|candidate| candidate.as_str() == service)
            {
                // A D-Bus service file can be installed on GNOME without a
                // wallet ever having existed. KWallet 5/6 store their wallets
                // under GenericDataLocation/kwalletd. Only a missing directory
                // rules this backend out; even a dangling link is inconclusive.
                let wallets = dirs::data_dir().ok_or_else(unavailable)?.join("kwalletd");
                if !matches!(wallets.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                    return Err(unavailable());
                }
            }
            continue;
        }
        let owner = bus.get_name_owner(name).map_err(|_| unavailable())?;
        let proxy = Proxy::new(&connection, owner.as_str(), path, "org.kde.KWallet")
            .map_err(|_| unavailable())?;
        let mut seen = HashSet::new();
        for method in ["networkWallet", "localWallet"] {
            let wallet: String = proxy.call(method, &()).map_err(|_| unavailable())?;
            if wallet.is_empty() || !seen.insert(wallet.clone()) {
                continue;
            }
            if !proxy.call::<_, _, bool>("isOpen", &(wallet.as_str(),)).map_err(|_| unavailable())? {
                // KWallet can rule out entries without unlocking. A locked wallet
                // that may contain a match makes the other candidates inconclusive.
                for (folder, entry) in ENTRIES {
                    let absent: bool = proxy.call("keyDoesNotExist", &(wallet.as_str(), folder, entry))
                        .map_err(|_| unavailable())?;
                    if !absent {
                        return Err(unavailable());
                    }
                }
                continue;
            }
            let handle: i32 = proxy.call("open", &(wallet.as_str(), 0i64, APP))
                .map_err(|_| unavailable())?;
            if handle < 0 { return Err(unavailable()); }
            // Close the handle even if a known entry is unreadable. Never select
            // a fallback from an incomplete set of entries in an open wallet.
            let result = ENTRIES.into_iter().try_for_each(|(folder, entry)| {
                let args = (handle, folder, entry, APP);
                // Electron writes a Password, whose raw entry is a serialized QString.
                let value = match proxy.call::<_, _, i32>("entryType", &args) {
                    Ok(0) => return Ok(()), // Unknown: no entry at this path.
                    Ok(1) => proxy.call::<_, _, String>("readPassword", &args).map(String::into_bytes),
                    Ok(2) => proxy.call::<_, _, Vec<u8>>("readEntry", &args),
                    _ => return Err(unavailable()),
                }.map_err(|_| unavailable())?;
                if value.is_empty() {
                    return Err(unavailable());
                }
                passwords.push(Zeroizing::new(value));
                Ok(())
            });
            let _ = proxy.call::<_, _, i32>("close", &(handle, false, APP));
            result?;
        }
    }
    Ok(passwords)
}

#[cfg(target_os = "linux")]
pub(super) fn seal(doc: &mut Value) -> Result<(), DomainError> {
    // Downgrade export targets Electron's dedicated libsecret item only.
    seal_with(doc, || {
        std::thread::spawn(|| {
            let passwords = secret_service_passwords(&[ELECTRON_NAME])?;
            let [password] = passwords.as_slice() else { return Err(unavailable()) };
            Ok(derive_key(password))
        })
        .join()
        .map_err(|_| unavailable())?
    })
}

#[cfg(target_os = "linux")]
pub(super) fn seal_with(
    doc: &mut Value,
    mut load_key: impl FnMut() -> Result<Zeroizing<[u8; 16]>, DomainError>,
) -> Result<(), DomainError> {
    let mut cached: Option<Zeroizing<[u8; 16]>> = None;
    for field in COLLECTIONS {
        for row in doc[field].as_array_mut().ok_or_else(invalid)? {
            if field == "hosts" { check_totp(row)?; }
            for path in paths(field) {
                let Some(value) = row.pointer_mut(path) else { continue };
                if value.is_null() { continue; }
                let text = value.as_str().ok_or_else(invalid)?;
                if text.is_empty() { continue; }
                if text.starts_with("enc:") { return Err(invalid()); }
                if cached.is_none() {
                    cached = Some(load_key()?);
                }
                let key = cached.as_ref().ok_or_else(invalid)?;
                *value = encrypt(key, text)?.into();
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(in crate::storage::desktop) fn encrypt(key: &[u8; 16], text: &str) -> Result<String, DomainError> {
    use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
    let mut bytes = Zeroizing::new(vec![0; text.len() + 16]);
    let encrypted = cbc::Encryptor::<aes::Aes128>::new(key.into(), (&[b' '; 16]).into())
        .encrypt_padded_b2b_mut::<Pkcs7>(text.as_bytes(), &mut bytes).map_err(|_| invalid())?;
    let blob = [b"v11".as_slice(), encrypted].concat();
    if Zeroizing::new(decrypt(key, &blob)?).as_str() != text { return Err(invalid()); }
    Ok(format!("enc:v1:{}", BASE64.encode(blob)))
}

#[cfg(target_os = "linux")]
pub(in crate::storage::desktop) fn decrypt(key: &[u8; 16], blob: &[u8]) -> Result<String, DomainError> {
    use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
    let mut bytes = Zeroizing::new(blob.strip_prefix(b"v11").ok_or_else(invalid)?.to_vec());
    let plain = cbc::Decryptor::<aes::Aes128>::new(key.into(), (&[b' '; 16]).into())
        .decrypt_padded_mut::<Pkcs7>(&mut bytes)
        .map_err(|_| invalid())?;
    std::str::from_utf8(plain)
        .map(str::to_owned)
        .map_err(|_| invalid())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn linux_import_accepts_the_key_that_decrypts_the_profile() {
        let mut doc = json!({
            "hosts": [{"password": "correct horse"}],
            "groupConfigs": [],
            "keys": [],
            "identities": [],
            "proxyProfiles": [{"config": {"password": "battery staple"}}]
        });
        seal_with(&mut doc, || Ok(derive_key(b"chromium-shared-key"))).unwrap();
        let encrypted = doc["hosts"][0]["password"].as_str().unwrap();
        assert!(encrypted.starts_with("enc:v1:"));
        let blob = BASE64
            .decode(encrypted.strip_prefix("enc:v1:").unwrap())
            .unwrap();
        let source = Source {
            keys: vec![
                derive_key(b"netcatty-only-key"),
                derive_key(b"chromium-shared-key"),
            ],
        };
        assert_eq!(source.decrypt(&blob).unwrap(), "correct horse");
        let wrong = Source {
            keys: vec![derive_key(b"netcatty-only-key")],
        };
        assert!(wrong.decrypt(&blob).is_err());

        // Both distinct candidates decode this synthetic field. Refuse either order.
        let mut ambiguous = json!({"hosts":[{"password":"correct horse"}], "groupConfigs":[],
            "keys":[], "identities":[], "proxyProfiles":[]});
        let key = derive_key(b"AAECAwQFBgcICQoLDA0ODw==");
        seal_with(&mut ambiguous, || Ok(key.clone())).unwrap();
        let blob = BASE64.decode(&ambiguous["hosts"][0]["password"].as_str().unwrap()[7..]).unwrap();
        let other = derive_key(b"JbpCkLW5OWvDfE54SNJN5Q==");
        assert!(decrypt(&other, &blob).is_ok());
        let mut source = Source { keys: vec![key, other] };
        assert!(source.decrypt(&blob).is_err());
        source.keys.reverse();
        assert!(source.decrypt(&blob).is_err());
    }
}
