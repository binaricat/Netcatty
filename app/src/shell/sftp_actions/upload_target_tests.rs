use super::*;
use netcatty_transport::sftp::LocalFsSession;

fn mount(shell: &mut NetcattyShell, fingerprint: &str) {
    shell.sftp_controller.register_session(
        "mock-target",
        fingerprint,
        Arc::new(LocalFsSession::new(None)),
    );
    let tab = shell.sftp_state.right.active_tab_mut().unwrap();
    tab.fs_key = "mock-target".into();
    tab.is_local = false;
    tab.host_id = Some("host".into());
}

#[::core::prelude::v1::test]
fn clipboard_upload_rechecks_endpoint_and_keeps_original_background_tab() {
    for changed in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), false);
        let source = root.path().join("paste.txt");
        let target = root.path().join("target/paste.txt");
        fs::write(&source, b"clipboard upload").unwrap();
        ui.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::ExternalPaths(
                ExternalPaths(vec![source.clone()].into()),
            )));
            shell.update(cx, |s, cx| {
                mount(s, "original");
                s.handle_sftp_action(SftpAction::PasteNativeClipboard(Right), cx);
                let Some(SftpModalState::ClipboardUpload { request, .. }) =
                    &s.sftp_state.active_modal
                else {
                    panic!("missing upload confirmation")
                };
                let request = *request;
                if changed {
                    mount(s, "rebound");
                } else {
                    s.sftp_state.apply(SftpAction::OpenLocalTab(Right));
                }
                s.handle_sftp_action(SftpAction::ConfirmClipboardUpload(request), cx);
            });
        });
        wait(&mut ui, "pending paste settled", |ui| {
            target.exists() || ui.read(|cx| shell.read(cx).sftp_state.status_banner.is_some())
        });
        assert_eq!(
            target.exists(),
            !changed,
            "destination identity changed={changed}"
        );
        if !changed {
            assert_eq!(fs::read(&target).unwrap(), b"clipboard upload");
        }
        assert_eq!(fs::read(&source).unwrap(), b"clipboard upload");
    }
}

#[::core::prelude::v1::test]
fn file_picker_upload_rejects_a_closed_target_even_if_the_session_is_still_registered() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(root.path(), false);
    let source = root.path().join("upload.txt");
    let target = root.path().join("target/upload.txt");
    fs::write(&source, b"picker upload").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            mount(s, "original");
            let tab_id = s.sftp_state.right.active_tab_id.clone();
            s.handle_sftp_action(
                SftpAction::RequestUploadFiles {
                    side: Right,
                    target_dir: target.parent().unwrap().to_str().unwrap().into(),
                },
                cx,
            );
            s.sftp_state.apply(SftpAction::CloseTab {
                side: Right,
                tab_id,
            });
        })
    });
    app.simulate_path_prompt_response(|_| Some(vec![source]));
    wait(&mut ui, "pending upload settled", |ui| {
        target.exists() || ui.read(|cx| shell.read(cx).sftp_state.status_banner.is_some())
    });
    assert!(!target.exists());
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn native_drop_does_not_upload_a_different_file_at_the_lossy_display_path() {
    use std::os::unix::ffi::OsStringExt;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let invalid = root
        .path()
        .join(std::ffi::OsString::from_vec(b"raw-\xff".to_vec()));
    let other = root.path().join("raw-�");
    let target = root.path().join("target/folder/raw-�");
    let empty = root.path().join("empty.txt");
    // Some platforms reject the original path outright. Only the lossy alias exists.
    fs::write(&other, b"never upload").unwrap();
    fs::write(&empty, b"").unwrap();
    let position = ui.debug_bounds("sftp-row-right-0").unwrap().center();
    ui.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(vec![invalid, empty].into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position });
    ui.simulate_event(FileDropEvent::Submit { position });
    ui.simulate_event(FileDropEvent::Ended);
    wait(&mut ui, "readable empty drop accepted", |_| {
        root.path().join("target/folder/empty.txt").exists()
    });
    assert!(
        !target.exists(),
        "a display-only replacement filename was uploaded"
    );
    ui.read(|cx| {
        assert!(shell
            .read(cx)
            .sftp_state
            .status_banner
            .as_deref()
            .is_some_and(|m| m.contains("UTF-8")))
    });
    assert_eq!(fs::read(other).unwrap(), b"never upload");
}

