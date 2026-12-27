use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use serde_json::json;

#[::core::prelude::v1::test]
fn stale_dismiss_keeps_the_paused_folder_and_its_checkpoint_children() {
    let profile = tempfile::tempdir().unwrap();
    let file = profile.path().join("sftp-transfer-center.json");
    let stamp = chrono::Utc::now().timestamp_millis();
    let task = |id: &str, status: &str, parent: Option<&str>| {
        json!({
            "id":id, "fileName":id,"sourcePath":format!("/a/{id}"),"targetPath":format!("/b/{id}"),
            "sourceConnectionId":"local","targetConnectionId":"host:fixture","direction":"upload",
            "status":status,"isDirectory":parent.is_none(),"parentTaskId":parent,"startTime":stamp
        })
    };
    let snapshot = |status| {
        json!({"version":1,"tasks":[
            task("folder",status,None),task("done","completed",Some("folder"))
        ]})
        .to_string()
    };
    std::fs::write(&file, snapshot("failed")).unwrap();
    let (app, shell, mut ui) = offline_window(profile.path());
    click(&mut ui, "top-tabs-transfers");
    // Another window has started retrying this folder, and then paused it.
    let paused = snapshot("paused");
    std::fs::write(&file, &paused).unwrap();
    click(&mut ui, "tc-dismiss-folder");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), paused);
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.transfers.len(), 2);
        assert!(state.status_banner.is_some());
        assert!(
            shell
                .read(cx)
                .sftp_controller
                .clear_transfer_history(&["done".into()])
                .is_err()
        );
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), paused);
    app.quit();
}
