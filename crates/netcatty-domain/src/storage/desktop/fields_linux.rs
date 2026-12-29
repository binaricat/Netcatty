//! Electron Linux safeStorage fields. Only the desktop keyring holds the key.
use super::first_run::credentials::{decrypt, encrypt, profile_key};
use super::{invalid, DomainError, SecretStore, BASE64};
use base64::Engine as _;
use std::{path::Path, sync::Arc};
use zeroize::Zeroizing;

pub(super) struct Fields;

impl Fields {
    pub(super) fn new(_: &Path, _: Arc<dyn SecretStore>) -> Self {
        Self
    }

    pub(super) fn initialize_fresh() {
        // The blocking D-Bus client owns its runtime. Non-secret edits still
        // work without a keyring; seal() will fail closed on every secret write.
        let _ = std::thread::spawn(super::first_run::credentials::initialize_fresh).join();
    }

    pub(super) fn protection_available(&self, refresh: bool) -> Option<bool> {
        refresh.then(|| profile_key().is_ok())
    }

    fn blob(text: &str) -> Option<Vec<u8>> {
        let bytes = BASE64.decode(text.strip_prefix("enc:v1:")?).ok()?;
        let data = bytes.strip_prefix(b"v11")?;
        (!data.is_empty() && data.len() % 16 == 0).then_some(bytes)
    }

    pub(super) fn sealed(text: &str) -> bool {
        Self::blob(text).is_some()
    }

    pub(super) fn inline_reader(&self) -> impl FnMut(&str) -> bool + '_ {
        let mut key = None;
        move |text| {
            if text.is_empty() {
                return true;
            }
            let Some(blob) = Self::blob(text) else {
                return false;
            };
            key.get_or_insert_with(|| profile_key().ok())
                .as_ref()
                .is_some_and(|key| Self::decode(key, &blob).map(Zeroizing::new).is_ok())
        }
    }

    fn decode(key: &[u8; 16], blob: &[u8]) -> Result<String, DomainError> {
        let value = decrypt(key, blob)?;
        if value.is_empty() || value.starts_with("enc:") {
            return Err(invalid());
        }
        Ok(value)
    }

    pub(super) fn open_without_prompt(&self, text: &str) -> Result<Zeroizing<String>, DomainError> {
        self.open(text).map(Zeroizing::new)
    }

    pub(super) fn open(&self, text: &str) -> Result<String, DomainError> {
        if text.is_empty() {
            return Ok(String::new());
        }
        let blob = Self::blob(text).ok_or_else(invalid)?;
        Self::decode(&*profile_key()?, &blob)
    }

    pub(super) fn seal(&self, text: &str) -> Result<String, DomainError> {
        if text.is_empty() {
            return Ok(String::new());
        }
        if text.starts_with("enc:") {
            return Err(invalid());
        }
        encrypt(&*profile_key()?, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_fields_reject_plaintext_foreign_and_truncated_records() {
        let fields = Fields;
        for raw in ["plain", "enc:v1:!", "enc:v2:unknown"] {
            assert!(fields.open(raw).is_err());
            assert!(!fields.inline_reader()(raw));
        }
        for blob in [b"v10abcdefghijklmnop".as_slice(), b"v11abc", b"v11"] {
            let field = format!("enc:v1:{}", BASE64.encode(blob));
            assert!(!Fields::sealed(&field));
            assert!(fields.seal(&field).is_err());
        }
        assert_eq!(fields.seal("").unwrap(), "");
        assert_eq!(fields.open("").unwrap(), "");
    }
}
