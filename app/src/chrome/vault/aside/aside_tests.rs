use super::*;

#[cfg(test)]
mod tests {
    use netcatty_domain::importers::ImportFormat;

    use super::{
        HostAsideInteractiveState, LocalKeyFileSource, SshCredentialPickerState, SshCredentialType,
        SshKeyPickerItem, VaultDeleteConfirmDialogProps, format_js_integer, format_ssh_key_sublabel,
        parse_electron_int, preview_import_counts, serial_baud_to_u32,
    };

    #[test]
    fn preview_import_counts_parses_ssh_config_and_csv() {
        let ssh_cfg = "Host prod-web\n  HostName 10.0.0.10\n  User ops\n  Port 2222\n";
        let (hosts, _groups, _keys) =
            preview_import_counts(ImportFormat::OpenSshConfig, ssh_cfg).expect("ssh config parse");
        assert_eq!(hosts, 1);

        let csv = "label,hostname,port,username,group\ndb-01,10.0.0.20,22,postgres,Production\n";
        let (csv_hosts, csv_groups, _) =
            preview_import_counts(ImportFormat::Csv, csv).expect("csv parse");
        assert_eq!(csv_hosts, 1);
        assert_eq!(csv_groups, 1);
    }

    #[test]
    fn font_size_clamp() {
        assert_eq!(HostAsideInteractiveState::default().font_size, 14);
        assert_eq!(HostAsideInteractiveState::clamp_font_size(4), 10);
        assert_eq!(HostAsideInteractiveState::clamp_font_size(50), 32);

    }

    /// Port of `components/vault/SshCredentialPickerSection.test.tsx:88-250`:
    /// key/certificate routing + `type keySize` sublabels, local key file Enter submit,
    /// and distinct group vs host cancel semantics.
    #[test]
    fn ssh_credential_picker_section_matches_official_test_suite() {
        assert_eq!(format_ssh_key_sublabel("ED25519", None), "ED25519");
        assert_eq!(format_ssh_key_sublabel("RSA", Some(4096)), "RSA 4096");

        let key2 = SshKeyPickerItem {
            id: "key-2".into(),
            label: "Legacy RSA".into(),
            key_type: "RSA".into(),
            key_size: Some(4096),
            is_certificate: false,
        };
        let cert1 = SshKeyPickerItem {
            id: "cert-1".into(),
            label: "Prod Cert".into(),
            key_type: "ED25519".into(),
            key_size: None,
            is_certificate: true,
        };

        let mut picker = SshCredentialPickerState::default();
        picker.choose_type(SshCredentialType::Key);
        assert_eq!(picker.selected_type, Some(SshCredentialType::Key));
        assert!(!picker.popover_open);
        picker.select_key(&key2);
        assert_eq!(picker.selected_key_id.as_deref(), Some("key-2"));
        assert_eq!(picker.selected_key_label.as_deref(), Some("Legacy RSA"));
        assert_eq!(picker.selected_type, None);

        picker.choose_type(SshCredentialType::Certificate);
        picker.select_key(&cert1);
        assert_eq!(picker.selected_key_id.as_deref(), Some("cert-1"));

        // Local key file trimmed Enter submit
        picker.choose_type(SshCredentialType::LocalKeyFile);
        let added = picker.add_local_key_file("  ~/.ssh/id_prod  ", LocalKeyFileSource::Input);
        assert_eq!(added.as_deref(), Some("~/.ssh/id_prod"));
        assert_eq!(picker.local_key_file_paths, vec!["~/.ssh/id_prod"]);
        assert_eq!(picker.selected_type, None);

        assert!(picker.selected_key_id.is_none());
        assert_eq!(picker.pending_reference.as_deref(), Some("~/.ssh/id_prod"));
        picker.add_local_key_file("new", LocalKeyFileSource::Browse);
        assert_eq!(picker.local_key_file_paths, ["new"]);
        picker.remove_local_key_file("new");
        assert!(picker.pending_reference.is_none());
        picker.add_local_key_file("never-added", LocalKeyFileSource::Input);
        picker.select_key(&key2);
        assert!(picker.pending_reference.is_none() && picker.local_key_file_paths.is_empty());

        // Group variant cancel: clears selected_type only, preserves draft path
        picker.choose_type(SshCredentialType::LocalKeyFile);
        picker.new_key_file_path = "~/.ssh/id_group".into();
        picker.cancel_local_key_file(false);
        assert_eq!(picker.selected_type, None);
        assert_eq!(picker.new_key_file_path, "~/.ssh/id_group");

        // Host variant cancel: clears both selected_type and new_key_file_path
        picker.choose_type(SshCredentialType::LocalKeyFile);
        picker.new_key_file_path = "~/.ssh/id_host".into();
        picker.cancel_local_key_file(true);
        assert_eq!(picker.selected_type, None);
        assert_eq!(picker.new_key_file_path, "");
    }

