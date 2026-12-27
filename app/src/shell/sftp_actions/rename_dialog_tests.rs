use super::*;
use crate::chrome::sftp::state::SftpModalState;
use crate::ui_bridge::UiInputRegistry;

fn open_report(shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext) {
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::OpenRenameModal {
                    side: Left,
                    name: "report.txt".into(),
                },
                cx,
            );
        });
        window.render_frame(cx);
    });
    wait(ui, "rename dialog", |ui| {
        ui.debug_bounds("sftp-rename-submit").is_some()
    });
}

#[::core::prelude::v1::test]
fn rename_caret_starts_at_end_and_busy_dialog_can_be_dismissed_on_narrow_windows() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    open_report(&shell, &mut ui);
    ui.update(|window, cx| {
        let input =
            UiInputRegistry::input(window.window_handle().window_id(), "sftp.modal.rename", cx)
                .unwrap();
        let input = input.read(cx);
        assert!(input.focus_handle(cx).is_focused(window));
        assert_eq!(input.value().as_ref(), "report.txt");
        assert_eq!(input.selected_range(), 10..10);
    });
    let submit = ui.debug_bounds("sftp-rename-submit").unwrap();
    let cancel = ui.debug_bounds("sftp-rename-cancel").unwrap();
    assert_eq!(submit.top(), cancel.top());
    assert_eq!(submit.size.height, px(40.));
    ui.simulate_keystrokes("x");
    ui.simulate_resize(size(px(390.), px(800.)));
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            // Stop at the reducer transition so even a fast local FS cannot
            // complete the request before the busy controls are exercised.
            s.sftp_state.apply(SftpAction::SubmitRename);
            assert!(matches!(&s.sftp_state.active_modal,
                Some(SftpModalState::Rename { mutation, new_name, .. })
                    if mutation.busy && new_name == "report.txtx"));
            cx.notify();
        });
        window.render_frame(cx);
    });
    ui.run_until_parked();
    let submit = ui.debug_bounds("sftp-rename-submit").unwrap();
    let cancel = ui.debug_bounds("sftp-rename-cancel").unwrap();
    assert!(submit.bottom() <= cancel.top());
    assert_eq!(submit.size.width, cancel.size.width);
    click(&mut ui, "sftp-rename-cancel");
    wait(&mut ui, "dismiss pending rename", |ui| {
        ui.debug_bounds("sftp-rename-dialog").is_none()
    });
}

#[::core::prelude::v1::test]
fn rename_reply_refreshes_files_without_dismissing_a_later_dialog() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let dir = root.path().join("source");
    open_report(&shell, &mut ui);
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::SetEntryNameInput("\u{feff} result.txt \u{feff}".into()),
                cx,
            );
            s.handle_sftp_action(SftpAction::SubmitRename, cx);
            s.handle_sftp_action(SftpAction::CloseModal, cx);
            assert!(s.sftp_state.active_modal.is_none());
            s.handle_sftp_action(
                SftpAction::OpenRenameModal {
                    side: Left,
                    name: "folder".into(),
                },
                cx,
            );
        });
        window.render_frame(cx);
    });
    wait(&mut ui, "directory refreshed after rename", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .sftp_state
                .raw_entries(LOCAL_FS_KEY, dir.to_str().unwrap())
                .iter()
                .any(|e| e.name == "result.txt")
        })
    });
    assert_eq!(fs::read(dir.join("result.txt")).unwrap(), b"source");
    ui.read(|cx| {
        assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::Rename { mutation, new_name, .. })
                if !mutation.busy && new_name == "folder"));
    });
    ui.simulate_keystrokes("x enter");
    wait(&mut ui, "Enter renames the second target", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(dir.join("folderx").is_dir());
}

#[::core::prelude::v1::test]
fn rename_reopening_identical_basename_resets_old_selection_and_late_input() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    for (key, name, dialog, cancel) in [
        (
            "sftp.modal.rename",
            "report.txt",
            "sftp-rename-dialog",
            "sftp-rename-cancel",
        ),
        (
            "sftp.modal.new_entry",
            "untitled.txt",
            "sftp-new-entry-dialog",
            "sftp-new-cancel",
        ),
    ] {
        let open = |ui: &mut VisualTestContext| {
            if key == "sftp.modal.rename" {
                open_report(&shell, ui);
            } else {
                click(ui, "sftp-new-file-left");
                wait(ui, "new file", |ui| ui.debug_bounds(dialog).is_some());
            }
        };
        open(&mut ui);
        let old = ui.update(|w, cx| {
            let input = UiInputRegistry::input(w.window_handle().window_id(), key, cx).unwrap();
            assert_eq!(input.read(cx).value().as_ref(), name);
            input.update(cx, |s, cx| s.set_selected_range(0..6, cx));
            input
        });
        click(&mut ui, cancel);
        wait(&mut ui, "first dialog closed", |ui| {
            ui.debug_bounds(dialog).is_none()
        });
        open(&mut ui);
        let bounds = ui.debug_bounds(dialog).unwrap();
        ui.update(|w, cx| {
            let input = UiInputRegistry::input(w.window_handle().window_id(), key, cx).unwrap();
            assert_eq!(input.read(cx).selected_range(), name.len()..name.len());
            let mut ime = gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, old), w);
            ime.commit_text("猫", cx);
        });
        ui.run_until_parked();
        ui.read(|cx| {
            let modal = &shell.read(cx).sftp_state.active_modal;
            assert!(matches!(modal,
                Some(SftpModalState::Rename { new_name: current, .. }
                    | SftpModalState::NewEntry { name: current, .. }) if current == name));
        });
        click(&mut ui, cancel);
        wait(&mut ui, "second dialog closed", |ui| {
            ui.debug_bounds(dialog).is_none()
        });
    }
}
