use super::*;
use crate::shell::ui_test_support::offline_window;
use std::time::Duration;

#[::core::prelude::v1::test]
fn active_tab_clicks_coalesce_and_quit_flushes_without_waiting() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    let path = root.path().join("session-restore.json");
    let read = || std::fs::read(&path).unwrap();
    let active =
        || serde_json::from_slice::<serde_json::Value>(&read()).unwrap()["activeTabId"].clone();
    let select = |ui: &mut VisualTestContext, id: &str| {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(id.into(), w, cx)));
        ui.run_until_parked();
    };
    let advance = |ui: &mut VisualTestContext, ms| {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(ms));
        ui.run_until_parked();
    };
    ui.update(|_, cx| shell.read(cx).persist_session_tabs(cx));
    let before = read();
    assert_eq!(active(), VAULT_TAB_ID);
    select(&mut ui, SFTP_TAB_ID);
    advance(&mut ui, 90);
    assert_eq!(read(), before);
    select(&mut ui, VAULT_TAB_ID);
    advance(&mut ui, 110);
    assert_eq!(read(), before);
    select(&mut ui, SFTP_TAB_ID);
    advance(&mut ui, 100);
    assert_eq!(active(), SFTP_TAB_ID);
    select(&mut ui, VAULT_TAB_ID);
    app.quit();
    assert_eq!(active(), VAULT_TAB_ID);
}
