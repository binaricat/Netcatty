use super::*;
use serde_json::Value;
use std::sync::Arc;

impl FileVaultStore {
    pub fn with_device(root_dir: PathBuf, device: Arc<device::Device>) -> Self {
        Self {
            #[cfg(target_os = "macos")]
            desktop: None,
            root_dir,
            device: Some(device),
        }
    }
    pub(super) fn read_json(&self, bytes: &[u8]) -> Result<Value, DomainError> {
        let mut json: Value =
            serde_json::from_slice(bytes).map_err(|e| DomainError::Storage(e.to_string()))?;
        if electron::unpack(&mut json)? {
            let device = self.device.as_ref().ok_or_else(|| {
                DomainError::Storage("Native vault requires its device store".into())
            })?;
            device.fields(&mut json, false)?;
        }
        Ok(json)
    }
    pub fn shares_desktop(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.desktop.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
    pub fn vault_secrets(&self, fallback: Arc<dyn SecretStore>) -> Arc<dyn SecretStore> {
        #[cfg(target_os = "macos")]
        if let Some(data) = &self.desktop {
            return data.clone();
        }
        fallback
    }
    pub(super) fn current_doc(&self) -> Result<Value, DomainError> {
        let (doc, _fresh) = match fs::read(self.vault_file_path()) {
            Ok(bytes) => (self.read_json(&bytes)?, false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let initial = serde_json::to_value(VaultSnapshot::default())
                    .map_err(|e| DomainError::Storage(e.to_string()))?;
                (initial, true)
            }
            Err(e) => return Err(DomainError::Storage(e.to_string())),
        };
        #[cfg(target_os = "macos")]
        if let Some(data) = &self.desktop {
            let mut doc = doc;
            if _fresh {
                data.seed_history(self, &mut doc)?;
            }
            data.attach(&mut doc)?;
            return Ok(doc);
        }
        Ok(doc)
    }
    pub(super) fn write_json(&self, json: Value) -> Result<(), DomainError> {
        #[cfg(target_os = "macos")]
        if let Some(data) = &self.desktop {
            return data.save(self, json);
        }
        #[cfg(any(target_os = "linux", windows))]
        let live = json["payload"]["aiSessions"].as_array().map(|rows| Self::chat_file_ids(rows));
        Self::write_atomic(&self.vault_file_path(), &self.native_bytes(json)?)?;
        #[cfg(any(target_os = "linux", windows))]
        if let Some(live) = live {
            self.prune_chat_files(&live);
        }
        Ok(())
    }
    pub(super) fn native_bytes(&self, mut json: Value) -> Result<Vec<u8>, DomainError> {
        if let Some(device) = &self.device {
            device.fields(&mut json, true)?;
            electron::pack(&mut json)?;
        }
        let bytes =
            serde_json::to_vec_pretty(&json).map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(bytes)
    }
}

impl std::fmt::Debug for FileVaultStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileVaultStore")
            .field("root_dir", &self.root_dir)
            .finish_non_exhaustive()
    }
}