#[::core::prelude::v1::test]
fn local_drop_without_paths_does_not_start_any_transfer() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::DropLocalPaths {
                    side: Right,
                    directory: root.path().join("target").to_str().unwrap().into(),
                    paths: vec![],
                },
                cx,
            );
            assert!(s
                .sftp_state
                .status_banner
                .as_deref()
                .is_some_and(|m| m.contains("extract")));
            assert!(s.sftp_state.transfers.is_empty());
        })
    });
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn rejected_external_paths_never_replay_the_internal_cut() {
    use std::os::unix::ffi::OsStringExt;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let invalid = root
        .path()
        .join(std::ffi::OsString::from_vec(b"raw-\xff".to_vec()));
    click(&mut ui, "sftp-row-left-1");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::CutSelected(Left), cx);
            let before = s.sftp_state.clipboard.clone().unwrap();
            cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::ExternalPaths(
                ExternalPaths(vec![invalid].into()),
            )));
            s.handle_sftp_action(SftpAction::PasteNativeClipboard(Right), cx);
            assert!(s
                .sftp_state
                .status_banner
                .as_deref()
                .is_some_and(|m| m.contains("UTF-8")));
            assert_eq!(s.sftp_state.clipboard.as_ref(), Some(&before));
            assert!(s.sftp_state.transfers.is_empty());
        })
    });
}

#[::core::prelude::v1::test]
fn clipboard_upload_reports_mixed_results_and_skip_only_after_confirmation() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let hub = ToastHub::global();
    let source = root.path().join("paste.txt");
    let removed = root.path().join("removed.txt");
    let dest = root.path().join("target/paste.txt");
    fs::write(&source, b"published").unwrap();
    fs::write(&removed, b"removed after paste").unwrap();
    ui.update(|_, cx| shell.update(cx, |s, _| mount(s, "original")));
    let paste = |ui: &mut VisualTestContext, paths: Vec<std::path::PathBuf>| {
        ui.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::ExternalPaths(
                ExternalPaths(paths.into()),
            )));
            shell.update(cx, |s, cx| s.handle_sftp_action(SftpAction::PasteNativeClipboard(Right), cx));
        });
        wait(ui, "clipboard upload confirmation", |ui| {
            ui.debug_bounds("sftp-clipboard-confirm").is_some()
        });
    };
    let folder = root.path().join("regular-folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("one"), b"first").unwrap();
    fs::write(folder.join("two"), b"second").unwrap();
    paste(&mut ui, vec![source.clone(), removed.clone(), folder]);
    assert!(!dest.exists());
    fs::remove_file(removed).unwrap();
    click(&mut ui, "sftp-clipboard-confirm");
    wait(&mut ui, "clipboard upload results", |_| {
        hub.snapshot().iter().any(|t| t.kind == ToastKind::Error
            && t.title.as_deref() == Some("SFTP") && t.message.starts_with("Upload failed: removed.txt - "))
    });
    assert_eq!(fs::read(&dest).unwrap(), b"published");
    assert_eq!(fs::read(root.path().join("target/regular-folder/one")).unwrap(), b"first");
    assert_eq!(fs::read(root.path().join("target/regular-folder/two")).unwrap(), b"second");
    assert!(hub.snapshot().iter().any(|t| t.kind == ToastKind::Success && t.message == "Uploaded 3 items."));
    assert!(ui.debug_bounds("global-sftp-transfer-center").is_some());
    click(&mut ui, "top-tabs-transfers");
    for item in hub.snapshot() {
        hub.dismiss(&item.id);
    }
    fs::write(&source, b"keep original").unwrap();
    paste(&mut ui, vec![source]);
    click(&mut ui, "sftp-clipboard-confirm");
    wait(&mut ui, "clipboard conflict", |ui| ui.debug_bounds("sftp-conflict-skip").is_some());
    click(&mut ui, "sftp-conflict-skip");
    wait(&mut ui, "clipboard cancellation", |_| {
        hub.snapshot().iter().any(|t| t.kind == ToastKind::Info && t.message == "Upload cancelled.")
    });
    assert!(!hub.snapshot().iter().any(|t| t.kind == ToastKind::Success));
    assert_eq!(fs::read(&dest).unwrap(), b"published");
}

