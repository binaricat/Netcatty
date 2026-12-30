use super::*;
use netcatty_domain::models::KeyCategory;

impl KeychainState {
    pub fn replace_key_rows(&mut self, saved: KeychainState) {
        self.key_sizes = saved.key_sizes;
        self.key_ranks = saved.key_ranks;
        self.identity_ranks = saved.identity_ranks;
        self.keys = saved.keys;
        self.key_file_paths = saved.key_file_paths;
        self.key_save_passphrase = saved.key_save_passphrase;
        self.key_certificates = saved.key_certificates;
        self.key_private_pems.clear();
        self.identities = saved.identities;
        self.identity_domains = saved.identity_domains;
        self.identity_linked_key_ids = saved.identity_linked_key_ids;
        self.identity_passwords = saved.identity_passwords;
    }

    pub fn replace_identity_rows(&mut self, saved: KeychainState) {
        self.identity_ranks = saved.identity_ranks;
        self.identities = saved.identities;
        self.identity_domains = saved.identity_domains;
        self.identity_passwords = saved.identity_passwords;
        self.identity_linked_key_ids = saved.identity_linked_key_ids;
    }

    pub(crate) fn begin_software_generation(&mut self) -> Option<uuid::Uuid> {
        if self.is_generating { return None; }
        let request = uuid::Uuid::new_v4();
        self.software_request = Some(request);
        self.is_generating = true;
        self.status_banner = None;
        Some(request)
    }

    pub(crate) fn finish_software_generation(&mut self, request: uuid::Uuid) -> bool {
        if self.software_request != Some(request) { return false; }
        self.software_request = None;
        self.is_generating = false;
        true
    }

    pub(crate) fn keeps_edit_draft(&self, action: &KeychainAction) -> bool {
        let editor = match (self.aside, action) {
            (Some(_), KeychainAction::OpenAside(KeychainAside::ExportToHost(_))) => return true,
            (Some(KeychainAside::ExportToHost(_)), KeychainAction::OpenAside(KeychainAside::Edit(index))) => *index,
            _ => return false,
        };
        self.keys.get(editor).is_some_and(|key| {
            self.edit_origin.as_ref().is_some_and(|(id, _)| *id == key.id)
        })
    }

