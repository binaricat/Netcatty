//! Device-bound field protection. A single random profile key lives in the OS
//! credential store. Only opaque IDs and authenticated ciphertext go on disk.
use super::*;
use aes_gcm::aead::Payload;
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use zeroize::Zeroizing;

type Key = Zeroizing<[u8; 32]>;
const PREFIX: &str = "enc:gpui:v1:";
const SERVICE: &str = "netcatty-gpui.local.v1";

pub struct Device {
    pub(super) root: PathBuf,
    system: Arc<dyn SecretStore>,
    key: Mutex<Option<Key>>,
}

fn unavailable() -> DomainError {
    DomainError::SecretStore(
        "Unable to open protected data. Check the original profile and system keychain.".into(),
    )
}
fn io(err: std::io::Error) -> DomainError {
    DomainError::Storage(err.to_string())
}

impl Device {
    pub fn new(root: PathBuf, system: Arc<dyn SecretStore>) -> Arc<Self> {
        Arc::new(Self {
            root,
            system,
            key: Mutex::new(None),
        })
    }
    pub fn current() -> Option<Arc<Self>> {
        static CURRENT: OnceLock<Option<Arc<Device>>> = OnceLock::new();
        CURRENT
            .get_or_init(|| {
                Some(Self::new(
                    crate::profile_directory::profile_directory()?,
                    Arc::new(KeyringSecretStore::with_service(SERVICE)),
                ))
            })
            .clone()
    }
    /// Reuse the shared device for the live profile. An explicitly selected
    /// profile must never write a key marker to the default profile.
    pub fn for_profile(root: &Path) -> Option<Arc<Self>> {
        if crate::profile_directory::profile_directory()?.as_path() == root {
            return Self::current();
        }
        Some(Self::new(
            root.to_owned(),
            Arc::new(KeyringSecretStore::with_service(SERVICE)),
        ))
    }

    /// Bind private host-managed files to their owner, separate from vault
    /// credentials. The namespace is assigned by the host, never by guest code.
    pub fn protect_private_data(&self, namespace: &str, bytes: &[u8]) -> Result<String, DomainError> {
        self.seal(&format!("private-data/v1/{namespace}"), bytes)
    }