    /// Port of `components/vault/VaultDeleteConfirmDialog.test.tsx:52-102`:
    /// disabled busy flag prevents backdrop/Esc dismiss.
    #[test]
    fn vault_delete_confirm_dialog_blocks_dismiss_when_disabled() {
        let idle = VaultDeleteConfirmDialogProps {
            title: "Delete rule?".into(),
            description: "Will stop forwarding.".into(),
            confirm_label: "Delete".into(),
            disabled: false,
        };
        assert!(idle.should_allow_dismiss());

        let busy = VaultDeleteConfirmDialogProps {
            disabled: true,
            ..idle
        };
        assert!(!busy.should_allow_dismiss());
    }

    #[test]
    fn serial_baud_parses_like_electron_parse_int() {
        assert_eq!(parse_electron_int("115200"), Some(115_200.0));
        assert_eq!(parse_electron_int("  250000"), Some(250_000.0));
        assert_eq!(parse_electron_int("115200abc"), Some(115_200.0));
        assert_eq!(parse_electron_int("115200.9"), Some(115_200.0));
        assert_eq!(parse_electron_int("+9600"), Some(9_600.0));
        assert_eq!(parse_electron_int("-9600"), Some(-9_600.0));
        assert_eq!(parse_electron_int("99999999999"), Some(99_999_999_999.0));
        assert_eq!(parse_electron_int(""), None);
        assert_eq!(parse_electron_int("abc"), None);
        assert_eq!(parse_electron_int("-"), None);
        assert_eq!(parse_electron_int("1e5"), Some(1.0));
        // Electron `Number.isInteger(baudRate) && baudRate > 0` rejects an overflowed parse.
        assert!(parse_electron_int("9".repeat(400).as_str()).is_some_and(f64::is_infinite));
    }

    #[test]
    fn serial_baud_formats_and_truncates_like_electron() {
        assert_eq!(format_js_integer(115_200.0), "115200");
        assert_eq!(format_js_integer(99_999_999_999.0), "99999999999");
        assert_eq!(format_js_integer(1e21), "1e+21");
        assert_eq!(format_js_integer(f64::INFINITY), "Infinity");
        // Electron's native layer opens the port with the number truncated to 32 bits
        // (real window: 99999999999 -> "setting custom baud rate of 1215752191").
        assert_eq!(serial_baud_to_u32(115_200.0), 115_200);
        assert_eq!(serial_baud_to_u32(99_999_999_999.0), 1_215_752_191);
        assert_eq!(serial_baud_to_u32(4_294_967_296.0), 0);
    }

    #[test]
    fn jump_chain_clear_button_clears_explicit_and_inherited_chains() {
        // Explicit host chain with no group chain: Clear Chain empties hops and clears override.
        let mut explicit = HostAsideInteractiveState::default();
        explicit.jump_hops = vec!["bastion-1".into(), "bastion-2".into()];
        explicit.jump_overridden = true;
        super::jump_chain::clear_jump_chain_state(&mut explicit);
        assert!(explicit.jump_hops.is_empty());
        assert!(!explicit.jump_overridden);

        // Inherited group chain: Clear Chain empties hops and sets jump_overridden = true
        // (2-step override semantics so direct connection overrides the group chain and
        // surfaces the "Inherit from group" restore action).
        let mut inherited = HostAsideInteractiveState::default();
        inherited.group_jump_hops = vec!["corp-bastion".into()];
        inherited.jump_hops = vec!["corp-bastion".into()];
        inherited.jump_overridden = false;
        super::jump_chain::clear_jump_chain_state(&mut inherited);
        assert!(inherited.jump_hops.is_empty());
        assert!(inherited.jump_overridden);
    }
}

