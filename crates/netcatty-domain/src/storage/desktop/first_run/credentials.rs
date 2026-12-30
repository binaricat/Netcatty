use super::*;
use std::collections::HashSet;
use zeroize::Zeroizing;

#[cfg(all(test, target_os = "linux"))]
mod kwallet;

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
    std::thread::spawn(|| existing_key()?.ok_or_else(unavailable))
        .join().map_err(|_| unavailable())?
}

#[cfg(target_os = "linux")]
fn existing_key() -> Result<Option<Zeroizing<[u8; 16]>>, DomainError> {
    // Never select a write key by trial decryption or by the display label
    // (libsecret labels Netcatty's own item "Chromium Safe Storage").
    let mut passwords = secret_service_passwords(&[ELECTRON_NAME])?;
    passwords.extend(kwallet_passwords()?);
    match passwords.as_slice() {
        [] => Ok(None),
        [password] => Ok(Some(derive_key(password))),
        _ => Err(unavailable()),
    }
}

#[cfg(target_os = "linux")]
pub(in crate::storage::desktop) fn protection_ready(fresh: bool) -> Result<bool, DomainError> {
    use secret_service::{blocking::SecretService, EncryptionType};
    if existing_key()?.is_some() {
        return Ok(true);
    }
    // Only an unclaimed new profile can use an empty, unlocked keyring.
    // Actual writes still repeat all first-key checks and reads require a key.
    if !fresh {
        return Ok(false);
    }
    let service = SecretService::connect(EncryptionType::Dh).map_err(|_| unavailable())?;
    let collection = service.get_default_collection().map_err(|_| unavailable())?;
    Ok(!collection.is_locked().map_err(|_| unavailable())?)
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