    pub fn reveal_private_data(
        &self,
        namespace: &str,
        text: &str,
    ) -> Result<Zeroizing<Vec<u8>>, DomainError> {
        self.open(&format!("private-data/v1/{namespace}"), text)
            .map(Zeroizing::new)
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(super) fn pristine_for_restore(&self) -> bool {
        let absent = |name: &str| matches!(self.root.join(name).symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        self.key.lock().is_ok_and(|key| key.is_none())
            && absent("storage-key-id") && absent("credentials") && absent(BACKUPS_DIR_NAME)
            && (absent("storage-key.lock") || self.root.join("storage-key.pending")
                .symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == 0))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn prepare_import_key(&self) -> bool {
        self.key(true).is_ok()
    }

    fn key(&self, create: bool) -> Result<Key, DomainError> {
        let mut cached = self.key.lock().map_err(|_| unavailable())?;
        if let Some(key) = cached.as_ref() {
            return Ok(key.clone());
        }
        fs::create_dir_all(&self.root).map_err(io)?;
        let lock_path = self.root.join("storage-key.lock");
        let first = matches!(lock_path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(io)?;
        lock.lock().map_err(io)?;
        let marker = self.root.join("storage-key-id");
        let key = match fs::read_to_string(&marker) {
            Ok(id) => {
                Uuid::parse_str(&id).map_err(|_| unavailable())?;
                let raw = Zeroizing::new(self.system.get_secret(&id)?.ok_or_else(unavailable)?);
                Zeroizing::new(decode_backup_key(&raw).ok_or_else(unavailable)?)
            }
            Err(e) if create && e.kind() == std::io::ErrorKind::NotFound => {
                let id = Uuid::new_v4().to_string();
                let key = Zeroizing::new(generate_backup_key());
                let raw = Zeroizing::new(encode_backup_key(&key));
                // A legacy lock can outlive a lost key ID. Distinguish a denied
                // first creation from that case without replacing the lock.
                let pending = self.root.join("storage-key.pending");
                if let Err(error) = self.system.set_secret(&id, &raw) {
                    if first {
                        let _ = File::create_new(&pending);
                    }
                    return Err(error);
                }
                if let Err(error) = FileVaultStore::write_atomic(&marker, id.as_bytes()) {
                    let _ = self.system.delete_secret(&id);
                    if first {
                        let _ = File::create_new(&pending);
                    }
                    return Err(error);
                }
                let _ = fs::remove_file(pending);
                key
            }
            _ => return Err(unavailable()),
        };
        *cached = Some(key.clone());
        Ok(key)
    }
    fn seal(&self, context: &str, bytes: &[u8]) -> Result<String, DomainError> {
        let key = self.key(true)?;
        let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_| unavailable())?;
        let nonce = WebCryptoCompatibleCrypto::random_iv();
        let mut out = nonce.to_vec();
        out.extend(
            cipher
                .encrypt(
                    Nonce::from_slice(&nonce),
                    Payload {
                        msg: bytes,
                        aad: context.as_bytes(),
                    },
                )
                .map_err(|_| unavailable())?,
        );
        Ok(format!("{PREFIX}{}", BASE64.encode(out)))
    }
    fn open(&self, context: &str, text: &str) -> Result<Vec<u8>, DomainError> {
        let bytes = BASE64
            .decode(text.strip_prefix(PREFIX).ok_or_else(unavailable)?)
            .map_err(|_| unavailable())?;
        if bytes.len() < 28 {
            return Err(unavailable());
        }
        let key = self.key(false)?;
        let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_| unavailable())?;
        cipher
            .decrypt(
                Nonce::from_slice(&bytes[..12]),
                Payload {
                    msg: &bytes[12..],
                    aad: context.as_bytes(),
                },
            )
            .map_err(|_| unavailable())
    }

    // Protect entire values that may contain nested credentials, including conflict history.
    pub(super) fn fields(&self, json: &mut Value, saving: bool) -> Result<(), DomainError> {
        let Some(payload) = json.get_mut("payload").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        for collection in [
            "hosts",
            "keys",
            "groupConfigs",
            "identities",
            "proxyProfiles",
            "portForwardingRules",
        ] {
            let Some(rows) = payload.get_mut(collection).and_then(Value::as_array_mut) else {
                continue;
            };
            for row in rows {
                let id = row
                    .get("id")
                    .or_else(|| row.get("path"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                for pointer in [
                    "/privateKey",
                    "/passphrase",
                    "/password",
                    "/telnetPassword",
                    "/proxyConfig/password",
                    "/config/password",
                    "/totp/uri",
                ] {
                    let Some(Value::String(text)) = row.pointer_mut(pointer) else {
                        continue;
                    };
                    if text.is_empty() {
                        continue;
                    }
                    let aad = format!("vault/{collection}/{id}{pointer}");
                    *text = if saving {
                        self.seal(&aad, text.as_bytes())?
                    } else {
                        String::from_utf8(self.open(&aad, text)?).map_err(|_| unavailable())?
                    };
                }
            }
        }
        for name in ["convergentSync", "pluginSidecars"] {
            if let Some(field) = payload.get_mut(name).filter(|v| !v.is_null()) {
                *field = if saving {
                    Value::String(
                        self.seal(name, &serde_json::to_vec(field).map_err(|_| unavailable())?)?,
                    )
                } else {
                    serde_json::from_slice(
                        &self.open(name, field.as_str().ok_or_else(unavailable)?)?,
                    )
                    .map_err(|_| unavailable())?
                };
            }
        }
        Ok(())
    }
}

/// All fields in this profile share one OS-backed key.
pub struct ProfileSecrets {
    device: Option<Arc<Device>>,
    namespace: &'static str,
}
impl ProfileSecrets {
    pub fn current(namespace: &'static str) -> Self {
        Self {
            device: Device::current(),
            namespace,
        }
    }
    pub fn new(device: Arc<Device>, namespace: &'static str) -> Self {
        Self {
            device: Some(device),
            namespace,
        }
    }
    fn device(&self) -> Result<&Device, DomainError> {
        self.device.as_deref().ok_or_else(unavailable)
    }
    fn context(namespace: &str, key: &str) -> String {
        format!("secret/{namespace}/{key}")
    }
    pub(super) fn slot_path(root: &Path, namespace: &str, key: &str) -> PathBuf {
        let name = format!("{:x}", Sha256::digest(Self::context(namespace, key).as_bytes()));
        root.join("credentials").join(name)
    }
    fn location(&self, key: &str) -> Result<(PathBuf, String), DomainError> {
        Ok((Self::slot_path(&self.device()?.root, self.namespace, key), Self::context(self.namespace, key)))
    }
    #[cfg(any(windows, target_os = "linux"))]
    pub(super) fn stage_value(&self, key: &str, value: &str) -> Result<String, DomainError> {
        let (_, aad) = self.location(key)?;
        self.device()?.seal(&aad, value.as_bytes())
    }
}
impl SecretStore for ProfileSecrets {
    fn protection_available(&self, refresh: bool) -> Option<bool> {
        let device = self.device.as_ref()?;
        if !refresh {
            return device.key.try_lock().ok()?.as_ref().map(|_|true);
        }
        match device.root.join("storage-key-id").try_exists() {
            Ok(false) => None,
            Err(_) => Some(false),
            Ok(true) => {
                let fresh = Device::new(device.root.clone(), device.system.clone());
                // A replacement key can be readable but disagree with this process.
                Some(fresh.key(false).is_ok_and(|key| {
                    device.key.lock().is_ok_and(|cached| cached.as_ref().is_none_or(|live| live == &key))
                }))
            }
        }
    }
    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        let (path, aad) = self.location(key)?;
        let sealed = self.device()?.seal(&aad, value.as_bytes())?;
        FileVaultStore::write_atomic(&path, sealed.as_bytes())
    }
    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        let (path, aad) = self.location(key)?;
        match fs::read_to_string(path) {
            Ok(raw) => String::from_utf8(self.device()?.open(&aad, &raw)?)
                .map(Some)
                .map_err(|_| unavailable()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(e)),
        }
    }
    fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
        let (path, _) = self.location(key)?;
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(e)),
        }
    }
}
