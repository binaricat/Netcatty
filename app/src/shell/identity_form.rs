mod note_import;
use super::*;
use crate::chrome::vault::keychain::{PendingKeychainDelete, trim_key_field};
use crate::runtime::vault_runtime::SshKeyGenerationOptions;
use netcatty_domain::models::{Identity, IdentityAuthMethod};

fn keychain_edit_error(error: netcatty_domain::DomainError, cx: &App) -> String {
    match error {
        netcatty_domain::DomainError::Storage(message)
            if message == crate::runtime::vault_runtime::KEYCHAIN_EDIT_CONFLICT =>
        {
            netcatty_ui::i18n::Messages::current(cx).text("keychain.error.editConflict").into()
        }
        other => other.to_string(),
    }
}

fn keychain_validation(key: &'static str, cx: &App) -> String {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let message = m.text(key);
    toast_error(message, Some(m.text("common.validation").into()));
    message.into()
}

impl NetcattyShell {
    pub(super) fn apply_identity_form(&mut self, action: &KeychainAction, cx: &App) -> bool {
        let page = &mut self.vault_subpages.keychain;
        let Some(vault) = self.vault_runtime.as_mut() else {
            return false;
        };
        if page.draft_conflict && matches!(action,
            KeychainAction::ConfirmSaveIdentityFull { .. } | KeychainAction::ConfirmEditKeyFull { .. }
        ) {
            let message = netcatty_ui::i18n::Messages::current(cx).text("keychain.error.editConflict");
            toast_error(message, None);
            page.status_banner = Some(message.into());
            return true;
        }
        let result = match action {
            KeychainAction::ConfirmSaveIdentityFull {
                edit_idx,
                label,
                username,
                domain,
                password,
                auth_kind,
                linked_key_id,
            } => {
                let (label, username) = (trim_key_field(label), trim_key_field(username));
                let domain = trim_key_field(domain);
                if label.is_empty() || username.is_empty() {
                    page.status_banner = Some(keychain_validation("keychain.validation.labelAndUsernameRequired", cx));
                    return true;
                }
                let old = edit_idx
                    .and_then(|idx| page.identities.get(idx))
                    .and_then(|entry| vault.payload().identities.iter().find(|i| i.id == entry.id));
                if edit_idx.is_some() && old.is_none() {
                    page.status_banner = Some("This identity is no longer available.".into());
                    return true;
                }
                let id = old
                    .map(|i| i.id.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let expected = page.identity_origin.as_ref()
                    .filter(|(origin, _)| origin == &id)
                    .map(|(_, secret)| secret.value())
                    .or_else(|| old.map(|_| page.identity_passwords.get(&id).map_or("", String::as_str)));
                let password_edit = (expected != Some(password.as_str()))
                    .then(|| (!password.is_empty()).then(|| password.clone()));
                let identity = Identity {
                    id: id.clone(),
                    label: label.into(),
                    username: username.into(),
                    domain: (!domain.is_empty()).then(|| domain.into()),
                    auth_method: match (linked_key_id, auth_kind.as_str()) {
                        (_, "Certificate") => IdentityAuthMethod::Certificate,
                        (_, "SSH Key" | "Key") | (Some(_), _) => IdentityAuthMethod::Key,
                        _ => IdentityAuthMethod::Password,
                    },
                    password: old.and_then(|i| i.password.clone()),
                    key_id: linked_key_id.clone(),
                    created: old
                        .map(|i| i.created)
                        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis()),
                    order: old.and_then(|i| i.order),
                    extras: old.map(|i| i.extras.clone()).unwrap_or_default(),
                };
                vault.edit_identity_checked(&id, Some(identity), password_edit, expected)
            }
            KeychainAction::DeleteIdentity(id) => vault.edit_identity_checked(
                id, None, None, Some(page.identity_passwords.get(id).map_or("", String::as_str)),
            ),
            KeychainAction::ConfirmPendingDelete => {
                let Some(PendingKeychainDelete::Identity { id, .. }) = &page.pending_delete else {
                    return false;
                };
                vault.edit_identity_checked(
                    id, None, None, Some(page.identity_passwords.get(id).map_or("", String::as_str)),
                )
            }
            _ => return false,
        };
        match result {
            Ok(()) => {
                let updated = vault.to_ui_subpages();
                self.vault_subpages.proxies.available_identities = updated.proxies.available_identities;
                if matches!(action, KeychainAction::ConfirmSaveIdentityFull { .. }) {
                    page.replace_identity_rows(updated.keychain);
                    page.apply(KeychainAction::CloseAside);
                    page.pending_delete = None;
                    page.status_banner = None;
                } else {
                    page.refresh_after_merge(updated.keychain);
                }
            }
            Err(error) => {
                let message = keychain_edit_error(error, cx);
                toast_error(message.clone(), None);
                page.status_banner = Some(message);
            }
        }
        true
    }

