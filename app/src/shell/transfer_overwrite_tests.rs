use super::ui_test_support::{click, window};
use super::*;
use crate::chrome::sftp::{
    state::{SftpConflictItem, SftpConflictResolution, SftpPaneSide, LOCAL_FS_KEY},
    transfer_center::SftpConflictExistingType,
};
use gpui_kit::test::TestWindowExt;
use std::os::unix::fs::PermissionsExt;

#[::core::prelude::v1::test]
fn cleanup_warning_is_visible_in_the_file_manager_after_real_permission_denial() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("incoming/item");
    let dest = root.path().join("files/item");
    let protected = dest.join("protected");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&protected).unwrap();
    std::fs::write(source.join("report"), b"new").unwrap();
    std::fs::write(protected.join("previous"), b"old").unwrap();
    std::fs::set_permissions(&protected, std::fs::Permissions::from_mode(0o500)).unwrap();
    let denied = std::fs::File::create_new(protected.join("probe"))
        .expect_err("run this test without permission to bypass directory write protection");
    assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);

    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let (ctrl, rt) = ui.update(|_, cx| {
        (
            shell.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let item = SftpConflictItem {
        transfer_id: "overwrite-window".into(),
        source_fs_key: LOCAL_FS_KEY.into(),
        target_fs_key: LOCAL_FS_KEY.into(),
        target_side: SftpPaneSide::Right,
        target_dir: dest.parent().unwrap().to_str().unwrap().into(),
        file_name: "item".into(),
        source_path: source.to_str().unwrap().into(),
        target_path: dest.to_str().unwrap().into(),
        is_directory: true,
        existing_type: Some(SftpConflictExistingType::Directory),
        apply_to_all_count: None,
        existing_size: 0,
        new_size: 0,
        existing_modified: String::new(),
        new_modified: String::new(),
    };
    rt.block_on(ctrl.resolve_conflict_item(
        &item,
        SftpConflictResolution::Overwrite,
        "Incoming files",
        "Current files",
    ))
    .unwrap();
    let backup = std::fs::read_dir(&item.target_dir)
        .unwrap()
        .map(|i| i.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".netcatty-backup-")
        })
        .unwrap();
    std::fs::set_permissions(
        backup.join("protected"),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    assert_eq!(std::fs::read(dest.join("report")).unwrap(), b"new");
    assert_eq!(
        std::fs::read(backup.join("protected/previous")).unwrap(),
        b"old"
    );
    click(&mut ui, "root-tab-sftp");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while ui.debug_bounds("tc-warning-overwrite-window").is_none() {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        assert!(
            std::time::Instant::now() < until,
            "file-manager warning missing"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(&mut ui, "root-tab-vault");
    assert!(ui.debug_bounds("tc-warning-overwrite-window").is_none());
    click(&mut ui, "root-tab-sftp");
    assert!(ui.debug_bounds("tc-warning-overwrite-window").is_some());
    app.quit();
}
