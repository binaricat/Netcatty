//! Windows safeStorage records belong to the selected Chromium profile.
use super::*;
use std::sync::Mutex;
use std::{io::Read, sync::Arc};
use zeroize::Zeroizing;

pub(super) struct Fields {
    state: PathBuf,
    key_required: Mutex<bool>,
}

fn denied() -> DomainError {
    DomainError::SecretStore(
        "Windows cannot open this Netcatty profile's saved credentials.".into(),
    )
}

impl Fields {
    pub(super) fn new(root: &Path, _store: Arc<dyn SecretStore>) -> Self {
        Self {
            state: root.join("Local State"),
            key_required: Mutex::new(false),
        }
    }

    fn local_state(&self) -> Result<Vec<u8>, DomainError> {
        let file = windows_io::open(&self.state).map_err(|_| denied())?;
        let mut state = Vec::new();
        file.take(4_194_305)
            .read_to_end(&mut state)
            .map_err(|_| denied())?;
        if state.len() > 4_194_304 {
            return Err(denied());
        }
        Ok(state)
    }

    // The profile DB excludes other clients. Serialize first saves by this client too.
    fn write_state(&self, create: bool) -> Result<Option<Vec<u8>>, DomainError> {
        let mut required = self.key_required.lock().map_err(|_| denied())?;
        let original = match fs::symlink_metadata(&self.state) {
            Ok(_) => Some(self.local_state()?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                for dir in self.state.ancestors().skip(1) {
                    windows_io::check_directory(dir).map_err(|_| denied())?;
                }
                None
            }
            Err(_) => return Err(denied()),
        };
        let mut state: Value =
            serde_json::from_slice(original.as_deref().unwrap_or(b"{}")).map_err(|_| denied())?;
        let crypt = state
            .as_object_mut()
            .ok_or_else(denied)?
            .entry("os_crypt")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(denied)?;
        if crypt.contains_key("encrypted_key") {
            *required = true;
            return Ok(original);
        }
        if *required {
            return Err(denied());
        }
        if !create {
            return Ok(None);
        }
        crypt.insert(
            "encrypted_key".into(),
            windows_io::new_profile_key().map_err(|_| denied())?.into(),
        );
        let bytes = serde_json::to_vec(&state).map_err(|_| denied())?;
        if bytes.len() > 4_194_304 {
            return Err(denied());
        }
        if let Some(old) = original {
            if self.local_state()? != old {
                return Err(denied());
            }
            FileVaultStore::write_atomic(&self.state, &bytes)?;
        } else {
            let stage = self
                .state
                .with_file_name(format!(".Local State.{}", uuid::Uuid::new_v4()));
            FileVaultStore::write_atomic(&stage, &bytes)?;
            if windows_io::move_new(&stage, &self.state).is_err() {
                let _ = fs::remove_file(stage);
                return Err(denied());
            }
        }
        *required = true;
        Ok(Some(bytes))
    }

    pub(super) fn protection_available(&self, refresh: bool) -> Option<bool> {
        refresh.then(|| {
            self.write_state(false)
                .is_ok_and(|s| s.is_none_or(|bytes| windows_io::protection_available(&bytes)))
        })
    }

    pub(super) fn sealed(text: &str) -> bool {
        crate::credentials::is_encrypted_credential_placeholder(Some(text))
    }

    pub(super) fn inline_reader(&self) -> impl FnMut(&str) -> bool + '_ {
        move |text| {
            !text.starts_with("enc:") || self.open_without_prompt(text).is_ok_and(|s| !s.is_empty())
        }
    }

    pub(super) fn open_without_prompt(&self, text: &str) -> Result<Zeroizing<String>, DomainError> {
        self.open(text).map(Zeroizing::new)
    }

    pub(super) fn open(&self, text: &str) -> Result<String, DomainError> {
        let Some(encoded) = text.strip_prefix("enc:v1:") else {
            if text.starts_with("enc:") {
                return Err(denied());
            }
            return Ok(text.into());
        };
        let blob = BASE64.decode(encoded).map_err(|_| denied())?;
        // Legacy DPAPI blobs predate the profile key in Local State.
        let state = if blob.starts_with(b"v10") {
            *self.key_required.lock().map_err(|_| denied())? = true;
            self.local_state()?
        } else {
            Vec::new()
        };
        windows_io::decrypt_field(&state, &blob).map_err(|_| denied())
    }

    pub(super) fn seal(&self, text: &str) -> Result<String, DomainError> {
        if text.is_empty() {
            return Ok(String::new());
        }
        if Self::sealed(text) {
            return Err(denied());
        }
        let state = self.write_state(true)?.ok_or_else(denied)?;
        let blob = windows_io::encrypt_field(&state, text).map_err(|_| denied())?;
        Ok(format!("enc:v1:{}", BASE64.encode(blob)))
    }
}

#[cfg(test)]
#[test]
fn first_save_preserves_local_state_and_never_replaces_a_broken_key() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root).unwrap();
    let path = root.join("Local State");
    let fields = || Fields::new(&root, Arc::new(MemorySecretStore::default()));
    let first = fields();
    assert_eq!(first.protection_available(true), Some(true));
    assert_eq!(first.seal("").unwrap(), "");
    assert!(!path.exists());
    fs::write(&path, br#"{"other":7,"os_crypt":{"keep":false}}"#).unwrap();
    let sealed = first.seal("fixture").unwrap();
    let bytes = fs::read(&path).unwrap();
    let state: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(state["other"], 7);
    assert_eq!(state["os_crypt"]["keep"], false);
    assert_eq!(fields().open(&sealed).unwrap(), "fixture");
    fields().seal("second").unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let broken = br#"{"os_crypt":{"encrypted_key":"RFBBUEk="}}"#;
    fs::write(&path, broken).unwrap();
    assert!(fields().seal("third").is_err());
    assert_eq!(fs::read(&path).unwrap(), broken);
    fs::remove_file(&path).unwrap();
    let missing = fields();
    assert!(missing.open(&sealed).is_err());
    assert!(missing.seal("fourth").is_err());
    assert!(!path.exists());
    fs::remove_dir(root).unwrap();
}