    fn finish_key_edit(&mut self, result: Result<(), netcatty_domain::DomainError>, cx: &App) {
        let page = &mut self.vault_subpages.keychain;
        match result {
            Ok(()) => {
                if let Some(vault) = &self.vault_runtime {
                    page.replace_key_rows(vault.to_ui_subpages().keychain);
                }
                page.apply(KeychainAction::CloseAside);
                page.status_banner = None;
            }
            Err(error) => {
                let message = keychain_edit_error(error, cx);
                toast_error(message.clone(), None);
                page.status_banner = Some(message);
            }
        }
    }

    /// Intercept real Keychain key generation, PEM/cert import, deletion, and public-key clipboard
    /// copy so UI forms persist real key material to `VaultRuntime` (`10a-071`, `10a-073`,
    /// `vault-010`, `vault-011`, `vault-012`, `vault-014`, `vault-106`, `vault-111`).
    pub(super) fn apply_keychain_action(
        &mut self,
        action: &KeychainAction,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            KeychainAction::OpenAside(crate::chrome::vault::keychain::KeychainAside::Generate) => {
                let page = &mut self.vault_subpages.keychain;
                page.key_private_pems.clear();
                crate::chrome::vault::keychain::clear_keychain_form(self.input_owner, cx);
                page.generate_save_passphrase_focus.get_or_insert_with(|| cx.focus_handle().tab_stop(true));
                page.fido_option_focus.get_or_insert_with(|| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
                false
            }
            KeychainAction::OpenAside(crate::chrome::vault::keychain::KeychainAside::Edit(index)) => {
                let page = &mut self.vault_subpages.keychain;
                let Some(vault) = self.vault_runtime.as_ref() else { return false };
                let Some(key) = page.keys.get(*index).and_then(|row| vault.payload().keys.iter().find(|k| k.id == row.id)) else {
                    page.status_banner = Some("This key is no longer available.".into());
                    return true;
                };
                let initial = if page.keeps_edit_draft(action) {
                    page.edit_passphrase.clone()
                } else {
                    match vault.key_passphrase_for_edit(key) {
                        Ok(value) => {
                            crate::chrome::vault::keychain::clear_keychain_form(self.input_owner, cx);
                            Some(crate::chrome::vault::keychain::EditPassphrase::new(value))
                        }
                        Err(error) => {
                            toast_error(error.to_string(), None);
                            return true;
                        }
                    }
                };
                page.key_private_pems.clear();
                if key.source != netcatty_domain::models::KeySource::Reference
                    && !netcatty_domain::credentials::needs_vault_stored_key_hydration(Some(key.source), Some(&key.private_key))
                {
                    page.key_private_pems.insert(key.id.clone(), key.private_key.clone());
                }
                page.apply(action.clone());
                page.edit_passphrase = initial;
                true
            }
            KeychainAction::OpenAside(_) | KeychainAction::CloseAside | KeychainAction::SelectTab(_) => {
                let page = &mut self.vault_subpages.keychain;
                if !page.keeps_edit_draft(action) {
                    crate::chrome::vault::keychain::clear_keychain_form(self.input_owner, cx);
                }
                page.key_private_pems.clear();
                false
            }
            KeychainAction::ConfirmImportCertificate { label, ca_name, principal, cert_pem } => {
                let Some(vr) = self.vault_runtime.as_mut() else { return false };
                let result = vr.import_certificate(label, ca_name, principal, cert_pem);
                self.finish_key_edit(result, cx);
                true
            }
            KeychainAction::ConfirmEditKeyFull { idx, label, private_key, public_key, certificate, passphrase, save_passphrase } => {
                let Some(vr) = self.vault_runtime.as_mut() else { return false };
                let page = &self.vault_subpages.keychain;
                let Some(row) = page.keys.get(*idx) else { return true };
                if !page.edit_origin.as_ref().is_some_and(|(id, _)| *id == row.id) { return true; }
                let result = vr.update_ssh_key_checked(
                    &row.id, label, private_key, public_key, certificate, passphrase,
                    *save_passphrase, page.edit_passphrase.as_ref().map(|p| p.value()),
                );
                self.finish_key_edit(result, cx);
                true
            }
            KeychainAction::Reorder { identities, source, target, after } => {
                let Some(vault) = self.vault_runtime.as_mut() else { return true };
                match vault.reorder_keychain(*identities, source, target, *after) {
                    Ok(Some(before)) => {
                        let rows = vault.to_ui_subpages().keychain;
                        let page = &mut self.vault_subpages.keychain;
                        if page.refresh_from_snapshot(rows, &before, vault.payload()) {
                            crate::chrome::vault::keychain::clear_keychain_form(self.input_owner, cx);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => { toast_error(error.to_string(), None); }
                }
                true
            }
            KeychainAction::CopyPublicKey(id) | KeychainAction::CopyPublicKeyInline(id) => {
                self.vault_subpages.keychain.context_menu = None;
                self.vault_subpages.keychain.aside_menu_open = false;
                let pub_key = self
                    .vault_subpages
                    .keychain
                    .keys
                    .iter()
                    .find(|k| k.id == *id)
                    .map(|k| k.public_key.clone())
                    .or_else(|| {
                        self.vault_runtime.as_ref().and_then(|vr| {
                            vr.payload()
                                .keys
                                .iter()
                                .find(|k| k.id == *id)
                                .and_then(|k| k.public_key.clone())
                        })
                    })
                    .unwrap_or_default();
                if pub_key.trim().is_empty() {
                    toast_error("No public key available to copy.", None);
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(pub_key));
                    // Only the button in ViewKeyPanel owns the two-second check.
                    // Menu copies leave any ongoing button feedback untouched.
                    if !matches!(action, KeychainAction::CopyPublicKeyInline(_)) {
                        return true;
                    }
                    let page = &mut self.vault_subpages.keychain;
                    page.copied_key_id = Some(id.clone());
                    page.copy_revision = page.copy_revision.wrapping_add(1);
                    let revision = page.copy_revision;
                    let timer = cx.background_executor().timer(std::time::Duration::from_secs(2));
                    cx.spawn(async move |this, cx| {
                        timer.await;
                        let _ = this.update(cx, |s, cx| {
                            let page = &mut s.vault_subpages.keychain;
                            if page.copy_revision == revision {
                                page.copied_key_id = None;
                                cx.notify();
                            }
                        });
                    }).detach();
                }
                true
            }
            KeychainAction::ConfirmGenerateKeyWith {
                label, passphrase, ..
            } => {
                let trimmed_label = label.trim();
                if trimmed_label.is_empty() {
                    self.vault_subpages.keychain.status_banner =
                        Some(keychain_validation("keychain.validation.labelRequired", cx));
                    return true;
                }
                let Some(vr) = self.vault_runtime.as_mut() else {
                    return false;
                };
                let algo = self.vault_subpages.keychain.generate_algo;
                let kt = match algo {
                    "RSA" => netcatty_domain::models::KeyType::Rsa,
                    "ECDSA" => netcatty_domain::models::KeyType::Ecdsa,
                    "ED25519-SK" => netcatty_domain::models::KeyType::Ed25519Sk,
                    "ECDSA-SK" => netcatty_domain::models::KeyType::EcdsaSk,
                    _ => netcatty_domain::models::KeyType::Ed25519,
                };
                let hardware = matches!(kt, netcatty_domain::models::KeyType::Ed25519Sk | netcatty_domain::models::KeyType::EcdsaSk);
                let page = &self.vault_subpages.keychain;
                let options = SshKeyGenerationOptions {
                    bits: page.generate_key_size,
                    remember_passphrase: page.generate_save_passphrase,
                    resident: page.generate_fido2_resident,
                    verify_required: page.generate_fido2_verify_required,
                };
                if hardware {
                    let page = &mut self.vault_subpages.keychain;
                    if page.is_generating { return true; }
                    let rev = page.form_rev;
                    let profile = vr.root_dir().to_owned();
                    let label = trimmed_label.to_string();
                    page.is_generating = true;
                    page.status_banner = None;
                    cx.spawn(async move |shell, cx| {
                        let prepared = cx.background_executor().spawn(async move {
                            VaultRuntime::prepare_generated_key(&label, kt, None, options)
                        }).await;
                        let _ = shell.update(cx, |shell, cx| {
                            let page = &mut shell.vault_subpages.keychain;
                            page.is_generating = false;
                            let Some(vault) = shell.vault_runtime.as_mut().filter(|v| v.root_dir() == profile) else {
                                cx.notify(); return;
                            };
                            let result = prepared.and_then(|key| vault.store_generated_key(&key, None));
                            let same_form = page.form_rev == rev && matches!(page.aside, Some(crate::chrome::vault::keychain::KeychainAside::Generate));
                            match result {
                                Ok(()) => {
                                    let saved = vault.to_ui_subpages().keychain;
                                    page.key_ranks = saved.key_ranks;
                                    page.key_sizes = saved.key_sizes;
                                    page.key_save_passphrase = saved.key_save_passphrase;
                                    page.keys = saved.keys;
                                    if same_form {
                                        page.apply(KeychainAction::CloseAside);
                                        page.status_banner = None;
                                        crate::chrome::vault::keychain::clear_keychain_form(shell.input_owner, cx);
                                    }
                                }
                                Err(err) => {
                                    let message = err.to_string();
                                    toast_error(message.clone(), Some(netcatty_ui::i18n::Messages::current(cx).text("keychain.error.keyGenerationTitle").into()));
                                    if same_form { page.status_banner = Some(message); }
                                }
                            }
                            cx.notify();
                        });
                    }).detach();
                    return true;
                }
                let page = &mut self.vault_subpages.keychain;
                let Some(request) = page.begin_software_generation() else { return true; };
                let profile = vr.root_dir().to_owned();
                let label = trimmed_label.to_owned();
                let pass = (!passphrase.is_empty()).then(|| passphrase.to_string());
                cx.spawn(async move |shell, cx| {
                    let (prepared, pass) = cx.background_executor().spawn(async move {
                        let prepared = VaultRuntime::prepare_generated_key(&label, kt, pass.as_deref(), options);
                        (prepared, pass)
                    }).await;
                    let _ = shell.update(cx, |shell, cx| {
                        let page = &mut shell.vault_subpages.keychain;
                        if !page.finish_software_generation(request) { return; }
                        cx.notify();
                        let Some(vault) = shell.vault_runtime.as_mut().filter(|v| v.root_dir() == profile) else { return; };
                        let result = prepared.and_then(|key| vault.store_generated_key(&key, pass.as_deref()));
                        match result {
                            Ok(()) => {
                                page.replace_key_rows(vault.to_ui_subpages().keychain);
                                page.apply(KeychainAction::CloseAside);
                                page.status_banner = None;
                                crate::chrome::vault::keychain::clear_keychain_form(shell.input_owner, cx);
                            }
                            Err(err) => {
                                toast_error(err.to_string(), Some(netcatty_ui::i18n::Messages::current(cx).text("keychain.error.keyGenerationTitle").into()));
                                page.status_banner = Some(err.to_string());
                            }
                        }
                    });
                }).detach();
                true
            }
            KeychainAction::ConfirmImportKeyWith {
                label,
                pem,
                file_path,
                passphrase,
            } => {
                let trimmed_label = label.trim();
                if trimmed_label.is_empty() || pem.trim().is_empty() {
                    self.vault_subpages.keychain.status_banner =
                        Some(keychain_validation("keychain.validation.labelAndPrivateKeyRequired", cx));
                    return true;
                }
                let Some(vr) = self.vault_runtime.as_mut() else {
                    return false;
                };
                let save_pass = self.vault_subpages.keychain.draft_import_save_passphrase;
                match vr.import_ssh_key_full(
                    trimmed_label,
                    pem,
                    None,
                    None,
                    (!file_path.trim().is_empty()).then(|| file_path.trim().to_string()),
                    (!passphrase.is_empty()).then_some(passphrase.as_str()),
                    save_pass,
                ) {
                    Ok(_) => {
                        let committed = vr.to_ui_subpages().keychain;
                        self.vault_subpages.keychain.replace_key_rows(committed);
                        self.vault_subpages.keychain.aside = None;
                        self.vault_subpages.keychain.status_banner = None;
                    }
                    Err(err) => {
                        toast_error(err.to_string(), None);
                        self.vault_subpages.keychain.status_banner = Some(err.to_string());
                    }
                }
                true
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
                let trimmed_label = label.trim();
                if trimmed_label.is_empty()
                    || (private_key.trim().is_empty() && certificate.trim().is_empty())
                {
                    self.vault_subpages.keychain.status_banner =
                        Some(keychain_validation("keychain.validation.labelAndPrivateKeyRequired", cx));
                    return true;
                }
                let Some(vr) = self.vault_runtime.as_mut() else {
                    return false;
                };
                match vr.create_keychain_entry(
                    trimmed_label,
                    private_key,
                    (!public_key.trim().is_empty()).then(|| public_key.trim().to_string()),
                    (!certificate.trim().is_empty()).then(|| certificate.trim().to_string()),
                    (!file_path.trim().is_empty()).then(|| file_path.trim().to_string()),
                    (!passphrase.is_empty()).then_some(passphrase.as_str()),
                    *save_passphrase,
                ) {
                    Ok(_) => {
                        let committed = vr.to_ui_subpages().keychain;
                        self.vault_subpages.keychain.replace_key_rows(committed);
                        self.vault_subpages.keychain.apply(KeychainAction::CloseAside);
                        self.vault_subpages.keychain.status_banner = None;
                    }
                    Err(err) => {
                        toast_error(err.to_string(), None);
                        self.vault_subpages.keychain.status_banner = Some(err.to_string());
                    }
                }
                true
            }
            KeychainAction::DeleteKey(_)
            | KeychainAction::ConfirmPendingDelete => {
                let page = &mut self.vault_subpages.keychain;
                let id = match action {
                    KeychainAction::DeleteKey(id) => id,
                    _ => match &page.pending_delete {
                        Some(PendingKeychainDelete::Key { id, .. }) => id,
                        _ => return false,
                    },
                };
                let Some(vault) = self.vault_runtime.as_mut() else {
                    return false;
                };
                match vault.delete_ssh_key(id) {
                    Ok(_) => {
                        page.refresh_after_merge(vault.to_ui_subpages().keychain);
                    }
                    Err(err) => page.status_banner = Some(keychain_edit_error(err, cx)),
                }
                true
            }
            _ => false,
        }
    }

    /// Real Notes Markdown clipboard copy, file and ZIP export (`10a-129`), and
    /// `.md`/`.markdown`/`.txt` file import (`10a-134`).
    pub(super) fn apply_notes_io_action(
        &mut self,
        action: &crate::chrome::vault::notes::NotesAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::chrome::vault::notes::NotesAction;
        match action {
            NotesAction::SetEditorFontSize(_) | NotesAction::SetCodeFontSize(_) | NotesAction::SetCodeFontFamily(_) => {
                self.vault_subpages.notes.apply(action.clone());
                let notes = &self.vault_subpages.notes;
                if let Some(runtime) = self.settings_runtime.as_mut() {
                    if let Err(error) = runtime.update_settings(|s| {
                        if matches!(action, NotesAction::SetCodeFontFamily(_)) {
                            s.note_font_family.clone_from(&notes.code_font_family);
                        } else if matches!(action, NotesAction::SetCodeFontSize(_)) {
                            s.note_code_font_size = Some(notes.code_font_size_px);
                        } else {
                            s.note_font_size = Some(notes.editor_font_size_px);
                        }
                    }) {
                        self.vault_subpages.notes.status_notice = Some(error.to_string());
                    }
                }
                cx.notify();
                true
            }
            NotesAction::RequestDelete(_) => {
                let previous = window.focused(cx);
                let controls = std::array::from_fn(|_| cx.focus_handle());
                window.focus(&controls[0], cx);
                self.vault_subpages.notes.delete_focus = Some((controls, previous));
                self.vault_subpages.notes.apply(action.clone());
                cx.notify();
                true
            }
            NotesAction::CancelDelete => {
                if let Some((_, Some(previous))) = self.vault_subpages.notes.delete_focus.take() {
                    window.focus(&previous, cx);
                }
                self.vault_subpages.notes.apply(action.clone());
                cx.notify();
                true
            }
            NotesAction::ConfirmDelete => {
                let Some(target) = self.vault_subpages.notes.delete_target.clone() else { return true };
                let mut kept_concurrent_edit = false;
                if let Some(vault) = self.vault_runtime.as_mut() {
                    match vault.delete_note_target(&target) {
                        Ok(kept) => kept_concurrent_edit = kept,
                        Err(error) => {
                            toast_error(format!("Could not delete: {error}"), None);
                            cx.notify();
                            return true;
                        }
                    }
                }
                self.vault_subpages.notes.apply(action.clone());
                if let Some(vault) = self.vault_runtime.as_ref() {
                    let mut committed = vault.to_ui_subpages().notes;
                    // Keep genuine unsaved drafts visible after refreshing the Notes catalog.
                    for note in &mut committed.notes {
                        if let Some((_, body)) = self.side_panel_state.notes.drafts.get(&note.id) {
                            note.markdown.clone_from(body);
                        }
                    }
                    self.vault_subpages.notes.notes = committed.notes;
                    self.vault_subpages.notes.groups = committed.groups;
                }
                if let Some((_, Some(previous))) = self.vault_subpages.notes.delete_focus.take() {
                    window.focus(&previous, cx);
                }
                if let crate::chrome::vault::notes::NoteDeleteTarget::Note(id) = target {
                    if kept_concurrent_edit {
                        self.vault_subpages.notes.selected_note_id = id;
                        toast_error("This note was edited in another window and was kept.", None);
                    } else {
                        self.side_panel_state.notes.open_by_tab.retain(|_, open| open != &id);
                        self.side_panel_state.notes.drafts.remove(&id);
                    }
                }
                // Another window may also have removed the local fallback note.
                self.vault_subpages.notes.validate_selection_after_delete();
                self.sync_side_panel_notes_from_vault();
                cx.notify();
                true
            }
            NotesAction::CopyMarkdown(id) => {
                self.vault_subpages.notes.export_menu_open = false;
                self.vault_subpages.notes.row_menu_note_id = None;
                if let Some(note) = self
                    .vault_subpages
                    .notes
                    .notes
                    .iter()
                    .find(|n| n.id == *id)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(note.markdown.clone()));
                    toast_success(netcatty_ui::i18n::Messages::current(cx).text("common.copied"), None);
                }
                true
            }
            NotesAction::ExportNotes | NotesAction::ExportSingleNote(_) | NotesAction::ExportGroup(_) => {
                self.flush_sidebar_note_draft(cx);
                self.download_notes(action, cx);
                true
            }
            NotesAction::ImportMarkdown | NotesAction::ImportMarkdownInGroup(_) => {
                self.begin_markdown_import(action, None, cx);
                true
            }
            NotesAction::OpenExternalLink(url) => {
                self.vault_subpages.notes.apply(NotesAction::ClosePopovers);
                let open_result = if let Some(opener) = &self.open_external_url {
                    opener(url)
                } else {
                    open::that_detached(url)
                };
                if let Err(error) = open_result {
                    toast_error(error.to_string(), None);
                }
                true
            }
            NotesAction::ConnectLinkedHost(host_id) => {
                let source = self.link_source_note();
                let before = self.active_tab_id.clone();
                self.vault_subpages.notes.apply(NotesAction::ClosePopovers);
                self.activate_vault_host(host_id.clone(), window, cx);
                if self.active_tab_id != before {
                    self.show_connected_source_note(source);
                } else if let Some(dialog) = self.protocol_dialog.as_mut().filter(|d| d.host.id == *host_id) {
                    // The picker owns this request, so cancel cannot leak it to another tab.
                    dialog.source_note = source;
                }
                true
            }
            NotesAction::ConnectSshLink {
                label,
                hostname,
                username,
                port,
            } => {
                self.vault_subpages.notes.apply(NotesAction::ClosePopovers);
                let source = self.link_source_note();
                let before = self.active_tab_id.clone();
                self.launch_ephemeral_ssh_note_link(
                    label.clone(),
                    hostname.clone(),
                    username.clone(),
                    *port,
                    cx,
                );
                if self.active_tab_id != before {
                    self.show_connected_source_note(source);
                }
                true
            }
            NotesAction::ToggleTree | NotesAction::ToggleWidth => {
                use crate::chrome::vault::notes::NotesLayout;
                self.vault_subpages.notes.apply(action.clone());
                let layout = self.vault_subpages.notes.layout;
                if let Some(settings) = self.settings_runtime.as_mut() {
                    if let Err(error) = settings.update_local_ui(
                        NotesLayout::STORAGE_KEY,
                        |saved: &mut NotesLayout| *saved = layout,
                    ) {
                        self.vault_subpages.notes.status_notice = Some(error.to_string());
                    }
                    self.last_settings_mtime = settings.settings_modified();
                }
                true
            }
            NotesAction::TogglePreviewMode | NotesAction::SetEditorMode(_) => {
                use crate::chrome::vault::notes::NoteEditorMode;
                self.vault_subpages.notes.apply(action.clone());
                let mode = self.vault_subpages.notes.editor_mode;
                if let Some(settings) = self.settings_runtime.as_mut() {
                    if let Err(error) = settings.update_local_ui(
                        NoteEditorMode::STORAGE_KEY,
                        |value: &mut String| *value = mode.storage_value().to_owned(),
                    ) {
                        self.vault_subpages.notes.status_notice = Some(error.to_string());
                    }
                    self.last_settings_mtime = settings.settings_modified();
                }
                true
            }
            NotesAction::SidebarBack
            | NotesAction::SelectNote(_)
            | NotesAction::SelectGroup(_)
            | NotesAction::TogglePinnedOnly
            | NotesAction::OpenGroupMenu(..)
            | NotesAction::ToggleModeMenu
            | NotesAction::ToggleExportMenu
            | NotesAction::ToggleOutline
            | NotesAction::SelectOutlineHeading { .. }
            | NotesAction::ToggleSearchPanel
            | NotesAction::SetSearchQuery(_)
            | NotesAction::ClearSearch
            | NotesAction::ToggleGroupExpanded(_)
            | NotesAction::ExpandAllGroups
            | NotesAction::CollapseAllGroups
            | NotesAction::ToggleNewFolderInput
            | NotesAction::BeginNewSubfolder(_)
            | NotesAction::BeginRenameGroup(_)
            | NotesAction::CancelRenameGroup
            | NotesAction::BeginRenameNote(_)
            | NotesAction::CancelRenameNote
            | NotesAction::ToggleRowMenu(..)
            | NotesAction::ToggleAddTagInput
            | NotesAction::OpenInsertDialog(_)
            | NotesAction::ToggleFormatMenu
            | NotesAction::ToggleHeadingMenu
            | NotesAction::ToggleTypographyMenu
            | NotesAction::ClosePopovers
            | NotesAction::DismissNotice => {
                self.vault_subpages.notes.apply(action.clone());
                true
            }
            _ => false,
        }
    }

    fn link_source_note(&self) -> Option<String> {
        if self.active_tab_id == VAULT_TAB_ID {
            Some(self.vault_subpages.notes.selected_note_id.clone())
        } else {
            let panel = &self.side_panel_state;
            panel.notes.open_by_tab.get(&panel.active_tab_id).cloned()
        }
    }

    pub(super) fn show_connected_source_note(&mut self, source: Option<String>) {
        let Some(note) = source.filter(|id| self.vault_subpages.notes.notes.iter().any(|n| &n.id == id)) else {
            return;
        };
        let panel = &mut self.side_panel_state;
        panel.open_tool(SidePanelTool::Notes);
        panel.notes.open_by_tab.insert(panel.active_tab_id.clone(), note.clone());
        panel.notes.selected_note_id = note;
        panel.notes.edit_mode = false;
        self.activate_sidebar_note_tree();
        self.refresh_sidebar_note_rows();
    }

    fn launch_ephemeral_ssh_note_link(
        &mut self,
        label: String,
        hostname: String,
        username: String,
        port: u16,
        cx: &mut Context<Self>,
    ) {
        let id = format!("note-ssh-{}", uuid::Uuid::new_v4());
        let resolved_port = if port == 0 { 22 } else { port };
        let mut host = netcatty_domain::models::Host {
            id: id.clone(),
            label: if label.trim().is_empty() {
                hostname.clone()
            } else {
                label
            },
            hostname,
            username,
            port: Some(resolved_port),
            created_at: Some(chrono::Utc::now().timestamp_millis()),
            protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
                netcatty_domain::models::BuiltInHostProtocol::Ssh,
            )),
            ssh_input_compatibility: Some(false),
            mosh_enabled: Some(false),
            et_enabled: Some(false),
            ..Default::default()
        };
        if let Some(settings) = self
            .settings_runtime
            .as_ref()
            .map(|rt| &rt.settings().terminal_settings)
        {
            if settings.temporary_connections_network_device_mode {
                host.device_type = Some("network".into());
            }
            if settings.temporary_connections_allow_legacy_algorithms {
                host.legacy_algorithms = Some(true);
            }
        }
        host.ephemeral = Some(true);
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let tab = WorkTabItem {
            id: format!("tab-{id}"),
            title: entry.label.clone(),
            kind: WorkTabKind::Ssh,
            distro: host.distro.clone(),
            host_id: None,
            address: Some(entry.vault_card_subtitle()),
            status: SessionStatus::Connecting,
        };
        self.transient_hosts.insert(tab.id.clone(), host);
        self.tabs.push(tab.clone());
        self.set_active_tab_id(tab.id.clone());
        self.ensure_live_session_for_tab(&tab, cx);
        self.persist_session_tabs(cx);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "identity_form_tests.rs"]
mod tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "vault_credential_tests.rs"]
mod credential_tests;

#[cfg(all(test, feature="ui-tests"))]
#[path="vault_keychain_tests.rs"]
mod vault_keychain_tests;
