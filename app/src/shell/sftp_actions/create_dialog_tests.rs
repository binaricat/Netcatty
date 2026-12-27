use super::*;
use crate::chrome::sftp::state::SftpModalState;

fn open(shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, is_folder: bool) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::OpenNewEntryModal {
                side: Left, is_folder, tree_directory: None,
            }, cx);
        });
        w.render_frame(cx);
    });
    wait(ui, "new entry", |ui| ui.debug_bounds("sftp-new-submit").is_some());
}

#[::core::prelude::v1::test]
fn create_names_match_pasted_js_whitespace_from_input_through_commit() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let dir = root.path().join("source");
    for (folder, name) in [(false, "\u{85}report.txt"), (true, "资料夹")] {
        open(&shell, &mut ui, folder);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                for draft in ["\u{feff} \u{feff}", " \u{feff}CON.txt "] {
                    if folder && draft.contains("CON") { continue; }
                    s.handle_sftp_action(SftpAction::SetEntryNameInput(draft.into()), cx);
                    s.handle_sftp_action(SftpAction::SubmitNewEntry, cx);
                    assert!(matches!(&s.sftp_state.active_modal,
                        Some(SftpModalState::NewEntry { mutation, error, .. })
                        if !mutation.busy && !mutation.confirm_overwrite && error.is_some() == draft.contains("CON")));
                }
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("sftp-new-error").is_some(), !folder);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SetEntryNameInput(format!(" \u{feff}{name}\u{feff} ")), cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sftp-new-error").is_none());
        click(&mut ui, "sftp-new-submit");
        wait(&mut ui, "entry saved", |ui| ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none()));
        assert!(dir.join(name).exists());
        assert_eq!(dir.join(name).is_dir(), folder);
        assert_eq!(fs::read(dir.join("report.txt")).unwrap(), b"source");
    }
}

#[::core::prelude::v1::test]
fn create_footer_stacks_and_dismisses_pending_without_resubmitting() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    for folder in [false, true] {
        open(&shell, &mut ui, folder);
        for width in [640., 639., 390.] {
            ui.simulate_resize(size(px(width), px(760.)));
            ui.update(|w, cx| w.render_frame(cx));
            let create = ui.debug_bounds("sftp-new-submit").unwrap();
            let cancel = ui.debug_bounds("sftp-new-cancel").unwrap();
            assert_eq!(create.size.height, px(40.));
            if width < 640. {
                assert!(create.bottom() <= cancel.top());
                assert_eq!(create.size.width, cancel.size.width);
            } else {
                assert_eq!(create.top(), cancel.top());
            }
        }
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::SetEntryNameInput("pending".into()));
                s.sftp_state.apply(SftpAction::SubmitNewEntry);
                assert!(matches!(&s.sftp_state.active_modal, Some(SftpModalState::NewEntry {mutation, ..}) if mutation.busy));
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "sftp-new-submit");
        click(&mut ui, "sftp-new-cancel");
        ui.read(|cx| assert!(shell.read(cx).sftp_state.active_modal.is_none()));
        assert!(!root.path().join("source/pending").exists());
    }
}

#[::core::prelude::v1::test]
fn tree_new_entry_uses_clicked_directory_and_checks_nested_collisions_on_disk() {
    use super::shortcut_tests::mouse;

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let source = root.path().join("source");
    let nested = source.join("folder/child");
    fs::create_dir(&nested).unwrap();
    let stale = nested.join("removed.txt");
    fs::write(&stale, b"old").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "first child", |ui| ui.debug_bounds("sftp-tree-exp-left-1").is_some());
    click(&mut ui, "sftp-tree-exp-left-1");
    wait(&mut ui, "nested listing", |ui| ui.read(|cx| {
        shell.read(cx).sftp_state.raw_entries(LOCAL_FS_KEY, nested.to_str().unwrap())
            .iter().any(|entry| entry.name == "removed.txt")
    }));
    fs::remove_file(&stale).unwrap();

    for (row, menu, folder, name) in [
        ("sftp-row-left-2", "sftp-ctx-new-file-left", false, "removed.txt"),
        ("sftp-row-left-1", "sftp-ctx-new-folder-left", true, "new-child"),
    ] {
        mouse(&mut ui, row, MouseButton::Right, false);
        click(&mut ui, menu);
        wait(&mut ui, "entry dialog", |ui| ui.debug_bounds("sftp-new-submit").is_some());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                assert!(matches!(&s.sftp_state.active_modal,
                    Some(SftpModalState::NewEntry { directory, is_folder, name, .. })
                        if directory == nested.to_str().unwrap() && *is_folder == folder && name.is_empty()));
                s.handle_sftp_action(SftpAction::SetEntryNameInput(name.into()), cx);
            });
            w.render_frame(cx);
        });
        click(&mut ui, "sftp-new-submit");
        wait(&mut ui, "nested entry committed", |ui| ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state.active_modal.is_none() && state.raw_entries(LOCAL_FS_KEY, nested.to_str().unwrap())
                .iter().any(|entry| entry.name == name)
        }));
        assert!(nested.join(name).exists());
        assert_eq!(nested.join(name).is_dir(), folder);
        assert!(!source.join(name).exists());
        assert!(!source.join("folder").join(name).exists());
    }
}
