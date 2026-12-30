use super::*;
use netcatty_domain::credentials::trim_key_field;

pub(crate) struct KnownHostsImport {
    pub parsed: usize,
    pub filtered: usize,
    pub added: usize,
}

impl VaultRuntime {
    /// Generate a real OpenSSH keypair via `ssh-keygen` (`Ed25519`, `Rsa` 4096, or `Ecdsa` 256),
    /// store it in the vault (passphrase in `SecretStore`), and persist atomically.
    pub fn generate_ssh_key(
        &mut self,
        label: &str,
        key_type: KeyType,
        passphrase: Option<&str>,
    ) -> Result<GeneratedSshKey, DomainError> {
        self.generate_ssh_key_with_passphrase_storage(label, key_type, passphrase, true)
    }

    pub fn generate_ssh_key_with_passphrase_storage(
        &mut self,
        label: &str,
        key_type: KeyType,
        passphrase: Option<&str>,
        remember_passphrase: bool,
    ) -> Result<GeneratedSshKey, DomainError> {
        self.generate_ssh_key_with_options(label, key_type, passphrase, SshKeyGenerationOptions {
            remember_passphrase,
            ..Default::default()
        })
    }

    pub(crate) fn generate_ssh_key_with_options(
        &mut self,
        label: &str,
        key_type: KeyType,
        passphrase: Option<&str>,
        options: SshKeyGenerationOptions,
    ) -> Result<GeneratedSshKey, DomainError> {
        let prepared = Self::prepare_generated_key(label, key_type, passphrase, options)?;
        self.store_generated_key(&prepared, passphrase)?;
        Ok(prepared)
    }

    /// Run enrollment away from the window thread, then commit into the current Vault.
    pub(crate) fn prepare_generated_key(
        label: &str,
        key_type: KeyType,
        passphrase: Option<&str>,
        options: SshKeyGenerationOptions,
    ) -> Result<GeneratedSshKey, DomainError> {
        Self::prepare_generated_key_with_events(label, key_type, passphrase, options, None)
    }

