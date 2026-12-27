use super::*;

#[::core::prelude::v1::test]
fn dual_toolbar_customize_collapse_hide_move_and_reset_across_launches() {
    use crate::shell::ui_test_support::menu;
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = fixture(root.path(), false);
    menu(&mut ui, "sftp-toolbar-actions-row-left");
    click(&mut ui, "toolbar-custom-copyPath");
    click(&mut ui, "toolbar-copyPath-collapse");
    assert!(ui.debug_bounds("sftp-copy-path-left").is_none());
    assert!(ui.debug_bounds("sftp-copy-path-right").is_none());
    click(&mut ui, "sftp-more-right");
    assert!(ui.debug_bounds("sftp-copy-path-right").is_some());
    click(&mut ui, "sftp-more-right");
    menu(&mut ui, "sftp-toolbar-actions-row-left");
    click(&mut ui, "toolbar-custom-newFile");
    click(&mut ui, "toolbar-newFile-hide");
    menu(&mut ui, "sftp-toolbar-actions-row-left");
    click(&mut ui, "toolbar-custom-filter");
    click(&mut ui, "toolbar-filter-earlier");
    let (_app2, _shell2, mut ui2) = fixture(root.path(), false);
    assert!(ui2.debug_bounds("sftp-copy-path-left").is_none());
    assert!(ui2.debug_bounds("sftp-new-file-right").is_none());
    assert!(
        ui2.debug_bounds("sftp-filter-right").unwrap().origin.x
            < ui2.debug_bounds("sftp-density-right").unwrap().origin.x
    );
    menu(&mut ui2, "sftp-toolbar-actions-row-left");
    click(&mut ui2, "toolbar-custom-reset");
    assert!(ui2.debug_bounds("sftp-copy-path-right").is_some());
    assert!(ui2.debug_bounds("sftp-new-file-left").is_some());
    assert!(ui2.debug_bounds("sftp-more-left").is_none());
}

#[::core::prelude::v1::test]
fn dual_toolbar_edits_keep_other_window_choices_and_reset_shared_terminal_items() {
    use crate::chrome::sftp::sidebar_toolbar::KEY;
    use crate::shell::ui_test_support::menu;
    use serde_json::{json, Value};
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = fixture(root.path(), false);
    let profile = root.path().join("profile");
    menu(&mut ui, "sftp-toolbar-actions-row-left");
    click(&mut ui, "toolbar-custom-copyPath");
    let mut peer = SettingsRuntime::open_in_dir(profile.clone()).unwrap();
    peer.update_local_ui(KEY, |v: &mut Value| {
        *v = json!({
            "order": ["refresh", "upload", "followTerminalCwd", "copyPath", "filter"],
            "placement": {"filter":"hide", "followTerminalCwd":"hide", "upload":"collapse"}
        });
    }).unwrap();
    click(&mut ui, "toolbar-copyPath-collapse");
    assert!(ui.debug_bounds("sftp-filter-right").is_none());
    assert!(ui.debug_bounds("sftp-copy-path-right").is_none());
    let read = || SettingsRuntime::open_in_dir(profile.clone()).unwrap().local_ui::<Value>(KEY).unwrap();
    let saved = read();
    assert_eq!(saved["placement"]["followTerminalCwd"], "hide");
    assert_eq!(saved["order"][0], "refresh");
    menu(&mut ui, "sftp-toolbar-actions-row-right");
    click(&mut ui, "toolbar-custom-reset");
    let saved = read();
    assert_eq!(saved["placement"]["upload"], "collapse");
    assert_eq!(saved["order"][1], "upload");
    assert!(saved["placement"]["followTerminalCwd"].is_null());
    let ids: Vec<_> = saved["order"].as_array().unwrap().iter().filter_map(Value::as_str)
        .filter(|key| *key != "upload").collect();
    assert_eq!(ids, crate::chrome::sftp::state::toolbar_layout::DEFAULTS);
}
