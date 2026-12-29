//! Windows safeStorage records belong to the selected Chromium profile.
use super::*;
use std::{io::Read, sync::Arc};
use zeroize::Zeroizing;

pub(super) struct Fields {
    state: PathBuf,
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

    pub(super) fn protection_available(&self, refresh: bool) -> Option<bool> {
        refresh.then(|| {
            self.local_state()
                .is_ok_and(|s| windows_io::protection_available(&s))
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
        let blob = windows_io::encrypt_field(&self.local_state()?, text).map_err(|_| denied())?;
        Ok(format!("enc:v1:{}", BASE64.encode(blob)))
    }
}
