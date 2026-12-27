use super::*;
use netcatty_domain::models::{SftpFileProtocol as Protocol, SftpFilenameEncoding as Encoding};
use netcatty_transport::scp_protocol::FileProtocolPreference;

#[::core::prelude::v1::test]
fn host_sftp_options_save_reload_clear_sudo_and_reach_file_protocol() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.sftp_file_protocol, None);
    assert_eq!(saved.sftp_sudo, None);
    assert_eq!(saved.sftp_encoding, None);
    scroll_click(&mut ui, "host-sftp-sudo");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-sftp-password-warning").is_some());
    scroll_click(&mut ui, "host-sftp-protocol");
    click(&mut ui, "host-sftp-protocol-list-option-1");
    scroll_click(&mut ui, "host-sftp-encoding");
    click(&mut ui, "host-sftp-encoding-list-option-2");
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.sftp_file_protocol, Some(Protocol::Sftp));
    assert_eq!(saved.sftp_sudo, Some(true));
    assert_eq!(saved.sftp_encoding, Some(Encoding::Gb18030));
    assert_eq!(
        NetcattyShell::sftp_file_protocol(Some(&saved)),
        FileProtocolPreference::Sftp
    );
    scroll_click(&mut ui, "host-sftp-protocol");
    click(&mut ui, "host-sftp-protocol-list-option-2");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-sftp-password-warning").is_none());
    scroll_click(&mut ui, "host-sftp-sudo");
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.sftp_sudo, Some(false));
    assert_eq!(saved.sftp_encoding, Some(Encoding::Gb18030));
    assert_eq!(
        NetcattyShell::sftp_file_protocol(Some(&saved)),
        FileProtocolPreference::Scp
    );
    scroll_click(&mut ui, "host-sftp-protocol");
    click(&mut ui, "host-sftp-protocol-list-option-0");
    scroll_click(&mut ui, "host-sftp-encoding");
    click(&mut ui, "host-sftp-encoding-list-option-1");
    let saved = save_reopen(&mut ui, &shell);
    let raw = serde_json::to_value(saved).unwrap();
    assert_eq!(raw["sftpFileProtocol"], "auto");
    assert_eq!(raw["sftpEncoding"], "utf-8");
    assert_eq!(raw["sftpSudo"], false);
}

#[::core::prelude::v1::test]
fn host_sftp_options_identity_suppresses_warning_and_imported_encoding_survives() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(
        &mut ui,
        &shell,
        json!({"identityId":"shared","sftpSudo":true,"sftpEncoding":"shift_jis"}),
    );
    assert!(ui.debug_bounds("host-sftp-protocol").is_some());
    assert!(ui.debug_bounds("host-sftp-password-warning").is_none());
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.sftp_encoding.unwrap().as_str(), "shift_jis");
    assert_eq!(saved.sftp_sudo, Some(true));
    assert_eq!(saved.identity_id.as_deref(), Some("shared"));
}

#[::core::prelude::v1::test]
fn host_sftp_options_hidden_outside_ssh_retain_stored_defaults() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(
        &mut ui,
        &shell,
        json!({"protocol":"telnet","sftpFileProtocol":"scp","sftpEncoding":"gb18030"}),
    );
    assert!(ui.debug_bounds("host-sftp-protocol").is_none());
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.sftp_file_protocol, Some(Protocol::Scp));
    assert_eq!(saved.sftp_encoding, Some(Encoding::Gb18030));
}
