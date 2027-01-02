//! macOS compatibility for this app's existing safeStorage.encryptString records.
//! Only a new profile may request a first key. Never replace an existing item.
use super::*;
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use zeroize::Zeroizing;

pub(super) struct Fields {
    key: Mutex<Option<Zeroizing<[u8; 16]>>>,
    store: Arc<dyn SecretStore>,
    pub(super) request: Mutex<Option<(PathBuf, Arc<Db>)>>,
}
fn denied() -> DomainError {
    DomainError::SecretStore(
        "Unable to open saved Netcatty credentials with this Mac's Keychain.".into(),
    )
}
impl Fields {
    pub(super) fn new(store: Arc<dyn SecretStore>) -> Self {
        Self {
            key: Mutex::new(None),
            store,
            request: Mutex::new(None),
        }
    }
    pub(super) fn protection_available(&self, refresh: bool) -> Option<bool> {
        if !refresh {
            return self.key.try_lock().ok()?.as_ref().map(|_|true);
        }
        // An unclaimed first write is not a lost key. Refresh never provisions it.
        if let Ok(request) = self.request.lock() {
            if let Some((root, db)) = request.as_ref() {
                if db.key_request_pending().unwrap_or(false)
                    && !root.join("Local State").try_exists().unwrap_or(true)
                {
                    return match self.store.get_secret(ELECTRON_KEYCHAIN_ACCOUNT) {
                        Ok(None) => None,
                        Ok(Some(value)) => Some(!Zeroizing::new(value).is_empty()),
                        Err(_) => Some(false),
                    };
                }
            }
        }
        Some(self.verify_key(true).is_ok())
    }
    pub(super) fn verify_key(&self, refresh: bool) -> Result<(), DomainError> {
        let cached = self.key.lock().map_err(|_| denied())?;
        // Without a cache, the first seal will obtain or provision the key.
        if !refresh && cached.is_none() {
            return Ok(());
        }
        let current = Self::new(self.store.clone()).key()?;
        if cached.as_ref().is_some_and(|old| old != &current) {
            return Err(denied());
        }
        Ok(())
    }
    fn key(&self) -> Result<Zeroizing<[u8; 16]>, DomainError> {
        self.load_key(true)
    }
    fn load_key(&self, interactive: bool) -> Result<Zeroizing<[u8; 16]>, DomainError> {
        let mut cached = self.key.lock().map_err(|_| denied())?;
        if let Some(key) = cached.as_ref() {
            return Ok(key.clone());
        }
        let password = Zeroizing::new(
            (if interactive {
                self.store.get_secret(ELECTRON_KEYCHAIN_ACCOUNT)
            } else {
                self.store.get_without_prompt(ELECTRON_KEYCHAIN_ACCOUNT)
            })?
                .filter(|s| !s.is_empty())
                .ok_or_else(denied)?,
        );
        let mut key = Zeroizing::new([0; 16]);
        // Match Electron's synchronous macOS backend, only for existing desktop records.
        pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password.as_bytes(), b"saltysalt", 1003, &mut *key);
        *cached = Some(key.clone());
        Ok(key)
    }
    pub(super) fn sealed(text: &str) -> bool {
        text.strip_prefix("enc:v1:").and_then(|s| BASE64.decode(s).ok())
            .is_some_and(|bytes| bytes.starts_with(b"v10") && bytes.len() >= 19 && (bytes.len() - 3) % 16 == 0)
    }
    // Inline secrets are needed by the model. If macOS would ask for access,
    // keep the original row sealed and exclude its dependent routes for now.
    // Share the system authorization across all inline fields in this import,
    // including a denial. Password slots are opened only when actually used.
    pub(super) fn inline_reader(&self) -> impl FnMut(&str) -> bool + '_ {
        let mut authorized = None;
        move |text| {
            !text.starts_with("enc:") || (Self::sealed(text)
                && *authorized.get_or_insert_with(|| self.key().is_ok())
                && self.open(text).map(Zeroizing::new).is_ok_and(|value| !value.is_empty()))
        }
    }
    pub(super) fn open_without_prompt(&self, text: &str) -> Result<Zeroizing<String>, DomainError> {
        self.load_key(false)?;
        self.open(text).map(Zeroizing::new)
    }
    pub(super) fn open(&self, text: &str) -> Result<String, DomainError> {
        let Some(encoded) = text.strip_prefix("enc:v1:") else {
            if text.starts_with("enc:") {
                return Err(denied());
            }
            return Ok(text.into());
        };
        let mut bytes = Zeroizing::new(BASE64.decode(encoded).map_err(|_| denied())?);
        if !bytes.starts_with(b"v10") || bytes.len() < 19 {
            return Err(denied());
        }
        let plain =
            cbc::Decryptor::<aes::Aes128>::new((&*self.key()?).into(), (&[b' '; 16]).into())
                .decrypt_padded_mut::<Pkcs7>(&mut bytes[3..])
                .map_err(|_| denied())?;
        std::str::from_utf8(plain)
            .map(str::to_owned)
            .map_err(|_| denied())
    }
    pub(super) fn seal(&self, text: &str) -> Result<String, DomainError> {
        if text.is_empty() {
            return Ok(String::new());
        }
        if crate::credentials::is_encrypted_credential_placeholder(Some(text)) {
            return Err(denied());
        }
        let mut request = self.request.lock().map_err(|_| denied())?;
        if let Some((root, db)) = request.as_ref() {
            db.finish_key_request(root, || {
                if self.store.get_secret(ELECTRON_KEYCHAIN_ACCOUNT)?.is_none() {
                    let random = Zeroizing::new(rand::random::<[u8; 16]>());
                    let password = Zeroizing::new(BASE64.encode(&*random));
                    self.store.add_if_absent(ELECTRON_KEYCHAIN_ACCOUNT, &password)?;
                }
                Ok(())
            })?;
            *request = None;
        }
        drop(request);
        let mut bytes = Zeroizing::new(vec![0u8; text.len() + 19]);
        bytes[..3].copy_from_slice(b"v10");
        bytes[3..3 + text.len()].copy_from_slice(text.as_bytes());
        let size = cbc::Encryptor::<aes::Aes128>::new((&*self.key()?).into(), (&[b' '; 16]).into())
            .encrypt_padded_mut::<Pkcs7>(&mut bytes[3..], text.len())
            .map_err(|_| denied())?
            .len();
        Ok(format!("enc:v1:{}", BASE64.encode(&bytes[..size + 3])))
    }
}
