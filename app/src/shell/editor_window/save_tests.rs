use super::*;
use crate::shell::ui_test_support::{click, wait, window};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::sftp::{ActiveFileProtocol, LocalFsSession};

#[::core::prelude::v1::test]
fn detached_window_remote_save_can_retry_after_saving_a_local_copy() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("remote");
    let moved = root.path().join("moved");
    let file = dir.join("draft.txt");
    let copy = root.path().join("snapshot.txt");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(&file, "original").unwrap();

    let (app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            let owner = s.sftp_state.left.active_tab_mut().unwrap();
            owner.fs_key = "scp".into();
            owner.host_id = Some("lab".into());
            s.sftp_controller.register_ssh_filesystem(
                "scp",
                "fixture".into(),
                std::sync::Arc::new(LocalFsSession::new(None)),
                ActiveFileProtocol::Scp,
            );
            s.editor_state
                .open_modal(
                    "scp",
                    owner.id.clone(),
                    "lab",
                    "lab",
                    "draft.txt",
                    file.to_str().unwrap(),
                    "original",
                    None,
                )
                .unwrap();
            s.editor_state.modal.as_mut().unwrap().content = "草稿".into();
            s.editor_state.pop_out_modal().unwrap().unwrap();
            s.show_editor_window(cx);
        })
    });
    wait(&mut ui, "editor window", |ui| {
        ui.read(|cx| shell.read(cx).editor_window.is_some())
    });
    let mut detached =
        VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });

    std::fs::rename(&dir, &moved).unwrap();
    click(&mut detached, "editor-btn-save");
    wait(&mut detached, "inline save error", |ui| {
        ui.debug_bounds("editor-header-save-error").is_some()
    });
    assert!(detached.debug_bounds("editor-btn-save").is_some());
    click(&mut detached, "editor-save-copy");
    app.simulate_new_path_selection(|_| Some(copy.clone()));
    wait(&mut detached, "local copy saved", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).editor_state.active_detached_tab().unwrap();
            tab.copy_status
                .result
                .as_ref()
                .is_some_and(|r| r.error.is_none())
        })
    });
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "草稿");
    assert!(detached.debug_bounds("editor-header-save-error").is_some());
    assert_eq!(
        std::fs::read_to_string(moved.join("draft.txt")).unwrap(),
        "original"
    );
    std::fs::rename(&moved, &dir).unwrap();
    click(&mut detached, "editor-btn-save");
    wait(&mut detached, "original save retried", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).editor_state.active_detached_tab().unwrap();
            !tab.is_saving() && !tab.is_dirty() && tab.save_error.is_none()
        })
    });
    assert!(detached.debug_bounds("editor-header-save-error").is_none());
    assert_eq!(std::fs::read_to_string(file).unwrap(), "草稿");
}
