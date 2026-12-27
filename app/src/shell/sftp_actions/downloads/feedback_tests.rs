use super::*;
use crate::chrome::overlays::{ToastHub, ToastKind};
use crate::shell::ui_test_support::{offline_window, wait};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::sftp::LocalFsSession;
use netcatty_ui::i18n::Messages;
use std::fs;

#[::core::prelude::v1::test]
fn only_settled_downloads_are_announced_in_selection_order() {
    let paths = ["first", "second", "skipped", "cancelled", "pending"]
        .map(|name| format!("/remote/{name}"));
    let mut results = DownloadResults::new(&paths);
    results.record(&paths[1], &Err(TransportError::NotFound(paths[1].clone())));
    results.record(&paths[3], &Err(TransportError::Cancelled));
    results.record(&paths[2], &Ok(false));
    results.record(&paths[0], &Ok(true));
    let m = Messages::for_locale("en");
    results.notify(m);
    let toasts = ToastHub::global().snapshot();
    assert_eq!(toasts.len(), 2);
    assert_eq!(toasts[0].kind, ToastKind::Success);
    assert_eq!(
        toasts[0].message,
        format!("{}: first", m.text("sftp.context.download"))
    );
    assert_eq!(toasts[1].kind, ToastKind::Error);
    assert_eq!(
        toasts[1].message,
        format!("{}: second", m.text("sftp.error.downloadFailed"))
    );
}

#[::core::prelude::v1::test]
fn download_folder_remembers_destination_and_reports_only_completed_files() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profile");
    let source = root.path().join("source");
    let dest = root.path().join("destination");
    fs::create_dir_all(&source).unwrap();
    fs::create_dir_all(&dest).unwrap();
    let (app, shell, mut ui) = offline_window(&profile);
    let key = "host:download-report";
    let side = SftpPaneSide::Left;
    let path = |name: &str| source.join(name).display().to_string();
    fs::write(path("note.txt"), b"contents").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.connect_initial_local_if_empty();
            s.sftp_controller
                .register_session(key, key, Arc::new(LocalFsSession::new(None)));
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.current_path = source.display().to_string();
            s.handle_sftp_action(
                SftpAction::RequestDownloadToLocal {
                    side,
                    paths: vec![path("note.txt"), String::new()],
                },
                cx,
            );
            s.handle_sftp_action(
                SftpAction::RequestDownloadToLocal {
                    side,
                    paths: vec![path("note.txt"), path("absent.txt")],
                },
                cx,
            );
        });
    });
    wait(&mut ui, "one folder picker", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|_| Some(vec![dest.clone()]));
    let m = ui.read(Messages::current);
    let success = format!("{}: note.txt", m.text("sftp.context.download"));
    let failed = format!("{}: absent.txt", m.text("sftp.error.downloadFailed"));
    let hub = ToastHub::global();
    wait(&mut ui, "report settled files", |_| {
        let rows = hub.snapshot();
        rows.iter()
            .any(|t| t.kind == ToastKind::Success && t.message == success)
            && rows
                .iter()
                .any(|t| t.kind == ToastKind::Error && t.message == failed)
    });
    assert!(
        !app.did_prompt_for_new_path(),
        "an empty source path invalidates the whole request"
    );
    assert_eq!(fs::read(dest.join("note.txt")).unwrap(), b"contents");
    assert!(!dest.join("absent.txt").exists());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::RequestDownloadToLocal {
                    side,
                    paths: vec![path("note.txt")],
                },
                cx,
            );
        });
    });
    wait(&mut ui, "save as", |_| app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|initial| {
        assert_eq!(initial, dest);
        Some(dest.join("renamed.txt"))
    });
    wait(&mut ui, "second remote success", |_| {
        hub.snapshot()
            .iter()
            .filter(|t| t.message == success)
            .count()
            == 2
    });
    assert_eq!(fs::read(dest.join("renamed.txt")).unwrap(), b"contents");
}

#[::core::prelude::v1::test]
fn paused_target_keeps_recovery_instructions_but_cancelled_download_is_silent() {
    let paths = ["/remote/busy".to_owned(), "/remote/stopped".to_owned()];
    let mut results = DownloadResults::new(&paths);
    let reason = "Another transfer is paused. Resume or cancel it first.";
    results.reject(&paths[0], &TransportError::Io(reason.into()));
    results.reject(&paths[1], &TransportError::Io("Transfer canceled".into()));
    results.notify(Messages::for_locale("en"));
    let rows = ToastHub::global().snapshot();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, ToastKind::Error);
    assert_eq!(rows[0].message, format!("busy: {reason}"));
}
