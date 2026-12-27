use super::*;
use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferItem, SftpTransferStatus};
use crate::shell::ui_test_support::offline_window;

fn paused(id: &str) -> SftpTransferItem {
    SftpTransferItem {
        id: id.into(),
        file_name: id.into(),
        source_path: format!("/source/{id}"),
        target_path: format!("/destination/{id}"),
        source_label: "Local".into(),
        target_label: "Remote".into(),
        direction: SftpTransferDirection::Upload,
        status: SftpTransferStatus::Paused,
        total_bytes: 128,
        transferred_bytes: 42,
        speed_bytes_per_sec: 0,
        details: Default::default(),
        error: None,
    }
}

#[::core::prelude::v1::test]
fn main_close_checks_unsaved_content_before_pausing_transfers() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(profile.path());
    let main = ui.update(|w, _| w.window_handle());
    app.update(|cx| install(main, shell.clone(), cx));
    ui.update(|w, cx| {
        set_close_to_tray(false, cx);
        shell.update(cx, |s, _| {
            let tab_id = s.editor_state.open_file_scoped(
                "s1".into(),
                "p1".into(),
                "h1".into(),
                "prod".into(),
                "x.txt".into(),
                "/x.txt".into(),
                "clean".into(),
            );
            s.editor_state.apply(EditorAction::UpdateContent {
                tab_id,
                content: "draft".into(),
            });
            s.sftp_state.transfers.push(paused("old"));
        });
        assert!(!should_close_main(w, cx));
        let s = shell.read(cx);
        assert!(s.editor_state.has_unsaved_editors());
        assert!(s.sftp_state.close_pause.is_none());
        assert!(s.pending_quit_transfers_count.is_none());

        // A clean buffer can still have a Save As write in flight.
        shell.update(cx, |s, _| {
            let tab = &mut s.editor_state.tabs[0];
            tab.content.clone_from(&tab.saved_content);
            tab.saving_state = crate::chrome::editor::EditorSavingState::Saving;
            assert!(!s.editor_state.has_unsaved_editors());
        });
        assert!(!should_close_main(w, cx));
        assert!(shell.read(cx).sftp_state.close_pause.is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn window_close_confirmation_cannot_cover_a_replacement_transfer_with_the_same_count() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(profile.path());
    let main = ui.update(|w, _| w.window_handle());
    app.update(|cx| install(main, shell.clone(), cx));
    ui.update(|w, cx| {
        set_close_to_tray(false, cx);
        shell.update(cx, |s, _| s.sftp_state.transfers.push(paused("old")));
        assert!(!should_close_main(w, cx));
        shell.update(cx, |s, cx| {
            assert_eq!(s.pending_quit_transfers_count, Some(1));
            s.sftp_state.transfers = vec![paused("new")];
            s.handle_overlay_action(OverlayAction::QuitTransfersConfirm, w, cx);
            assert!(!s.transfers_confirmed_force_close);
            assert!(s.sftp_state.close_pause.is_none());
        });
    });
    ui.update(|w, cx| {
        assert!(!should_close_main(w, cx));
        shell.update(cx, |s, cx| {
            assert_eq!(s.pending_quit_transfers_count, Some(1));
            s.handle_overlay_action(OverlayAction::QuitTransfersCancel, w, cx);
            assert_eq!(s.sftp_state.transfers[0].status, SftpTransferStatus::Paused);
        });
    });
    app.quit();
}
