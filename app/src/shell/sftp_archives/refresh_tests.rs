use super::*;
use crate::shell::ui_test_support::{offline_window, wait};
use netcatty_transport::sftp::LocalFsSession;
use std::fs;

#[::core::prelude::v1::test]
fn archive_create_and_extract_refresh_the_original_background_tab() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("files");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("note.txt"), "original").unwrap();
    let path = dir.to_str().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let side = SftpPaneSide::Left;
    let key = "host:archive-background";
    let (original, foreground) = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.connect_initial_local_if_empty();
            s.sftp_controller
                .register_session(key, "old", Arc::new(LocalFsSession::new(None)));
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.current_path = path.into();
            let original = tab.id.clone();
            s.sftp_state.apply(SftpAction::OpenArchiveCreateModal {
                side,
                names: vec!["note.txt".into()],
            });
            let Some(SftpModalState::ArchiveCreate {
                archive_name,
                format,
                ..
            }) = &mut s.sftp_state.active_modal
            else {
                panic!("missing archive dialog")
            };
            *archive_name = "bundle.tar.gz".into();
            *format = SftpArchiveFormat::TarGz;
            s.create_sftp_archive(false, cx);
            s.sftp_state.apply(SftpAction::OpenLocalTab(side));
            s.dismiss_stale_archive_dialog();
            assert!(s.sftp_state.active_modal.is_none());
            (original, s.sftp_state.left.active_tab_id.clone())
        })
    });
    assert_ne!(original, foreground);
    let refreshed = |ui: &mut VisualTestContext, name: &str| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.left.active_tab_id, foreground);
            state
                .raw_entries(key, path)
                .iter()
                .any(|row| row.name == name)
        })
    };
    wait(&mut ui, "background archive creation", |ui| {
        refreshed(ui, "bundle.tar.gz")
    });
    fs::remove_file(dir.join("note.txt")).unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.apply(SftpAction::SelectTab {
                side,
                tab_id: original.clone(),
            });
            s.sftp_state.set_directory_entries(key, path, vec![]);
            s.extract_sftp_archive(side, "bundle.tar.gz", cx);
            s.sftp_state.apply(SftpAction::SelectTab {
                side,
                tab_id: foreground.clone(),
            });
        })
    });
    wait(&mut ui, "background archive extraction", |ui| {
        refreshed(ui, "note.txt")
    });
    assert_eq!(fs::read(dir.join("note.txt")).unwrap(), b"original");
    // A second successful extraction must not populate a replacement session.
    fs::remove_file(dir.join("note.txt")).unwrap();
    let old = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.apply(SftpAction::SelectTab {
                side,
                tab_id: original,
            });
            s.sftp_state.set_directory_entries(key, path, vec![]);
            let old = Arc::downgrade(&s.sftp_controller.session(key).unwrap());
            s.extract_sftp_archive(side, "bundle.tar.gz", cx);
            s.sftp_controller
                .register_session(key, "new", Arc::new(LocalFsSession::new(None)));
            old
        })
    });
    wait(&mut ui, "old extraction reply drained", |_| {
        old.upgrade().is_none()
    });
    assert_eq!(fs::read(dir.join("note.txt")).unwrap(), b"original");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.sftp_controller.cached_entries(key, path).is_empty());
        assert!(s.sftp_state.raw_entries(key, path).is_empty());
    });
}