    /// Run enrollment with optional FIDO2 prompt event forwarding (`SSH_ASKPASS` bridge, `11b2-053`).
    pub(crate) fn prepare_generated_key_with_events(
        label: &str,
        key_type: KeyType,
        passphrase: Option<&str>,
        options: SshKeyGenerationOptions,
        fido_events_tx: Option<async_channel::Sender<netcatty_transport::types::TransportEvent>>,
    ) -> Result<GeneratedSshKey, DomainError> {
        let hardware = matches!(key_type, KeyType::Ed25519Sk | KeyType::EcdsaSk);
        let passphrase = if hardware { None } else { passphrase };
        let stored_passphrase = passphrase.filter(|p| options.remember_passphrase && !p.is_empty());
        let (algorithm, bits) = match key_type {
            KeyType::Rsa => ("rsa", Some(options.bits.unwrap_or(4096))),
            KeyType::Ecdsa => ("ecdsa", Some(options.bits.unwrap_or(256))),
            KeyType::Ed25519 => ("ed25519", None),
            KeyType::EcdsaSk => ("ecdsa-sk", None),
            KeyType::Ed25519Sk => ("ed25519-sk", None),
        };
        let temp = tempfile::Builder::new().prefix("netcatty-keygen-").tempdir()
            .map_err(|e| DomainError::Storage(format!("Create key generation directory: {e}")))?;
        let key_path = temp.path().join("id_key");
        let mut cmd = Command::new(if hardware { security_keygen_binary() } else { "ssh-keygen".into() });
        cmd.args(["-t", algorithm]);
        if let Some(bits) = bits {
            cmd.arg("-b").arg(bits.to_string());
        }
        cmd.arg("-f").arg(&key_path).arg("-N").arg(passphrase.unwrap_or("")).arg("-C");
        cmd.arg(format!("{label}@netcatty"));
        if hardware {
            if options.resident { cmd.args(["-O", "resident"]); }
            if options.verify_required { cmd.args(["-O", "verify-required"]); }
        }
        #[cfg(unix)]
        let _askpass_server = if hardware {
            let events_tx = fido_events_tx.unwrap_or_else(|| async_channel::bounded(16).0);
            let server = netcatty_transport::ssh::fido::FidoAskpassServer::start(
                events_tx,
                "ssh-keygen".into(),
                label.to_string(),
            )
            .map_err(|e| DomainError::Crypto(format!("Prepare FIDO2 askpass server: {e}")))?;
            server.apply_std_env(&mut cmd);
            Some(server)
        } else {
            None
        };
        #[cfg(not(unix))]
        let _ = fido_events_tx;

        let stderr_path = temp.path().join("ssh-keygen.stderr");
        let stderr = fs::File::create(&stderr_path).map_err(|e| DomainError::Storage(e.to_string()))?;
        let mut child = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(stderr)
            .spawn().map_err(|e| DomainError::Crypto(format!("Failed to invoke ssh-keygen: {e}")))?;
        let status = if !hardware {
            child.wait().map_err(|e| DomainError::Crypto(format!("Wait for ssh-keygen: {e}")))?
        } else {
            #[cfg(unix)]
            let cancel = _askpass_server.as_ref().map(|s| s.cancel_token());
            #[cfg(not(unix))]
            let cancel = None;
            wait_for_security_keygen_cancellable(&mut child, cancel.as_ref())?
        };
        if !status.success() {
            let detail = fs::read_to_string(stderr_path).unwrap_or_default();
            return Err(DomainError::Crypto(format!("ssh-keygen failed ({status}): {}", detail.trim())));
        }
        let private_key = fs::read_to_string(&key_path)
            .map_err(|e| DomainError::Storage(format!("Read generated private key: {e}")))?;
        let public_key = fs::read_to_string(key_path.with_extension("pub"))
            .map_err(|e| DomainError::Storage(format!("Read generated public key: {e}")))?
            .trim().to_owned();
        if hardware {
            let public_type = netcatty_domain::credentials::detect_ssh_key_type(None, Some(&public_key)).key_type;
            let private_type = netcatty_domain::credentials::detect_ssh_key_type(Some(&private_key), None).key_type;
            if public_type != key_type || private_type != key_type {
                return Err(DomainError::Crypto("ssh-keygen returned a different security-key algorithm.".into()));
            }
        }
        let fingerprint = compute_pubkey_fingerprint(&public_key)
            .unwrap_or_else(|| "SHA256:generated".into());
        let id = Uuid::new_v4().to_string();

        let mut extras = BTreeMap::new();
        extras.insert(
            "fingerprint".into(),
            serde_json::Value::String(fingerprint.clone()),
        );
        let ssh_key = SshKey {
            id,
            label: label.to_string(),
            key_type,
            key_size: bits,
            private_key,
            public_key: Some(public_key),
            certificate: None,
            passphrase: None,
            save_passphrase: (!hardware).then_some(stored_passphrase.is_some()),
            source: KeySource::Generated,
            category: KeyCategory::Key,
            created: Utc::now().timestamp_millis(),
            file_path: None,
            order: None,
            extras,
        };

        Ok(GeneratedSshKey {
            key: ssh_key,
            fingerprint,
        })
    }

    pub fn store_generated_key(&mut self, generated: &GeneratedSshKey, passphrase: Option<&str>) -> Result<(), DomainError> {
        let pass = passphrase.filter(|p| !p.is_empty() && generated.key.save_passphrase == Some(true));
        self.insert_ssh_key(&generated.key, pass)
    }

