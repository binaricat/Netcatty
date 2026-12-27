use super::*;
use crate::shell::ui_test_support::{click, offline_window, wait};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::sftp::LocalFsSession;
use std::{fs, sync::Arc};

#[::core::prelude::v1::test]
fn entry_dialog_never_reuses_confirmation_after_connection_replacement() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("fixture");
    fs::create_dir(&directory).unwrap();
    let existing = directory.join("report.txt");
    fs::write(&existing, b"preserve me").unwrap();
    let (_test, shell, mut ui) = offline_window(&root.path().join("profile"));
    let key = "host:isolated-entry";
    let side = SftpPaneSide::Left;
    let ctrl = ui.update(|w, cx| {
        let ctrl = shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            let ctrl = s.sftp_controller.clone();
            ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
            let path = directory.to_str().unwrap();
            let entries = TokioRuntime::handle(cx)
                .block_on(ctrl.list_dir(key, path))
                .unwrap();
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.navigate_to(path);
            tab.confirm_directory();
            s.sftp_state.set_directory_entries(key, path, entries);
            cx.notify();
            ctrl
        });
        w.render_frame(cx);
        ctrl
    });
    for (draft, rename, folder, overwrite) in [
        ("new.txt", false, false, false),
        ("new-folder", false, true, false),
        ("renamed.txt", true, false, false),
        ("report.txt", false, false, true),
    ] {
        let button = if rename {
            "sftp-rename-submit"
        } else {
            "sftp-new-submit"
        };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let action = if rename {
                    SftpAction::OpenRenameModal {
                        side,
                        name: "report.txt".into(),
                    }
                } else {
                    SftpAction::OpenNewEntryModal {
                        side,
                        is_folder: folder,
                        tree_directory: None,
                    }
                };
                s.handle_sftp_action(action, cx);
                s.handle_sftp_action(SftpAction::SetEntryNameInput(draft.into()), cx);
            });
            w.render_frame(cx);
        });
        wait(&mut ui, "entry dialog", |ui| {
            ui.debug_bounds(button).is_some()
        });
        if overwrite {
            click(&mut ui, button);
            wait(&mut ui, "overwrite prompt", |ui| {
                ui.debug_bounds("sftp-overwrite-confirm").is_some()
            });
        }
        // Keep the previous connection alive. The key and endpoint are identical.
        let _old = ctrl.session(key).unwrap();
        ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
        click(
            &mut ui,
            if overwrite {
                "sftp-overwrite-confirm"
            } else {
                button
            },
        );
        wait(&mut ui, "stale mutation dismissed", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        assert_eq!(fs::read(&existing).unwrap(), b"preserve me");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn lost_session_before_truncation_preserves_file() {
    let root = tempfile::tempdir().unwrap();
    let existing = root.path().join("notes.txt");
    fs::write(&existing, b"unmodified").unwrap();
    let session = LocalFsSession::new(None);
    let result = create_file(&session, existing.to_str().unwrap(), true, || {
        Err(TransportError::Cancelled)
    })
    .await;
    assert!(matches!(result, Err(TransportError::Cancelled)));
    assert_eq!(fs::read(&existing).unwrap(), b"unmodified");
}