    pub fn apply(&mut self, action: KeychainAction) {
        if matches!(action, KeychainAction::OpenAside(_) | KeychainAction::CloseAside | KeychainAction::SelectTab(_)) {
            // File imports keep a second copy for the editor seed. Drop it when
            // leaving this draft instead of retaining it until the next import.
            self.import_sequence.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let pushing = matches!(action, KeychainAction::OpenAside(KeychainAside::ExportToHost(_)));
            if pushing {
                self.remember_export_parent();
            } else {
                self.export_history.clear();
                self.identity_origin = None;
                self.draft_import_label.clear();
                zeroize::Zeroize::zeroize(&mut self.draft_import_private_key);
                self.draft_import_public_key.clear();
                self.draft_import_certificate.clear();
                self.import_advanced = false;
                self.draft_import_save_passphrase = false;
                self.export_advanced_open = false;
                if self.export_script != DEFAULT_EXPORT_SCRIPT { self.export_script = DEFAULT_EXPORT_SCRIPT.into(); }
                self.export_picker = None;
            }
            self.restored_revision = None;
            self.aside_menu_open = false;
            if !self.keeps_edit_draft(&action) {
                if self.draft_conflict {
                    self.status_banner = None;
                    self.draft_conflict = false;
                }
                self.edit_origin = None;
                self.edit_passphrase = None;
            }
            // Revoke the pending save, not the external process or a hardware enrollment.
            if self.software_request.take().is_some() {
                self.is_generating = false;
            }
            if matches!(self.aside, Some(KeychainAside::Generate)) || matches!(action, KeychainAction::OpenAside(KeychainAside::Generate)) {
                self.status_banner = None;
            }
        }
        match action {
            KeychainAction::Reorder { .. } => {} // Committed by the shell under the vault lock.
            KeychainAction::SelectTab(tab) => {
                self.active_tab = tab;
                self.aside = None;
                self.new_key_menu_open = false;
            }
            KeychainAction::ToggleListMode => {
                self.list_mode = !self.list_mode;
                self.new_key_menu_open = false;
            }
            KeychainAction::CycleSearchFilter => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
            }
            KeychainAction::SetSearchQuery(q) => {
                self.search_query = q;
            }
            KeychainAction::ClearSearch => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
            }
            KeychainAction::ToggleAsideMenu => {
                let opening = !self.aside_menu_open;
                self.apply(KeychainAction::ClosePopovers);
                self.aside_menu_open = opening && matches!(self.aside,
                    Some(KeychainAside::ViewPublic(_) | KeychainAside::Identity(Some(_))));
            }
            KeychainAction::ToggleNewKeyMenu => {
                self.aside_menu_open = false;
                self.new_key_menu_open = !self.new_key_menu_open;
                self.context_menu = None;
                self.draft_identity_cred_popover_open = false;
            }
            KeychainAction::ClosePopovers => {
                self.aside_menu_open = false;
                self.new_key_menu_open = false;
                self.context_menu = None;
                self.draft_identity_cred_popover_open = false;
            }
            KeychainAction::OpenContextMenu(menu) => {
                self.aside_menu_open = false;
                self.new_key_menu_open = false;
                self.draft_identity_cred_popover_open = false;
                self.context_menu = Some(menu);
            }
            KeychainAction::BackFromExport => self.back_from_export(),
            KeychainAction::OpenAside(aside) => {
                self.context_menu = None;
                self.draft_identity_cred_popover_open = false;
                self.draft_identity_cred_picker_kind = None;
                self.copied_key_id = None;
                match aside {
                    KeychainAside::Generate => {
                        self.generate_algo = "ED25519";
                        self.generate_key_size = None;
                        self.generate_save_passphrase = false;
                        self.generate_fido2_resident = false;
                        self.generate_fido2_verify_required = false;
                    }
                    KeychainAside::Identity(opt_idx) => {
                        if let Some(existing) = opt_idx.and_then(|i| self.identities.get(i)) {
                            self.identity_origin = Some((
                                existing.id.clone(),
                                EditPassphrase::new(self.identity_passwords.get(&existing.id).cloned().unwrap_or_default()),
                            ));
                            self.draft_identity_auth_kind = existing.auth_kind.clone();
                            self.draft_identity_linked_key = existing.linked_key.clone();
                            let linked_id = self
                                .identity_linked_key_ids
                                .get(&existing.id)
                                .cloned()
                                .or_else(|| {
                                    existing.linked_key.as_deref().and_then(|lbl| {
                                        self.keys
                                            .iter()
                                            .find(|k| k.id == lbl || k.label == lbl)
                                            .map(|k| k.id.clone())
                                    })
                                });
                            self.draft_identity_linked_key_id = linked_id;
                        } else {
                            self.draft_identity_auth_kind = "Password".into();
                            self.draft_identity_linked_key = None;
                            self.draft_identity_linked_key_id = None;
                        }
                    }
                    KeychainAside::Edit(idx) if self.edit_origin.is_none() => {
                        self.edit_origin = self.keys.get(idx)
                            .map(|key| (key.id.clone(), self.form_rev.wrapping_add(1)));
                        self.draft_edit_save_passphrase = self
                            .keys
                            .get(idx)
                            .and_then(|k| self.key_save_passphrase.get(&k.id).copied())
                            .unwrap_or(false);
                    }
                    KeychainAside::ExportToHost(_) => {
                        self.export_host = None;
                        self.export_location = ".ssh".into();
                        self.export_filename = "authorized_keys".into();
                        self.export_picker = None;
                    }
                    _ => {}
                }
                self.aside = Some(aside);
                self.new_key_menu_open = false;
                self.form_rev = self.form_rev.wrapping_add(1);
            }
            KeychainAction::CloseAside => {
                self.aside = None;
                self.draft_identity_cred_popover_open = false;
                self.draft_identity_cred_picker_kind = None;
                self.export_picker = None;
            }
            KeychainAction::SelectGenerateAlgo(algo) => {
                self.generate_algo = algo;
                self.generate_key_size = match algo {
                    "RSA" | "RSA 4096" => Some(4096),
                    "ECDSA" | "ECDSA P-256" => Some(256),
                    _ => None,
                };
            }
            KeychainAction::SelectGenerateKeySize(bits) => {
                self.generate_key_size = Some(bits);
            }
            KeychainAction::ToggleFido2Resident => {
                self.generate_fido2_resident = !self.generate_fido2_resident;
            }
            KeychainAction::ToggleFido2VerifyRequired => {
                self.generate_fido2_verify_required = !self.generate_fido2_verify_required;
            }
            KeychainAction::ToggleGenerateSavePassphrase => {
                self.generate_save_passphrase = !self.generate_save_passphrase;
            }
            KeychainAction::ToggleImportAdvanced => self.import_advanced = !self.import_advanced,
            KeychainAction::ToggleImportSavePassphrase => {
                self.draft_import_save_passphrase = !self.draft_import_save_passphrase;
            }
            KeychainAction::PopulateImportFromFile { rev, label, private_key } => {
                if self.input_revision() != rev || self.aside != Some(KeychainAside::Import) {
                    return;
                }
                self.draft_import_label = label;
                zeroize::Zeroize::zeroize(&mut self.draft_import_private_key);
                self.draft_import_private_key = private_key;
            }
            KeychainAction::ToggleEditSavePassphrase => {
                self.draft_edit_save_passphrase = !self.draft_edit_save_passphrase;
            }
            KeychainAction::CopyPublicKey(_) | KeychainAction::CopyPublicKeyInline(_) => {
                self.context_menu = None;
                self.aside_menu_open = false;
            }
            KeychainAction::ConfirmGenerateKey => {
                let n = self.keys.len() + 1;
                let is_fido2 = self.generate_algo.contains("FIDO2")
                    || self.generate_algo.contains("-SK");
                let key_id = uuid::Uuid::new_v4().to_string();
                if let Some(bits) = self.generate_key_size {
                    self.key_sizes.insert(key_id.clone(), bits);
                }
                self.keys.push(SshKeyEntry {
                    category: KeyCategory::Key,
                    id: key_id,
                    label: format!("generated-key-{n}"),
                    key_type: self.generate_algo.to_string(),
                    fingerprint: String::new(),
                    public_key: String::new(),
                    has_passphrase: !is_fido2 && self.generate_save_passphrase,
                    is_fido2,
                    resident: is_fido2 && self.generate_fido2_resident,
                    used_by_hosts: 0,
                });
                self.aside = None;
                self.status_banner = None;
            }
            KeychainAction::ConfirmGenerateKeyWith {
                label,
                passphrase,
                comment,
            } => {
                let clean_label = label.trim();
                if clean_label.is_empty() {
                    self.status_banner = Some("Please enter a key label.".into());
                    return;
                }
                let is_fido2 = self.generate_algo.contains("FIDO2")
                    || self.generate_algo.contains("-SK");
                let clean_comment = comment.trim();
                let _pub_comment = if clean_comment.is_empty() {
                    format!("{clean_label}@netcatty")
                } else {
                    clean_comment.to_string()
                };
                let key_id = uuid::Uuid::new_v4().to_string();
                if let Some(bits) = self.generate_key_size {
                    self.key_sizes.insert(key_id.clone(), bits);
                }
                if !is_fido2 && self.generate_save_passphrase {
                    self.key_save_passphrase.insert(key_id.clone(), true);
                }
                self.keys.push(SshKeyEntry {
                    category: KeyCategory::Key,
                    id: key_id,
                    label: clean_label.to_string(),
                    key_type: self.generate_algo.to_string(),
                    fingerprint: String::new(),
                    public_key: String::new(),
                    has_passphrase: !is_fido2 && !passphrase.is_empty(),
                    is_fido2,
                    resident: is_fido2 && self.generate_fido2_resident,
                    used_by_hosts: 0,
                });
                self.aside = None;
                self.status_banner = None;
            }
            KeychainAction::ConfirmImportKeyWith {
                label,
                pem,
                file_path,
                passphrase,
            } => {
                self.apply(KeychainAction::ConfirmImportKeyFull {
                    label,
                    private_key: pem,
                    public_key: String::new(),
                    certificate: String::new(),
                    file_path,
                    passphrase,
                    save_passphrase: self.draft_import_save_passphrase,
                });
            }
            KeychainAction::ConfirmImportKeyFull {
                label,
                private_key,
                public_key,
                certificate,
                file_path,
                passphrase,
                save_passphrase,
            } => {
                let clean_path = file_path.trim();
                let pem_content = if !private_key.trim().is_empty() {
                    private_key.trim().to_string()
                } else if !clean_path.is_empty() {
                    let expanded = if let Some(rest) = clean_path.strip_prefix("~/") {
                        std::env::var_os("HOME")
                            .map(|h| std::path::PathBuf::from(h).join(rest))
                            .unwrap_or_else(|| std::path::PathBuf::from(clean_path))
                    } else {
                        std::path::PathBuf::from(clean_path)
                    };
                    std::fs::read_to_string(&expanded).unwrap_or_default()
                } else {
                    String::new()
                };

                let clean_label = label.trim();
                let final_label = if !clean_label.is_empty() {
                    clean_label.to_string()
                } else if !clean_path.is_empty() {
                    std::path::Path::new(clean_path)
                        .file_name()
                        .map(|f| strip_key_filename_extension(&f.to_string_lossy()))
                        .unwrap_or_default()
                } else {
                    String::new()
                };

                if final_label.trim().is_empty() || pem_content.trim().is_empty() {
                    self.status_banner =
                        Some("Label and private key material are required to import a key.".into());
                    return;
                }

                let pub_trimmed = public_key.trim().to_string();
                let cert_trimmed = certificate.trim().to_string();
                let detected = detect_ssh_key_type(
                    Some(pem_content.as_str()),
                    (!pub_trimmed.is_empty()).then_some(pub_trimmed.as_str()),
                );
                let is_fido2 = detected.key_type.as_str().ends_with("-SK");

                let key_id = uuid::Uuid::new_v4().to_string();
                self.key_private_pems.insert(key_id.clone(), pem_content);
                if !cert_trimmed.is_empty() {
                    self.key_certificates.insert(key_id.clone(), cert_trimmed);
                }
                if !clean_path.is_empty() {
                    self.key_file_paths
                        .insert(key_id.clone(), clean_path.to_string());
                }
                if save_passphrase {
                    self.key_save_passphrase.insert(key_id.clone(), true);
                }
                if let Some(bits) = detected.key_size {
                    self.key_sizes.insert(key_id.clone(), bits);
                }

                self.keys.push(SshKeyEntry {
                    category: if self.key_certificates.contains_key(&key_id) { KeyCategory::Certificate } else { KeyCategory::Key },
                    id: key_id,
                    label: final_label.clone(),
                    key_type: detected.key_type.as_str().to_string(),
                    fingerprint: String::new(),
                    public_key: pub_trimmed,
                    has_passphrase: !passphrase.is_empty(),
                    is_fido2,
                    resident: false,
                    used_by_hosts: 0,
                });
                self.aside = None;
                self.status_banner = Some(format!("Imported SSH key `{final_label}` into Keychain."));
            }
            KeychainAction::ConfirmImportCertificate {
                label,
                ca_name: _,
                principal: _,
                cert_pem,
            } => {
                let clean_label = label.trim();
                if clean_label.is_empty() {
                    self.status_banner = Some("Certificate label is required.".into());
                    return;
                }
                let final_label = clean_label.to_string();
                if cert_pem.trim().is_empty() {
                    self.status_banner = Some("Certificate content is required.".into());
                    return;
                }
                let cert_id = uuid::Uuid::new_v4().to_string();
                self.key_certificates.insert(cert_id.clone(), cert_pem.trim().to_string());
                self.keys.push(SshKeyEntry {
                    category: KeyCategory::Certificate,
                    id: cert_id,
                    label: final_label,
                    key_type: resolve_imported_key_type("", Some(&cert_pem)).into(),
                    public_key: String::new(),
                    fingerprint: String::new(),
                    has_passphrase: false,
                    is_fido2: false,
                    resident: false,
                    used_by_hosts: 0,
                });
                self.aside = None;
                self.status_banner = None;
            }
            KeychainAction::ConfirmEditKey {
                idx,
                label,
                comment,
                passphrase,
            } => {
                let clean_label = label.trim();
                if clean_label.is_empty() {
                    self.status_banner = Some("Key label is required.".into());
                    return;
                }
                if let Some(k) = self.keys.get_mut(idx) {
                    k.label = clean_label.to_string();
                    let clean_comment = comment.trim();
                    if !clean_comment.is_empty() {
                        let parts: Vec<&str> = k.public_key.split_whitespace().collect();
                        if parts.len() >= 2 {
                            k.public_key = format!("{} {} {clean_comment}", parts[0], parts[1]);
                        }
                    }
                    if !passphrase.is_empty() {
                        k.has_passphrase = true;
                    }
                    self.status_banner = Some(format!("Updated key `{}`.", k.label));
                }
                self.aside = None;
            }
            KeychainAction::ConfirmEditKeyFull {
                idx,
                label,
                private_key,
                public_key,
                certificate,
                passphrase,
                save_passphrase,
            } => {
                if trim_key_field(&label).is_empty() {
                    self.status_banner = Some("Key label is required.".into());
                    return;
                }
                let Some(existing_id) = self.keys.get(idx).map(|k| k.id.clone()) else {
                    return;
                };
                let is_reference = self.key_file_paths.contains_key(&existing_id)
                    && !self.key_private_pems.contains_key(&existing_id);
                if !is_reference && trim_key_field(&private_key).is_empty() {
                    self.status_banner = Some("Private key is required for managed keys.".into());
                    return;
                }
                if !is_reference {
                    self.key_private_pems
                        .insert(existing_id.clone(), private_key);
                    if certificate.is_empty() {
                        self.key_certificates.remove(&existing_id);
                    } else {
                        self.key_certificates.insert(existing_id.clone(), certificate);
                    }
                }
                self.key_save_passphrase
                    .insert(existing_id.clone(), save_passphrase);
                if let Some(k) = self.keys.get_mut(idx) {
                    k.label = label;
                    if !is_reference {
                        k.public_key = public_key;
                    }
                    if !passphrase.is_empty() {
                        k.has_passphrase = true;
                    }
                    self.status_banner = Some(format!("Updated key `{}`.", k.label));
                }
                self.aside = None;
            }
            KeychainAction::OpenExportPicker => {
                self.export_picker_revision = self.export_picker_revision.wrapping_add(1);
                self.export_picker = Some(TargetPicker::new("keychain-export".into(),TargetKind::SingleHost,false));
            }
            KeychainAction::ExportPicker(action) => {
                if let Some(picker) = self.export_picker.as_mut() {
                    match action {
                        HostPickerAction::Hosts(ids) if ids.len() == 1 => {
                            self.export_host = ids.into_iter().next();
                            self.export_picker = None;
                        }
                        HostPickerAction::Close => self.export_picker = None,
                        navigation => picker.navigate(navigation),
                    }
                }
            }
            KeychainAction::SetExportLocation(loc) => {
                self.export_location = loc;
            }
            KeychainAction::SetExportFilename(name) => {
                self.export_filename = name;
            }
            KeychainAction::ToggleExportAdvanced => {
                self.export_advanced_open = !self.export_advanced_open;
            }
            KeychainAction::SetExportScript(script) => {
                self.export_script = script;
            }
            // Only the shell can report a completed write to the selected remote host.
            KeychainAction::ConfirmExport { .. } => {}
            KeychainAction::SetDraftIdentityAuthKind(kind) => {
                self.draft_identity_auth_kind = kind;
            }
            KeychainAction::SetDraftIdentityLinkedKey(key_label) => {
                self.draft_identity_linked_key = key_label.clone();
                self.draft_identity_linked_key_id = key_label.and_then(|lbl| {
                    self.keys
                        .iter()
                        .find(|k| k.id == lbl || k.label == lbl)
                        .map(|k| k.id.clone())
                });
            }
            KeychainAction::ToggleIdentityCredPopover => {
                self.draft_identity_cred_popover_open = !self.draft_identity_cred_popover_open;
            }
            KeychainAction::SelectIdentityCredPickerKind(kind) => {
                self.draft_identity_cred_picker_kind = kind;
                self.draft_identity_cred_popover_open = false;
            }
            KeychainAction::SetDraftIdentityLinkedCredential { key_id, auth_kind } => {
                self.draft_identity_linked_key_id = key_id.clone();
                self.draft_identity_linked_key = key_id.and_then(|id| {
                    self.keys
                        .iter()
                        .find(|k| k.id == id)
                        .map(|k| k.label.clone())
                });
                self.draft_identity_auth_kind = auth_kind;
                self.draft_identity_cred_picker_kind = None;
                self.draft_identity_cred_popover_open = false;
            }
            KeychainAction::ConfirmSaveIdentity => {
                if let Some(KeychainAside::Identity(None)) = self.aside {
                    let n = self.identities.len() + 1;
                    self.identities.push(IdentityEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        label: format!("Identity #{n}"),
                        username: "user".into(),
                        auth_kind: "Password".into(),
                        linked_key: None,
                        used_by_hosts: 0,
                    });
                    self.status_banner = Some("Saved identity to Keychain.".into());
                }
                self.aside = None;
            }
            KeychainAction::ConfirmSaveIdentityWith {
                edit_idx,
                label,
                username,
                auth_kind,
                password,
                linked_key,
            } => {
                let linked_key_id = linked_key.as_deref().and_then(|lbl| {
                    self.keys
                        .iter()
                        .find(|k| k.id == lbl || k.label == lbl)
                        .map(|k| k.id.clone())
                });
                self.apply(KeychainAction::ConfirmSaveIdentityFull {
                    edit_idx,
                    label,
                    username,
                    domain: String::new(),
                    password,
                    auth_kind,
                    linked_key_id,
                });
            }
            KeychainAction::ConfirmSaveIdentityFull {
                edit_idx,
                label,
                username,
                domain,
                password,
                auth_kind,
                linked_key_id,
            } => {
                let clean_label = trim_key_field(&label);
                let clean_user = trim_key_field(&username);
                if clean_label.is_empty() || clean_user.is_empty() {
                    self.status_banner = Some("Identity label and username are required.".into());
                    return;
                }
                let resolved_label = linked_key_id.as_deref().and_then(|id| {
                    self.keys
                        .iter()
                        .find(|k| k.id == id)
                        .map(|k| k.label.clone())
                });
                // Unlinking explicitly sets Password. An imported identity can
                // retain key authentication without a local credential ID.
                let final_auth = auth_kind;

                let ident_id = if let Some(idx) = edit_idx {
                    if let Some(ident) = self.identities.get_mut(idx) {
                        ident.label = clean_label.to_string();
                        ident.username = clean_user.to_string();
                        ident.auth_kind = final_auth;
                        ident.linked_key = resolved_label;
                        self.status_banner = Some(format!("Updated identity `{}`.", ident.label));
                        ident.id.clone()
                    } else {
                        return;
                    }
                } else {
                    let new_id = uuid::Uuid::new_v4().to_string();
                    self.identities.push(IdentityEntry {
                        id: new_id.clone(),
                        label: clean_label.to_string(),
                        username: clean_user.to_string(),
                        auth_kind: final_auth,
                        linked_key: resolved_label,
                        used_by_hosts: 0,
                    });
                    self.status_banner = Some(format!("Saved identity `{clean_label}`."));
                    new_id
                };

                let clean_domain = trim_key_field(&domain);
                if clean_domain.is_empty() {
                    self.identity_domains.remove(&ident_id);
                } else {
                    self.identity_domains
                        .insert(ident_id.clone(), clean_domain.to_string());
                }
                if password.is_empty() {
                    self.identity_passwords.remove(&ident_id);
                } else {
                    self.identity_passwords.insert(ident_id.clone(), password);
                }
                if let Some(kid) = linked_key_id {
                    self.identity_linked_key_ids.insert(ident_id, kid);
                } else {
                    self.identity_linked_key_ids.remove(&ident_id);
                }
                self.aside = None;
            }
            KeychainAction::RequestDeleteKey(id) => {
                self.context_menu = None;
                if let Some(k) = self.keys.iter().find(|k| k.id == id) {
                    self.pending_delete = Some(PendingKeychainDelete::Key {
                        id: k.id.clone(),
                        label: k.label.clone(),
                    });
                }
            }
            KeychainAction::RequestDeleteIdentity(id) => {
                self.context_menu = None;
                if let Some(i) = self.identities.iter().find(|i| i.id == id) {
                    self.pending_delete = Some(PendingKeychainDelete::Identity {
                        id: i.id.clone(),
                        label: i.label.clone(),
                    });
                }
            }
            KeychainAction::CancelDelete => {
                self.pending_delete = None;
            }
            KeychainAction::ConfirmPendingDelete => {
                if let Some(target) = self.pending_delete.take() {
                    match target {
                        PendingKeychainDelete::Key { id, .. } => {
                            self.apply(KeychainAction::DeleteKey(id));
                        }
                        PendingKeychainDelete::Identity { id, .. } => {
                            self.apply(KeychainAction::DeleteIdentity(id));
                        }
                    }
                }
            }
            KeychainAction::DeleteKey(id) => {
                if let Some(index) = self.keys.iter().position(|entry| entry.id == id) {
                    self.keys.remove(index);
                    self.removed_row(KeychainContextTarget::Key(index));
                }
                self.key_ranks.remove(&id);
                self.key_private_pems.remove(&id);
                self.key_certificates.remove(&id);
                self.key_save_passphrase.remove(&id);
                self.key_file_paths.remove(&id);
                self.key_sizes.remove(&id);
            }
            KeychainAction::DeleteIdentity(id) => {
                if let Some(index) = self.identities.iter().position(|entry| entry.id == id) {
                    self.identities.remove(index);
                    self.removed_row(KeychainContextTarget::Identity(index));
                }
                self.identity_ranks.remove(&id);
                self.identity_domains.remove(&id);
                self.identity_passwords.remove(&id);
                self.identity_linked_key_ids.remove(&id);
            }
        }
    }
}

