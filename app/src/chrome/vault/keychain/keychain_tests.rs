use super::*;

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_EXPORT_SCRIPT, IdentityCredentialKind, KeychainAction, KeychainAside,
        KeychainContextMenu, KeychainContextTarget, KeychainState, PendingKeychainDelete,
        SK_ECDSA_NISTP256, SK_SSH_ED25519, detect_ssh_key_type, has_exportable_public_key,
        is_keychain_export_disabled, resolve_imported_key_type, should_show_identity_section,
        should_show_key_section, should_show_search_no_results, strip_key_filename_extension,
    };

    fn encode_base64_for_test(input: &[u8]) -> String {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in input.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(b2 & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    fn make_openssh_pem_with_algo(algo: &str) -> String {
        let mut body = Vec::new();
        body.extend_from_slice(b"openssh-key-v1\0");
        // cipher = "none", kdf = "none", kdf_options = ""
        for field in [b"none".as_slice(), b"none".as_slice(), b"".as_slice()] {
            body.extend_from_slice(&(field.len() as u32).to_be_bytes());
            body.extend_from_slice(field);
        }
        // num keys = 1
        body.extend_from_slice(&1u32.to_be_bytes());
        // public key blob containing ssh-string(algo)
        let mut pub_blob = Vec::new();
        pub_blob.extend_from_slice(&(algo.len() as u32).to_be_bytes());
        pub_blob.extend_from_slice(algo.as_bytes());
        body.extend_from_slice(&(pub_blob.len() as u32).to_be_bytes());
        body.extend_from_slice(&pub_blob);

        let b64 = encode_base64_for_test(&body);
        format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{b64}\n-----END OPENSSH PRIVATE KEY-----\n")
    }

    #[test]
    fn closed_software_generation_cannot_finish_a_reopened_form() {
        let mut state = KeychainState::default();
        state.apply(KeychainAction::OpenAside(KeychainAside::Generate));
        let old = state.begin_software_generation().unwrap();
        state.apply(KeychainAction::CloseAside);
        state.apply(KeychainAction::OpenAside(KeychainAside::Generate));
        let current = state.begin_software_generation().unwrap();
        assert!(!state.finish_software_generation(old));
        assert!(state.is_generating);
        assert!(state.begin_software_generation().is_none());
        assert!(state.finish_software_generation(current));
        assert!(!state.finish_software_generation(current));
        assert!(!state.finish_software_generation(old));
        state.status_banner = Some("failed".into());
        state.apply(KeychainAction::CloseAside);
        assert!(state.status_banner.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn delayed_ssh_keygen_completion_after_close_cannot_finish_reopened_form() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let shim_dir = dir.path().join("bin");
        std::fs::create_dir_all(&shim_dir).unwrap();
        let release_file = dir.path().join("release");
        let shim = shim_dir.join("ssh-keygen");
        let script = format!(
            "#!/bin/sh\nwhile [ ! -f \"{}\" ]; do sleep 0.02; done\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-f\" ]; then shift; out=\"$1\"; fi\n  shift\ndone\nprintf -- '-----BEGIN OPENSSH PRIVATE KEY-----\\nfixture\\n-----END OPENSSH PRIVATE KEY-----\\n' > \"$out\"\nprintf -- 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFixture fixture@test\\n' > \"${{out}}.pub\"\n",
            release_file.display()
        );
        std::fs::write(&shim, script).unwrap();
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut state = KeychainState::default();
        state.apply(KeychainAction::OpenAside(KeychainAside::Generate));
        let stale_req = state.begin_software_generation().unwrap();

        let out_path = dir.path().join("id_stale");
        let mut child = std::process::Command::new(&shim)
            .args(["-t", "ed25519", "-N", "", "-f", out_path.to_str().unwrap()])
            .spawn()
            .unwrap();

        // User closes and reopens the Generate form while the stale ssh-keygen is still running.
        state.apply(KeychainAction::CloseAside);
        state.apply(KeychainAction::OpenAside(KeychainAside::Generate));
        let fresh_req = state.begin_software_generation().unwrap();

        // Now release the delayed fake ssh-keygen subprocess and wait for it to succeed.
        std::fs::write(&release_file, b"go").unwrap();
        assert!(child.wait().unwrap().success());
        assert!(out_path.exists() && dir.path().join("id_stale.pub").exists());

        // The late-completing stale request MUST be rejected and keep the reopened form busy.
        assert!(!state.finish_software_generation(stale_req));
        assert!(state.is_generating);
        // Only the reopened form's own request can finish it.
        assert!(state.finish_software_generation(fresh_req));
        assert!(!state.is_generating);
    }

    #[test]
    fn keychain_default_has_zero_demo_fixtures() {
        let state = KeychainState::default();
        assert!(state.keys.is_empty());
        assert!(state.key_certificates.is_empty());
        assert!(state.identities.is_empty());
        assert!(state.export_picker.is_none());
        assert!(state.export_host.is_none());
        assert_eq!(state.export_location, ".ssh");
        assert_eq!(state.export_filename, "authorized_keys");
        assert_eq!(state.export_script, DEFAULT_EXPORT_SCRIPT);
    }

    #[test]
    fn keychain_detect_ssh_key_type_matches_official_utils_test() {
        // Ported from `components/keychain/utils.test.ts:19-50` & `domain/keyTypeDetect.ts`
        let ed_sk_pem = make_openssh_pem_with_algo(SK_SSH_ED25519);
        assert!(!ed_sk_pem.contains("@openssh.com"));
        assert_eq!(resolve_imported_key_type(&ed_sk_pem, None), "ED25519-SK");

        let ecdsa_sk_pem = make_openssh_pem_with_algo(SK_ECDSA_NISTP256);
        assert_eq!(resolve_imported_key_type(&ecdsa_sk_pem, None), "ECDSA-SK");

        let p384_pem = make_openssh_pem_with_algo("ecdsa-sha2-nistp384");
        let p384 = detect_ssh_key_type(Some(&p384_pem), None);
        assert_eq!(p384.key_type.as_str(), "ECDSA");
        assert_eq!(p384.key_size, Some(384));

        let rsa_openssh = make_openssh_pem_with_algo("ssh-rsa");
        assert_eq!(detect_ssh_key_type(Some(&rsa_openssh), None).key_type.as_str(), "RSA");

        let rsa_legacy = "-----BEGIN RSA PRIVATE KEY-----\nMII\n-----END RSA PRIVATE KEY-----";
        assert_eq!(resolve_imported_key_type(rsa_legacy, None), "RSA");

        let soft_default = "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----";
        assert_eq!(resolve_imported_key_type(soft_default, None), "ED25519");

        assert_eq!(strip_key_filename_extension("deploy_prod.PEM"), "deploy_prod");
        assert_eq!(strip_key_filename_extension("id_ed25519.key"), "id_ed25519");
        assert_eq!(strip_key_filename_extension("id_rsa"), "id_rsa");
        assert_eq!(strip_key_filename_extension(".PEM"), "");
        assert_eq!(strip_key_filename_extension("工程.key.PpK"), "工程.key");
    }

    #[test]
    fn keychain_export_disabled_predicate_matches_official_domain() {
        // Ported from `domain/keychainExport.ts:1-25`
        assert!(!has_exportable_public_key(None));
        assert!(!has_exportable_public_key(Some("   ")));
        assert!(has_exportable_public_key(Some("ssh-ed25519 AAAAC3 user@host")));

        assert!(is_keychain_export_disabled(
            None,
            ".ssh",
            "authorized_keys",
            Some("ssh-ed25519 AAAAC3"),
            false
        ));
        assert!(is_keychain_export_disabled(
            Some("host-1"),
            "",
            "authorized_keys",
            Some("ssh-ed25519 AAAAC3"),
            false
        ));
        assert!(is_keychain_export_disabled(
            Some("host-1"),
            ".ssh",
            "authorized_keys",
            Some(""),
            false
        ));
        assert!(is_keychain_export_disabled(
            Some("host-1"),
            ".ssh",
            "authorized_keys",
            Some("ssh-ed25519 AAAAC3"),
            true
        ));
        assert!(!is_keychain_export_disabled(
            Some("host-1"),
            ".ssh",
            "authorized_keys",
            Some("ssh-ed25519 AAAAC3"),
            false
        ));
    }

    #[test]
    fn keychain_section_visibility_matches_official_utils() {
        assert!(should_show_key_section(0, 0));
        assert!(!should_show_identity_section(0, 0, 0, ""));
        assert!(!should_show_key_section(1, 0));
        assert!(should_show_identity_section(1, 1, 0, ""));
        assert!(!should_show_identity_section(1, 0, 1, "ed25519"));
        assert!(should_show_key_section(1, 1));
        assert!(should_show_search_no_results("missing", 0, 2));
        assert!(!should_show_search_no_results("", 0, 2));
    }

    #[test]
    fn keychain_new_key_menu_and_context_menu_dismiss_cleanly() {
        let mut state = KeychainState::default();
        assert!(!state.new_key_menu_open);
        state.apply(KeychainAction::ToggleNewKeyMenu);
        assert!(state.new_key_menu_open);
        state.apply(KeychainAction::ToggleNewKeyMenu);
        assert!(!state.new_key_menu_open);
        state.apply(KeychainAction::OpenContextMenu(KeychainContextMenu {
            target: KeychainContextTarget::Key(0),
            position: (120.0, 200.0),
        }));
        assert!(state.context_menu.is_some());
        state.apply(KeychainAction::ClosePopovers);
        assert!(!state.new_key_menu_open);
        assert!(state.context_menu.is_none());
    }

    #[test]
    fn keychain_export_stack_skips_deleted_keys_and_resumes_generation() {
        use KeychainAction::{BackFromExport, DeleteKey, OpenAside};
        use KeychainAside::{ExportToHost, Generate};
        let mut state = KeychainState::default();
        for label in ["A", "B"] {
            state.apply(KeychainAction::ConfirmGenerateKeyWith {
                label: label.into(),
                passphrase: String::new(),
                comment: String::new(),
            });
        }
        let deleted = state.keys[0].id.clone();
        state.apply(OpenAside(Generate));
        let original = state.form_rev;
        state.apply(KeychainAction::SelectGenerateAlgo("RSA"));
        state.apply(KeychainAction::SelectGenerateKeySize(2048));
        state.apply(OpenAside(ExportToHost(0)));
        state.apply(OpenAside(ExportToHost(1)));
        state.apply(DeleteKey(deleted));
        assert_eq!(state.aside, Some(ExportToHost(0)));
        state.apply(BackFromExport);
        assert_eq!(state.aside, Some(Generate));
        assert_eq!(state.input_revision(), original);
        assert!(state.form_rev > original);
        assert_eq!(state.generate_algo, "RSA");
        assert_eq!(state.generate_key_size, Some(2048));
        assert!(state.export_history.is_empty());
    }

    #[test]
    fn keychain_delete_requires_confirmation_dialog() {
        let mut state = KeychainState::default();
        state.apply(KeychainAction::SelectGenerateAlgo("ED25519-SK"));
        state.apply(KeychainAction::ConfirmGenerateKeyWith {
            label: "hw-key".into(),
            passphrase: String::new(),
            comment: String::new(),
        });
        assert_eq!(state.keys.len(), 1);
        let id = state.keys[0].id.clone();

        state.apply(KeychainAction::RequestDeleteKey(id.clone()));
        assert_eq!(
            state.pending_delete,
            Some(PendingKeychainDelete::Key {
                id: id.clone(),
                label: "hw-key".into(),
            })
        );
        // Canceling preserves the key
        state.apply(KeychainAction::CancelDelete);
        assert!(state.pending_delete.is_none());
        assert_eq!(state.keys.len(), 1);

        // Confirming deletes the key
        state.apply(KeychainAction::RequestDeleteKey(id));
        state.apply(KeychainAction::ConfirmPendingDelete);
        assert!(state.keys.is_empty());
        assert!(state.pending_delete.is_none());
    }

    #[test]
    fn keychain_generate_import_validation_and_pem_storage() {
        let mut state = KeychainState::default();
        // Blank label rejected on generate
        state.apply(KeychainAction::SelectGenerateAlgo("ECDSA-SK"));
        state.apply(KeychainAction::ConfirmGenerateKeyWith {
            label: "   ".into(),
            passphrase: String::new(),
            comment: String::new(),
        });
        assert!(state.keys.is_empty());

        // RSA key size defaults & switches
        state.apply(KeychainAction::SelectGenerateAlgo("RSA"));
        assert_eq!(state.generate_key_size, Some(4096));
        state.apply(KeychainAction::SelectGenerateKeySize(2048));
        assert_eq!(state.generate_key_size, Some(2048));

        // Blank PEM rejected on import (never fabricates mock key)
        state.apply(KeychainAction::ConfirmImportKeyFull {
            label: "empty-pem".into(),
            private_key: String::new(),
            public_key: String::new(),
            certificate: String::new(),
            file_path: String::new(),
            passphrase: String::new(),
            save_passphrase: false,
        });
        assert!(state.keys.is_empty());

        // Real OpenSSH ECDSA-SK PEM detected accurately & stored without mock pubkey
        let sk_pem = make_openssh_pem_with_algo(SK_ECDSA_NISTP256);
        state.apply(KeychainAction::ConfirmImportKeyFull {
            label: "sk-imported".into(),
            private_key: sk_pem.clone(),
            public_key: "sk-ecdsa-sha2-nistp256@openssh.com AAAA test@host".into(),
            certificate: "sk-ecdsa-sha2-nistp256-cert-v01@openssh.com AAAA".into(),
            file_path: String::new(),
            passphrase: String::new(),
            save_passphrase: true,
        });
        assert_eq!(state.keys.len(), 1);
        let k = &state.keys[0];
        assert_eq!(k.key_type, "ECDSA-SK");
        assert!(k.is_fido2);
        assert_eq!(state.key_private_pems.get(&k.id).map(String::as_str), Some(sk_pem.trim()));
        assert!(state.key_certificates.contains_key(&k.id));
        assert_eq!(state.key_save_passphrase.get(&k.id), Some(&true));
    }

    #[test]
    fn keychain_identity_stores_domain_password_and_links_by_key_id() {
        let mut state = KeychainState::default();
        let pem = make_openssh_pem_with_algo("ssh-ed25519");
        state.apply(KeychainAction::ConfirmImportKeyFull {
            label: "ops-key".into(),
            private_key: pem,
            public_key: "ssh-ed25519 AAAAC3 ops@host".into(),
            certificate: String::new(),
            file_path: String::new(),
            passphrase: String::new(),
            save_passphrase: false,
        });
        let key_id = state.keys[0].id.clone();

        // Credential popover & picker flow
        state.apply(KeychainAction::OpenAside(KeychainAside::Identity(None)));
        state.apply(KeychainAction::ToggleIdentityCredPopover);
        assert!(state.draft_identity_cred_popover_open);
        state.apply(KeychainAction::SelectIdentityCredPickerKind(Some(
            IdentityCredentialKind::Key,
        )));
        assert!(!state.draft_identity_cred_popover_open);
        assert_eq!(
            state.draft_identity_cred_picker_kind,
            Some(IdentityCredentialKind::Key)
        );
        state.apply(KeychainAction::SetDraftIdentityLinkedCredential {
            key_id: Some(key_id.clone()),
            auth_kind: "SSH Key".into(),
        });

        // Blank username rejected
        state.apply(KeychainAction::ConfirmSaveIdentityFull {
            edit_idx: None,
            label: "Corp Admin".into(),
            username: "   ".into(),
            domain: "CORP".into(),
            password: "pw".into(),
            auth_kind: "SSH Key".into(),
            linked_key_id: Some(key_id.clone()),
        });
        assert!(state.identities.is_empty());

        // Valid dual password + key + domain identity saved with stable key_id
        state.apply(KeychainAction::ConfirmSaveIdentityFull {
            edit_idx: None,
            label: "Corp Admin".into(),
            username: "admin".into(),
            domain: "CORP".into(),
            password: "s3cr3t".into(),
            auth_kind: "SSH Key".into(),
            linked_key_id: Some(key_id.clone()),
        });
        assert_eq!(state.identities.len(), 1);
        let ident = &state.identities[0];
        assert_eq!(state.identity_domains.get(&ident.id).map(String::as_str), Some("CORP"));
        assert_eq!(state.identity_passwords.get(&ident.id).map(String::as_str), Some("s3cr3t"));
        assert_eq!(
            state.identity_linked_key_ids.get(&ident.id).map(String::as_str),
            Some(key_id.as_str())
        );
    }

    #[test]
    fn identity_edits_keep_unlinked_auth_until_explicit_removal() {
        for kind in ["SSH Key", "Certificate"] {
            let mut state = KeychainState::default();
            for (idx, auth) in [(None, kind), (Some(0), kind), (Some(0), "Password")] {
                state.apply(KeychainAction::ConfirmSaveIdentityFull {
                    edit_idx: idx,
                    label: if idx.is_some() { "renamed" } else { "original" }.into(),
                    username: "admin".into(),
                    domain: String::new(),
                    password: String::new(),
                    auth_kind: auth.into(),
                    linked_key_id: None,
                });
                assert_eq!(state.identities[0].auth_kind, auth);
                assert!(state.identity_linked_key_ids.is_empty());
            }
        }
    }

    #[test]
    fn keychain_edit_full_and_export_gate() {
        let mut state = KeychainState::default();
        let pem = make_openssh_pem_with_algo("ssh-ed25519");
        state.apply(KeychainAction::ConfirmImportKeyFull {
            label: "deploy-ci".into(),
            private_key: pem.clone(),
            public_key: "ssh-ed25519 AAAAC3 ci@example.com".into(),
            certificate: String::new(),
            file_path: String::new(),
            passphrase: "secret".into(),
            save_passphrase: false,
        });
        assert_eq!(state.keys.len(), 1);

        // Managed key edit rejects blank private key
        state.apply(KeychainAction::ConfirmEditKeyFull {
            idx: 0,
            label: "deploy-ci-v2".into(),
            private_key: String::new(),
            public_key: "ssh-ed25519 AAAAC3 ci@v2".into(),
            certificate: String::new(),
            passphrase: String::new(),
            save_passphrase: true,
        });
        assert_eq!(state.keys[0].label, "deploy-ci");

        // Valid managed edit updates label, public key, cert, and save_passphrase
        state.apply(KeychainAction::ConfirmEditKeyFull {
            idx: 0,
            label: "deploy-ci-v2".into(),
            private_key: pem,
            public_key: "ssh-ed25519 AAAAC3 ci@v2".into(),
            certificate: "ssh-ed25519-cert-v01@openssh.com AAAA".into(),
            passphrase: String::new(),
            save_passphrase: true,
        });
        assert_eq!(state.keys[0].label, "deploy-ci-v2");
        assert_eq!(state.keys[0].public_key, "ssh-ed25519 AAAAC3 ci@v2");
        assert!(state.key_certificates.contains_key(&state.keys[0].id));

        // Submitting the form alone is not evidence of a successful remote write.
        state.apply(KeychainAction::ConfirmExport {
            key_id: state.keys[0].id.clone(),
            host_id: "host-a".into(),
        });
        assert_eq!(state.keys[0].used_by_hosts, 0);
    }

    #[test]
    fn keychain_generated_imported_and_identity_ids_use_collision_safe_uuids() {
        let mut state = KeychainState::default();
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAA=\n-----END OPENSSH PRIVATE KEY-----";

        // Generate two keys, delete the first, generate a third -> all IDs valid distinct UUIDs
        state.apply(KeychainAction::ConfirmGenerateKey);
        state.apply(KeychainAction::ConfirmGenerateKeyWith {
            label: "second".into(),
            passphrase: String::new(),
            comment: String::new(),
        });
        let first_id = state.keys[0].id.clone();
        let second_id = state.keys[1].id.clone();
        assert!(uuid::Uuid::parse_str(&first_id).is_ok(), "expected UUID, got {first_id}");
        assert!(uuid::Uuid::parse_str(&second_id).is_ok(), "expected UUID, got {second_id}");
        assert_ne!(first_id, second_id);

        state.apply(KeychainAction::DeleteKey(first_id.clone()));
        state.apply(KeychainAction::ConfirmGenerateKeyWith {
            label: "third".into(),
            passphrase: String::new(),
            comment: String::new(),
        });
        let third_id = state.keys[1].id.clone();
        assert!(uuid::Uuid::parse_str(&third_id).is_ok());
        assert_ne!(third_id, first_id);
        assert_ne!(third_id, second_id);

        // Import key & import cert -> valid distinct UUIDs
        state.apply(KeychainAction::ConfirmImportKeyFull {
            label: "imported".into(),
            private_key: pem.into(),
            public_key: String::new(),
            certificate: String::new(),
            file_path: String::new(),
            passphrase: String::new(),
            save_passphrase: false,
        });
        state.apply(KeychainAction::ConfirmImportCertificate {
            label: "cert".into(),
            ca_name: String::new(),
            principal: String::new(),
            cert_pem: "ssh-ed25519-cert-v01@openssh.com AAAA".into(),
        });
        let imported_id = state.keys[2].id.clone();
        let cert_id = state.keys[3].id.clone();
        assert!(uuid::Uuid::parse_str(&imported_id).is_ok());
        assert!(uuid::Uuid::parse_str(&cert_id).is_ok());
        assert_ne!(imported_id, cert_id);

        // Create two identities, delete first, create third -> valid distinct UUIDs
        state.aside = Some(KeychainAside::Identity(None));
        state.apply(KeychainAction::ConfirmSaveIdentity);
        state.apply(KeychainAction::ConfirmSaveIdentityFull {
            edit_idx: None,
            label: "Ops".into(),
            username: "ops".into(),
            domain: String::new(),
            password: "pw".into(),
            auth_kind: "Password".into(),
            linked_key_id: None,
        });
        let id1 = state.identities[0].id.clone();
        let id2 = state.identities[1].id.clone();
        assert!(uuid::Uuid::parse_str(&id1).is_ok());
        assert!(uuid::Uuid::parse_str(&id2).is_ok());
        assert_ne!(id1, id2);
        state.apply(KeychainAction::DeleteIdentity(id1.clone()));
        state.apply(KeychainAction::ConfirmSaveIdentityFull {
            edit_idx: None,
            label: "Ops 2".into(),
            username: "ops2".into(),
            domain: String::new(),
            password: "pw2".into(),
            auth_kind: "Password".into(),
            linked_key_id: None,
        });
        let id3 = state.identities[1].id.clone();
        assert!(uuid::Uuid::parse_str(&id3).is_ok());
        assert_ne!(id3, id1);
        assert_ne!(id3, id2);
    }
}