#[::core::prelude::v1::test]
fn external_upload_notices_folder_picker_and_drop_use_actual_file_results() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(root.path(), false);
    let folder = root.path().join("docs");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("one"), b"first").unwrap();
    fs::write(folder.join("two"), b"second").unwrap();
    let target = root.path().join("target");
    let hub = ToastHub::global();
    let m = ui.read(|cx| netcatty_ui::i18n::Messages::current(cx));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        mount(s, "original");
        s.handle_sftp_action(SftpAction::RequestUploadFolder {
            side: Right,
            target_dir: target.display().to_string(),
        }, cx);
    }));
    assert!(app.did_prompt_for_paths());
    let extra = root.path().join("unselected");
    fs::create_dir(&extra).unwrap();
    fs::write(extra.join("private"), b"do not upload").unwrap();
    // The GPUI test picker rejects a second selection itself. Exercise a
    // misbehaving platform response at the boundary that consumes its paths.
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let chosen = s.picked_upload_paths(&[folder.clone(), extra], true, cx);
        assert_eq!(chosen, [folder.to_str().unwrap()]);
    }));
    app.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        assert_eq!(options.prompt.as_deref(), Some(m.text("sftp.context.uploadFolder")));
        Some(vec![folder])
    });
    wait(&mut ui, "folder upload success", |_| {
        hub.snapshot().iter().any(|t| t.kind == ToastKind::Success
            && t.message == format!("{}: docs", m.text("sftp.uploadFolder")))
    });
    assert!(ui.debug_bounds("global-sftp-transfer-center").is_some());
    click(&mut ui, "top-tabs-transfers");
    assert!(!target.join("unselected").exists());
    assert_eq!(fs::read(target.join("docs/one")).unwrap(), b"first");
    assert_eq!(fs::read(target.join("docs/two")).unwrap(), b"second");
    let source = root.path().join("uploaded");
    fs::write(&source, b"valid").unwrap();
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.handle_sftp_action(SftpAction::DropLocalPaths {
            side: Right,
            directory: target.display().to_string(),
            paths: vec![source, root.path().join("missing")],
        }, cx);
    }));
    wait(&mut ui, "dropped files show partial success", |_| {
        hub.snapshot().iter().any(|t| t.kind == ToastKind::Info
            && t.message == m.format("sftp.upload.partialSuccess", &[("success","1"),("failed","1")]))
    });
    assert!(ui.debug_bounds("global-sftp-transfer-center").is_none());
    assert_eq!(fs::read(target.join("uploaded")).unwrap(), b"valid");
    assert!(hub.snapshot().iter().any(|t| t.kind == ToastKind::Error
        && t.message.starts_with(&format!("{}: missing - ", m.text("sftp.error.uploadFailed")))));
}

#[::core::prelude::v1::test]
fn mixed_folder_drop_opens_transfer_center_once_before_conflict_resolution() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let src = root.path().join("source");
    let dest = root.path().join("target");
    let folders = [src.join("a"), src.join("b")];
    for folder in &folders {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join("nested"), b"content").unwrap();
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.handle_sftp_action(SftpAction::DropLocalPaths {
            side: Right,
            directory: dest.display().to_string(),
            paths: vec![src.join("report.txt"), folders[0].clone(), folders[1].clone()],
        }, cx);
    }));
    wait(&mut ui, "mixed drop before upload", |ui| {
        ui.debug_bounds("global-sftp-transfer-center").is_some()
            && ui.debug_bounds("sftp-conflict-skip").is_some()
    });
    click(&mut ui, "sftp-conflict-skip");
    wait(&mut ui, "both roots transferred", |_| {
        folders.iter().all(|folder| {
            fs::read(dest.join(folder.file_name().unwrap()).join("nested"))
                .is_ok_and(|data| data == b"content")
        })
    });
    assert_eq!(fs::read(dest.join("report.txt")).unwrap(), b"target");
}

#[::core::prelude::v1::test]
fn filtered_clipboard_upload_keeps_list_selection_but_prunes_hidden_tree_rows() {
    use super::shortcut_tests::mouse;
    use crate::chrome::sftp::state::FilterDirectory;

    for (tree, multi, into_folder) in [
        (false, false, true),
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let source = root.path().join("paste.txt");
        fs::write(&source, b"filtered paste").unwrap();
        let parent = root.path().join("target");
        let folder = parent.join("folder");
        let (target, other) = if into_folder { (&folder, &parent) } else { (&parent, &folder) };

        click(&mut ui, "sftp-row-right-0");
        if multi {
            mouse(&mut ui, "sftp-row-right-1", MouseButton::Left, true);
        }
        ui.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::ExternalPaths(
                ExternalPaths(vec![source.clone()].into()),
            )));
            shell.update(cx, |s, cx| {
                let state = &mut s.sftp_state;
                let directory = FilterDirectory::of(state.right.active_tab().unwrap());
                state.apply(SftpAction::ToggleFilter(Right));
                state.apply(SftpAction::SetFilter {
                    side: Right,
                    directory,
                    query: if multi { "folder" } else { "report" }.into(),
                });
                assert_eq!(state.selected_paths(Right).len(), usize::from(multi));
                s.handle_sftp_action(SftpAction::PasteNativeClipboard(Right), cx);
                let Some(SftpModalState::ClipboardUpload { request, directory, .. }) =
                    &s.sftp_state.active_modal
                else {
                    panic!("missing upload confirmation")
                };
                assert_eq!(std::path::Path::new(directory), target, "tree={tree} multi={multi}");
                let request = *request;
                s.handle_sftp_action(SftpAction::ConfirmClipboardUpload(request), cx);
            });
        });
        wait(&mut ui, "filtered paste landed in confirmed folder", |_| {
            fs::read(target.join("paste.txt")).is_ok_and(|bytes| bytes == b"filtered paste")
        });
        assert!(!other.join("paste.txt").exists());
    }
}

