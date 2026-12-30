use super::*;

#[::core::prelude::v1::test]
fn queue_title_hover_exposes_full_name_and_destination_without_opening() {
    use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferStatus};
    let root = tempfile::tempdir().unwrap();
    let directory = root
        .path()
        .join("Long directory for deployment files/weekly build/archives/April");
    fs::create_dir_all(&directory).unwrap();
    let (app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            row.id = "hover".into();
            row.direction = SftpTransferDirection::Download;
            row.status = SftpTransferStatus::Completed;
            row.file_name =
                "Deployment artifacts for very long release branch mobile client 完整安装包.zip"
                    .into();
            row.target_path = directory.join("renamed.zip").to_string_lossy().into_owned();
            row.details = Default::default();
            row.details.target_connection_id = Some(LOCAL_FS_KEY.into());
            s.sftp_state.transfers = vec![row];
            cx.notify();
        });
        w.render_frame(cx);
    });
    for (field, tip) in [
        ("sftp-tx-name", "sftp-tx-name-tip"),
        ("sftp-tx-target", "sftp-tx-target-tip"),
    ] {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let label = ui.debug_bounds(field).unwrap();
        ui.simulate_mouse_move(label.center(), None, Default::default());
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(310));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let bounds = ui.debug_bounds(tip).expect(field);
        assert!(bounds.size.width <= px(448.));
        assert!(bounds.size.height > px(30.));
        assert!(app.opened_url().is_none());
        ui.simulate_mouse_move(point(px(1.), px(1.)), None, Default::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds(tip).is_none());
    }
    click(&mut ui, "sftp-tx-target");
    assert_eq!(
        app.opened_url(),
        Some(
            url::Url::from_directory_path(&directory)
                .unwrap()
                .to_string()
        )
    );
}

#[::core::prelude::v1::test]
fn queue_title_hover_uses_the_same_delay_for_child_names() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let name =
        "Artifacts from a very long release branch, including all the platform manifests.zip";
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut parent = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            parent.status = crate::chrome::sftp::state::SftpTransferStatus::Active;
            parent.id = "batch".into();
            parent.details = Default::default();
            parent.details.is_directory = true;
            let mut child = parent.clone();
            child.id = "entry".into();
            child.file_name = name.into();
            child.details.is_directory = false;
            child.details.parent_id = Some(parent.id.clone());
            s.sftp_state.transfers = vec![parent, child];
            cx.notify();
        });
        w.render_frame(cx);
    });
    let field = "sftp-tx-child-name-entry";
    wait(&mut ui, "child name", |ui| ui.debug_bounds(field).is_some());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let center = ui.debug_bounds(field).unwrap().center();
    ui.simulate_mouse_move(center, None, Default::default());
    let tip = "sftp-tx-child-name-tip";
    for (ms, shown) in [(290, false), (20, true)] {
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(ms));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds(tip).is_some(), shown);
    }
}