    /// Import an existing private key (PEM / OpenSSH / PuTTY PPK v2 & v3) from disk or raw text.
    pub fn import_ssh_key(
        &mut self,
        label: &str,
        private_key_pem: &str,
        public_key: Option<String>,
        file_path: Option<String>,
    ) -> Result<SshKey, DomainError> {
        let trimmed = private_key_pem.trim();
        let is_ppk = trimmed.starts_with("PuTTY-User-Key-File-2:")
            || trimmed.starts_with("PuTTY-User-Key-File-3:");
        if !trimmed.contains("PRIVATE KEY") && !is_ppk {
            return Err(DomainError::Import(
                "input does not appear to be a valid SSH private key".into(),
            ));
        }
        let detected = netcatty_domain::credentials::detect_ssh_key_type(
            Some(trimmed),
            public_key.as_deref(),
        );
        let key_type = if is_ppk {
            let algo = trimmed
                .lines()
                .next()
                .and_then(|line| line.split_once(':'))
                .map(|(_, rhs)| rhs.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if algo.contains("ed25519") {
                KeyType::Ed25519
            } else if algo.contains("ecdsa") {
                KeyType::Ecdsa
            } else if algo.contains("rsa") {
                KeyType::Rsa
            } else {
                detected.key_type
            }
        } else {
            detected.key_type
        };

        let mut extras = BTreeMap::new();
        if let Some(ref pk) = public_key {
            let fp = netcatty_domain::credentials::fingerprint_from_public_key(Some(pk));
            if !fp.is_empty() {
                extras.insert(
                    "fingerprint".into(),
                    serde_json::Value::String(format!("SHA256:{fp}")),
                );
            }
        }
        let key = SshKey {
            id: Uuid::new_v4().to_string(),
            label: label.to_string(),
            key_type,
            key_size: detected.key_size,
            private_key: trimmed.to_string(),
            public_key,
            certificate: None,
            passphrase: None,
            save_passphrase: None,
            source: KeySource::Imported,
            category: KeyCategory::Key,
            created: Utc::now().timestamp_millis(),
            file_path,
            order: None,
            extras,
        };
        self.insert_ssh_key(&key, None)?;
        Ok(key)
    }

    /// Deduplicating SSH key import (`SSH-10` / Electron `importOrReuseKey`):
    /// reuses an existing key matching the same `file_path` or exact trimmed
    /// private key material before inserting a new vault entry.
    pub fn import_or_reuse_ssh_key(
        &mut self,
        label: &str,
        private_key_pem: &str,
        public_key: Option<String>,
        file_path: Option<String>,
    ) -> Result<SshKey, DomainError> {
        let trimmed = private_key_pem.trim();
        let norm_path = file_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(existing) = self.payload().keys.iter().find(|k| {
            let path_match = norm_path.is_some()
                && k.file_path.as_deref().map(str::trim) == norm_path;
            let key_match = !trimmed.is_empty() && k.private_key.trim() == trimmed;
            path_match || key_match
        }) {
            return Ok(existing.clone());
        }
        self.import_ssh_key(label, private_key_pem, public_key, file_path)
    }

    /// Full SSH key/certificate import supporting certificate attachment, optional passphrase
    /// storage in `SecretStore`, and RFC 5656/DER key-type detection (`10a-071`, `10a-073`, `vault-012`).
    #[allow(clippy::too_many_arguments)]
    pub fn import_ssh_key_full(
        &mut self,
        label: &str,
        private_key_pem: &str,
        public_key: Option<String>,
        certificate: Option<String>,
        file_path: Option<String>,
        passphrase: Option<&str>,
        save_passphrase: bool,
    ) -> Result<SshKey, DomainError> {
        let trimmed = private_key_pem.trim();
        let cert_trimmed = certificate.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if !trimmed.is_empty() || cert_trimmed.is_some() {
            let norm_path = file_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(existing) = self.payload().keys.iter().find(|k| {
                let path_match =
                    norm_path.is_some() && k.file_path.as_deref().map(str::trim) == norm_path;
                let key_match = !trimmed.is_empty() && k.private_key.trim() == trimmed;
                (path_match || key_match)
                    && k.certificate.as_deref().map(str::trim) == cert_trimmed
            }) {
                return Ok(existing.clone());
            }
        }
        self.create_keychain_entry(label, private_key_pem, public_key, certificate,
            file_path, passphrase, save_passphrase)
    }

    /// KeychainManager's explicit New Key command always appends a new ID.
    /// A selected file can have been replaced since an earlier import.
    #[allow(clippy::too_many_arguments)]
    pub fn create_keychain_entry(
        &mut self,
        label: &str,
        private_key_pem: &str,
        public_key: Option<String>,
        certificate: Option<String>,
        file_path: Option<String>,
        passphrase: Option<&str>,
        save_passphrase: bool,
    ) -> Result<SshKey, DomainError> {
        let trimmed = private_key_pem.trim();
        let cert_trimmed = certificate
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if trimmed.is_empty() && cert_trimmed.is_none() {
            return Err(DomainError::Import(
                "Private key or certificate material is required".into(),
            ));
        }
        let detected = netcatty_domain::credentials::detect_ssh_key_type(
            (!trimmed.is_empty()).then_some(trimmed),
            public_key.as_deref().or(cert_trimmed.as_deref()),
        );
        let is_ppk = trimmed.starts_with("PuTTY-User-Key-File-2:")
            || trimmed.starts_with("PuTTY-User-Key-File-3:");
        let key_type = if is_ppk {
            let algo = trimmed
                .lines()
                .next()
                .and_then(|line| line.split_once(':'))
                .map(|(_, rhs)| rhs.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if algo.contains("ed25519") {
                KeyType::Ed25519
            } else if algo.contains("ecdsa") {
                KeyType::Ecdsa
            } else if algo.contains("rsa") {
                KeyType::Rsa
            } else {
                detected.key_type
            }
        } else {
            detected.key_type
        };
        let id = Uuid::new_v4().to_string();
        let stored_pass = passphrase.filter(|p| !p.is_empty() && save_passphrase);
        let mut extras = BTreeMap::new();
        if let Some(ref pk) = public_key {
            let fp = netcatty_domain::credentials::fingerprint_from_public_key(Some(pk));
            if !fp.is_empty() {
                extras.insert(
                    "fingerprint".into(),
                    serde_json::Value::String(format!("SHA256:{fp}")),
                );
            }
        }
        let category = if cert_trimmed.is_some() {
            KeyCategory::Certificate
        } else {
            KeyCategory::Key
        };
        let key = SshKey {
            id,
            label: label.trim().to_string(),
            key_type,
            key_size: detected.key_size,
            private_key: trimmed.to_string(),
            public_key: public_key.filter(|s| !s.trim().is_empty()),
            certificate: cert_trimmed,
            passphrase: None,
            save_passphrase: Some(save_passphrase && stored_pass.is_some()),
            source: KeySource::Imported,
            category,
            created: Utc::now().timestamp_millis(),
            file_path: file_path.filter(|s| !s.trim().is_empty()),
            order: None,
            extras,
        };
        self.insert_ssh_key(&key, stored_pass)?;
        Ok(key)
    }

    /// Delete an SSH key/certificate by ID, clearing dangling host & identity references
    /// and removing its passphrase secret (`vault-014`).
    pub fn delete_ssh_key(&mut self, id: &str) -> Result<bool, DomainError> {
        if !self.snapshot.payload.keys.iter().any(|key| key.id == id) {
            return Ok(false);
        }
        let mut proposed = self.snapshot.clone();
        proposed.payload.keys.retain(|key| key.id != id);
        self.commit_ssh_key(id, proposed, Some(None), None)?;
        Ok(true)
    }

    /// Only on explicit edit. A file-path cache is not the credential of this key.
    pub(crate) fn key_passphrase_for_edit(&self, key: &SshKey) -> Result<String, DomainError> {
        if key.save_passphrase == Some(false) {
            return Ok(String::new());
        }
        let value = if let Some(inline) = key.passphrase.as_ref().filter(|s| !s.is_empty()) {
            inline.clone()
        } else if key.save_passphrase == Some(true) {
            self.load_secret(&format!("key:{}:passphrase", key.id))?.unwrap_or_default()
        } else {
            String::new()
        };
        if netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(&value)) {
            return Err(DomainError::SecretStore("Saved key passphrase is unavailable.".into()));
        }
        Ok(value)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_ssh_key(
        &mut self,
        id: &str,
        label: &str,
        private_key: &str,
        public_key: &str,
        certificate: &str,
        passphrase: &str,
        remember: bool,
    ) -> Result<(), DomainError> {
        self.update_ssh_key_checked(id, label, private_key, public_key, certificate, passphrase, remember, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update_ssh_key_checked(
        &mut self,
        id: &str,
        label: &str,
        private_key: &str,
        public_key: &str,
        certificate: &str,
        passphrase: &str,
        remember: bool,
        initial_passphrase: Option<&str>,
    ) -> Result<(), DomainError> {
        let mut proposed = self.snapshot.clone();
        let key = proposed.payload.keys.iter_mut().find(|k| k.id == id)
            .ok_or_else(|| DomainError::Storage("This key is no longer available.".into()))?;
        // KeychainEditPanel validates trimmed values but submits the original
        // draft. Even a label-only edit must preserve the final PEM newline.
        if trim_key_field(label).is_empty() {
            return Err(DomainError::Import("Key label is required.".into()));
        }
        if key.source != KeySource::Reference {
            let material = trim_key_field(private_key);
            let existing_is_unreadable = netcatty_domain::credentials::is_encrypted_credential_placeholder(
                Some(&key.private_key),
            ) || (key.private_key.is_empty()
                && key
                    .extras
                    .get(secret_seal::KEY_PRIVATE_KEY_MARKER)
                    .and_then(|v| v.as_bool())
                    == Some(true));
            let preserve_existing_unreadable = existing_is_unreadable
                && (material.is_empty() || material == trim_key_field(&key.private_key));
            if !preserve_existing_unreadable {
                if material.is_empty()
                    || netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(material))
                {
                    return Err(DomainError::Import("Private key material is required.".into()));
                }
                key.private_key = private_key.to_owned();
            }
            let new_public = (!public_key.is_empty()).then(|| public_key.to_owned());
            if key.public_key != new_public {
                key.extras.remove("fingerprint");
                key.public_key = new_public;
            }
            key.certificate = (!certificate.is_empty()).then(|| certificate.to_owned());
        }
        key.label = label.to_owned();
        let cleared = passphrase.is_empty() && initial_passphrase.is_some_and(|s| !s.is_empty());
        let change = if !remember || cleared {
            key.passphrase = None;
            Some(None)
        } else if initial_passphrase == Some(passphrase) {
            None
        } else if !passphrase.is_empty() {
            key.passphrase = None;
            Some(Some(passphrase))
        } else {
            // An empty replacement keeps the existing credential, including imported legacy values.
            None
        };
        key.save_passphrase = Some(remember && !cleared);
        self.commit_ssh_key(id, proposed, change, initial_passphrase)
    }

    pub fn import_certificate(
        &mut self, label: &str, ca: &str, principals: &str, certificate: &str,
    ) -> Result<(), DomainError> {
        if label.trim().is_empty() || certificate.trim().is_empty() {
            return Err(DomainError::Import("Certificate label and content are required.".into()));
        }
        let detected = netcatty_domain::credentials::detect_ssh_key_type(None, Some(certificate.trim()));
        let mut extras = BTreeMap::new();
        extras.insert("caName".into(), ca.trim().into());
        extras.insert("principal".into(), principals.trim().into());
        let key = SshKey {
            id: Uuid::new_v4().to_string(), label: label.trim().into(),
            key_type: detected.key_type, key_size: detected.key_size,
            private_key: String::new(), public_key: None, certificate: Some(certificate.trim().into()),
            passphrase: None, save_passphrase: None, source: KeySource::Imported,
            category: KeyCategory::Certificate, created: Utc::now().timestamp_millis(),
            file_path: None, order: None, extras,
        };
        self.insert_ssh_key(&key, None)
    }

    pub(super) fn insert_ssh_key(&mut self, key: &SshKey, passphrase: Option<&str>) -> Result<(), DomainError> {
        let mut proposed = self.snapshot.clone();
        let mut inserted = key.clone();
        if inserted.order.is_none() {
            inserted.order = appended_order(proposed.payload.keys.iter().map(|k| k.order));
        }
        proposed.payload.keys.push(inserted);
        self.commit_ssh_key(&key.id, proposed, passphrase.map(Some), None)
    }

    /// Keep the visible key, its links and the last successful snapshot intact until
    /// the file is committed. Synchronize secret changes with host and CSV writers.
    pub(super) fn commit_ssh_key(
        &mut self,
        id: &str,
        mut proposed: SharedSnapshot,
        passphrase_edit: Option<Option<&str>>,
        initial_passphrase: Option<&str>,
    ) -> Result<(), DomainError> {
        let _guard = self.host_credential_lock()?;
        // A secret-only update does not change the JSON key row. Compare the
        // original under the same lock as the write so a stale form cannot undo it.
        if let Some(expected) = initial_passphrase {
            let key = self.snapshot.payload.keys.iter().find(|k| k.id == id)
                .ok_or_else(|| DomainError::Storage("This key is no longer available.".into()))?;
            let current = zeroize::Zeroizing::new(self.key_passphrase_for_edit(key)?);
            if current.as_str() != expected {
                return Err(DomainError::Storage(
                    KEYCHAIN_EDIT_CONFLICT.into(),
                ));
            }
        }
        let removed = !proposed.payload.keys.iter().any(|key| key.id == id);
        if removed {
            clear_ssh_key_references(&mut proposed.payload, id);
        }
        let secret_key = format!("key:{id}:passphrase");
        let private_secret_key = secret_seal::key_private_key_slot(id);
        let default_path = proposed
            .payload
            .keys
            .iter()
            .find(|key| key.id == id && key.source == KeySource::Reference)
            .and_then(|key| key.file_path.clone());
        let default_edit = passphrase_edit;
        let rollback = std::cell::RefCell::new(Vec::new());
        if let Some(next) = passphrase_edit {
            let previous = self.load_secret(&secret_key)?;
            if previous.as_deref() != next {
                self.set_optional_host_secret(&secret_key, next)?;
                rollback.borrow_mut().push((secret_key, previous));
            }
        }
        if removed {
            let previous_priv = self.load_secret(&private_secret_key)?;
            if previous_priv.is_some() {
                self.delete_secret(&private_secret_key)?;
                rollback.borrow_mut().push((private_secret_key, previous_priv));
            }
        } else if let Some(key) = proposed.payload.keys.iter_mut().find(|k| k.id == id) {
            if !self.store.shares_desktop()
                && key.source != KeySource::Reference
                && !key.private_key.is_empty()
                && !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(
                    &key.private_key,
                ))
            {
                let previous_priv = self.load_secret(&private_secret_key)?;
                if previous_priv.as_deref() != Some(key.private_key.as_str()) {
                    self.store_secret(&private_secret_key, &key.private_key)?;
                    rollback
                        .borrow_mut()
                        .push((private_secret_key, previous_priv));
                }
                key.extras
                    .insert(secret_seal::KEY_PRIVATE_KEY_MARKER.into(), true.into());
            }
        }
        proposed.payload.synced_at = Utc::now().timestamp_millis();
        proposed.payload.record_populated_collections();
        let previous = self.snapshot.payload.keys.iter().find(|key| key.id == id);
        let previous_disk = previous.cloned().map(|mut k| {
            secret_seal::project_key_for_disk(&mut k);
            k
        });
        let result = self.persist_window_checked_and_update(
            &proposed,
            false,
            |latest| {
                let latest_key = latest.payload.keys.iter().find(|key| key.id == id);
                if latest_key != previous && latest_key != previous_disk.as_ref() {
                    return Err(DomainError::Storage(
                        KEYCHAIN_EDIT_CONFLICT.into(),
                    ));
                }
                if let Some(key) = previous.filter(|key| removed && key.source == KeySource::Reference) {
                    self.stage_reference_deletion(key, &latest.payload.keys, &mut rollback.borrow_mut())?;
                }
                Ok(())
            },
            |latest| {
                if removed {
                    clear_ssh_key_references(&mut latest.payload, id);
                }
            },
        );
        if let Err(error) = result {
            let mut failure = None;
            for (key, previous) in rollback.into_inner().into_iter().rev() {
                if let Err(err) = self.set_optional_host_secret(&key, previous.as_deref()) {
                    failure = Some(err);
                }
            }
            return Err(failure.unwrap_or(error));
        }
        self.snapshot = proposed;
        if let Some(path) = default_path {
            match default_edit {
                Some(Some(value)) => self.save_default_key_passphrase(&path, value)?,
                Some(None) => self.remove_default_key_passphrase(&path)?,
                None => {}
            }
        }
        Ok(())
    }

    /// Match FileReader's BOM handling. A malformed comment must not discard
    /// the whole file, but never create a trust record from a lossy identifier.
    pub(crate) fn read_known_hosts_text(path: &Path) -> std::io::Result<String> {
        let bytes = fs::read(path)?;
        let (text, _, malformed) = encoding_rs::Encoding::for_bom(&bytes)
            .map(|(encoding, _)| encoding)
            .unwrap_or(encoding_rs::UTF_8)
            .decode(&bytes);
        if !malformed {
            return Ok(text.into_owned());
        }
        Ok(text.lines().filter(|line| {
            !line.split_whitespace().take(3).any(|field| field.contains(char::REPLACEMENT_CHARACTER))
        }).collect::<Vec<_>>().join("\n"))
    }

    /// Import entries from `~/.ssh/known_hosts` (or a custom path for tests), deduplicating
    /// by `(hostname, port, key_type)` per #15 #5.
    pub fn import_known_hosts_file(&mut self, path: Option<&Path>) -> Result<usize, DomainError> {
        let resolved = match path {
            Some(p) => p.to_path_buf(),
            None => {
                let home = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .ok_or_else(|| DomainError::Storage("HOME directory not set".into()))?;
                home.join(".ssh").join("known_hosts")
            }
        };
        let raw = Self::read_known_hosts_text(&resolved).map_err(|e| {
            DomainError::Storage(format!("read {}: {e}", resolved.display()))
        })?;
        self.import_known_hosts_str(&raw)
    }

    pub fn import_known_hosts_str(&mut self, content: &str) -> Result<usize, DomainError> {
        self.import_known_hosts_with_counts(content).map(|result| result.added)
    }

    pub(crate) fn import_known_hosts_with_counts(&mut self, content: &str) -> Result<KnownHostsImport, DomainError> {
        let now = Utc::now().timestamp_millis();
        let entries = parse_openssh_known_hosts(content, now);
        let parsed = entries.len();
        let candidates: Vec<_> = entries.into_iter()
            .filter(|h| !matches!(h.hostname.to_ascii_lowercase().as_str(),
                "github.com" | "gitlab.com" | "bitbucket.org" | "ssh.dev.azure.com" | "vs-ssh.visualstudio.com"))
            .collect();
        let filtered = parsed - candidates.len();
        if candidates.is_empty() {
            return Ok(KnownHostsImport { parsed, filtered, added: 0 });
        }
        let mut added = 0;
        let mut saved = Vec::new();
        let mut synced_at = 0;
        self.store.edit_snapshot(|latest| {
            let pins = &mut latest.payload.known_hosts;
            let existing: std::collections::HashSet<_> = pins.iter()
                .map(|h| (h.hostname.trim().to_ascii_lowercase(), h.port)).collect();
            let mut incoming = std::collections::HashSet::new();
            for entry in candidates {
                let endpoint = (entry.hostname.to_ascii_lowercase(), entry.port);
                if !existing.contains(&endpoint) && incoming.insert((endpoint, entry.key_type.clone())) {
                    pins.push(entry);
                    added += 1;
                }
            }
            if added > 0 { latest.payload.synced_at = now; }
            saved.clone_from(pins);
            synced_at = latest.payload.synced_at;
            Ok(())
        })?;
        let baseline = self.last_saved.get_mut();
        baseline.payload.known_hosts.clone_from(&saved);
        baseline.payload.synced_at = synced_at;
        self.snapshot.payload.known_hosts = saved;
        self.snapshot.payload.synced_at = synced_at;
        Ok(KnownHostsImport { parsed, filtered, added })
    }
}

// ---------------------------------------------------------------------------
// First-Run Seeding & Lossless Conversions
// ---------------------------------------------------------------------------


#[path = "key_ops_order.rs"]
mod key_ops_order;
pub(super) use key_ops_order::{appended_order, fill_order};

impl VaultRuntime {
    /// Mirror importOrReuseKey for a file reference. Never open the key or
    /// persist it separately from the host that requested it.
    pub(super) fn bind_host_reference(
        host: &mut Host,
        keys: &mut Vec<SshKey>,
        path: &str,
    ) -> Result<(), DomainError> {
        let path = path.trim();
        if path.is_empty() || path.contains(['\0', '\r', '\n']) {
            return Err(DomainError::Storage("Invalid SSH key path".into()));
        }
        let id = if let Some(key) = keys.iter().find(|k| {
            k.source == KeySource::Reference && k.file_path.as_deref() == Some(path)
        }) {
            key.id.clone()
        } else {
            let id = Uuid::new_v4().to_string();
            let order = keys.iter().enumerate().map(|(i,k)| k.order.unwrap_or(i as i64))
                .max().map_or(0, |i| i.saturating_add(1));
            keys.push(SshKey {
                id: id.clone(),
                label: path.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(path).to_owned(),
                file_path: Some(path.into()),
                source: KeySource::Reference,
                key_type: KeyType::Ed25519,
                category: KeyCategory::Key,
                private_key: String::new(),
                key_size: None, public_key: None, certificate: None,
                passphrase: None, save_passphrase: None,
                created: Utc::now().timestamp_millis(),
                order: Some(order),
                extras: Default::default(),
            });
            id
        };
        host.auth_method = Some(netcatty_domain::models::HostAuthMethod::Key);
        host.identity_file_id = Some(id);
        host.identity_file_paths = Some(vec![path.into()]);
        Ok(())
    }
}