#[::core::prelude::v1::test]
fn clipboard_upload_preview_scrolls_and_dismissal_is_scoped_to_the_paste() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let files: Vec<_> = (0..7).map(|n| {
        let path = root.path().join(format!("{}-{n}.txt", "report".repeat(15)));
        fs::write(&path, b"source").unwrap();
        path
    }).collect();
    let paste = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::ExternalPaths(
                ExternalPaths(files.clone().into()),
            )));
            let request = shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::PasteNativeClipboard(Right), cx);
                let Some(SftpModalState::ClipboardUpload { request, directory, .. }) =
                    &mut s.sftp_state.active_modal else { panic!("missing paste") };
                *directory = format!("/home/{}", "archive".repeat(16));
                *request
            });
            w.render_frame(cx);
            request
        })
    };
    ui.update(|_, cx| shell.update(cx, |s, _| mount(s, "preview")));
    let first = paste(&mut ui);
    for (width, expected) in [(640., 448.), (639., 607.), (380., 348.)] {
        ui.simulate_resize(size(px(width), px(800.)));
        ui.update(|w, cx| w.render_frame(cx));
        let dialog = ui.debug_bounds("sftp-clipboard-upload").unwrap();
        let target = ui.debug_bounds("sftp-clipboard-target").unwrap();
        let preview = ui.debug_bounds("sftp-clipboard-preview").unwrap();
        let cancel = ui.debug_bounds("sftp-clipboard-cancel").unwrap();
        let upload = ui.debug_bounds("sftp-clipboard-confirm").unwrap();
        assert_eq!(dialog.size.width, px(expected));
        assert_eq!(target.size.width, dialog.size.width - px(50.));
        assert!(target.size.height > px(38.), "destination failed to wrap: {target:?}");
        assert_eq!(preview.top() - target.bottom(), px(12.));
        assert_eq!(preview.size.height, px(160.));
        assert_eq!(upload.size.height, px(40.));
        assert_eq!(preview.right(), upload.right());
        assert!(ui.debug_bounds("sftp-clipboard-file-4").is_some());
        assert!(ui.debug_bounds("sftp-clipboard-file-5").is_none());
        if width < 640. {
            assert_eq!(upload.bottom(), cancel.top());
            assert_eq!(upload.size.width, preview.size.width);
        } else {
            assert_eq!(cancel.right() + px(8.), upload.left());
        }
    }
    let list = ui.debug_bounds("sftp-clipboard-preview").unwrap();
    ui.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
        ..Default::default()
    });
    wait(&mut ui, "clipboard overflow row", |ui| {
        ui.debug_bounds("sftp-clipboard-more").is_some_and(|b| list.contains(&b.center()))
    });
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "Cancel has initial focus", |ui| {
        ui.debug_bounds("sftp-clipboard-upload").is_none()
    });
    let second = paste(&mut ui);
    assert_ne!(first, second);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::CancelClipboardUpload(first), cx);
            s.handle_sftp_action(SftpAction::ConfirmClipboardUpload(first), cx);
            assert!(matches!(&s.sftp_state.active_modal,
                Some(SftpModalState::ClipboardUpload { request, .. }) if *request == second));
            s.handle_sftp_action(SftpAction::CancelClipboardUpload(second), cx);
            assert!(s.sftp_state.active_modal.is_none());
        })
    });
}

#[::core::prelude::v1::test]
fn native_clipboard_deduplicates_sources_without_merging_equal_names() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let first = root.path().join("z/shared.txt");
    let second = root.path().join("a/shared.txt");
    for file in [&first, &second] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, b"source").unwrap();
    }
    ui.update(|_, cx| {
        let files = vec![first.clone(), first.clone(), second.clone(), first.clone()];
        cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::ExternalPaths(
            ExternalPaths(files.into()),
        )));
        shell.update(cx, |s, cx| {
            mount(s, "duplicate");
            s.handle_sftp_action(SftpAction::PasteNativeClipboard(Right), cx);
            let Some(SftpModalState::ClipboardUpload { paths, .. }) =
                &s.sftp_state.active_modal else { panic!("missing paste") };
            assert_eq!(paths, &[first.to_str().unwrap(), second.to_str().unwrap()]);
        });
    });
}
