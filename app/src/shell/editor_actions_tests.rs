use super::super::ui_test_support::{click, window};
use super::*;
use crate::chrome::sftp::state::LOCAL_FS_KEY;
use gpui_kit::test::TestWindowExt;

#[track_caller]
pub(super) fn until(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    condition: impl Fn(&NetcattyShell) -> bool,
) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
    loop {
        ui.run_until_parked();
        if ui.update(|w, cx| {
            w.render_frame(cx);
            condition(shell.read(cx))
        }) {
            return;
        }
        if std::time::Instant::now() >= end {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                panic!(
                    "editor timed out: opener={}, modal={:?}, active={:?}, prompt={:?}",
                    s.editor_state.file_opener.is_some(),
                    s.editor_state.modal.as_ref().map(|m| (
                        m.loading,
                        m.content.clone(),
                        m.has_bom
                    )),
                    s.editor_state.active_tab().map(|t| (
                        &t.content,
                        t.loading,
                        t.is_saving(),
                        &t.save_error
                    )),
                    s.editor_state.unsaved_prompt.pending
                );
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[::core::prelude::v1::test]
fn editor_save_without_authenticated_source_preserves_original_and_draft() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("original.txt");
    std::fs::write(&file, b"original").unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(SFTP_TAB_ID.into());
        let owner = s.sftp_state.left.active_tab_mut().unwrap();
        owner.fs_key = "synthetic-remote".into();
        owner.host_id = Some("fixture".into());
        assert!(owner.browse_source.is_none());
        assert!(s.sftp_controller.session(&owner.fs_key).is_err());
        s.editor_state.open_modal(owner.fs_key.clone(), owner.id.clone(), "fixture", "lab",
            "original.txt", file.to_str().unwrap(), "original", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "草稿\r\n".into();
        s.handle_editor_action(EditorAction::SaveModal, cx);
    }));
    until(&mut ui, &shell, |s| s.editor_state.modal.as_ref().unwrap().save_error.is_some());
    ui.read(|cx| {
        let draft = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert!(draft.save_error.as_deref().unwrap().contains("Original SFTP connection settings"));
        assert_eq!(draft.content, "草稿\r\n");
        assert!(draft.is_dirty());
    });
    assert_eq!(std::fs::read(file).unwrap(), b"original");
}

#[::core::prelude::v1::test]
fn scp_editor_only_offers_local_copies_in_the_loaded_encoding() {
    use netcatty_transport::sftp::{ActiveFileProtocol, LocalFsSession};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("work");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("latin.txt");
    std::fs::write(&file, b"caf\xe9\r\n").unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(SFTP_TAB_ID.into());
        let owner = s.sftp_state.left.active_tab_mut().unwrap();
        owner.fs_key = "scp".into();
        owner.host_id = Some("lab".into());
        let owner_tab_id = owner.id.clone();
        s.sftp_controller.register_ssh_filesystem(
            "scp", "fixture".into(), std::sync::Arc::new(LocalFsSession::new(None)), ActiveFileProtocol::Scp,
        );
        s.open_builtin_editor(OpenEditorRequest {
            title: "latin.txt".into(), path: file.to_str().unwrap().into(),
            host_label: "lab".into(), fs_key: "scp".into(), owner_tab_id,
            host_id: "lab".into(), size: 6, encoding: "ISO-8859-1".into(),
        }, cx);
    }));
    until(&mut ui, &shell, |s| s.editor_state.modal.as_ref().is_some_and(|m| m.content == "café\r\n"));
    // 1. Direct Save on SCP succeeds in loaded ISO-8859-1 encoding and normalizes CRLF -> LF.
    ui.update(|w, cx| {
        shell.update(cx, |s, _| s.editor_state.modal.as_mut().unwrap().content.push('ñ'));
        w.render_frame(cx);
    });
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_saving() && !m.is_dirty() && m.save_error.is_none())
    });
    assert_eq!(std::fs::read(&file).unwrap(), b"caf\xe9\n\xf1");

    // A copy preserves the draft but cannot acknowledge a failed original write.
    let moved = root.path().join("moved");
    for modal in [true, false] {
        std::fs::rename(&dir, &moved).unwrap();
        ui.update(|w, cx| {
            shell.update(cx, |s, _| s.editor_state.modal.as_mut().unwrap().content.push('!'));
            w.render_frame(cx);
        });
        if !modal {
            click(&mut ui, "editor-btn-promote");
            until(&mut ui, &shell, |s| s.active_tab_id.starts_with(EDITOR_TAB_ID_PREFIX));
        }
        click(&mut ui, "editor-btn-save");
        until(&mut ui, &shell, |s| {
            let (saving, dirty, error) = if modal {
                let m = s.editor_state.modal.as_ref().unwrap();
                (m.is_saving(), m.is_dirty(), m.save_error.as_deref())
            } else {
                let t = s.editor_state.active_tab().unwrap();
                (t.is_saving(), t.is_dirty(), t.save_error.as_deref())
            };
            !saving && dirty && error.is_some()
        });
        assert!(ui.debug_bounds("editor-header-save-error").is_some());
        assert!(ui.debug_bounds("editor-btn-save").is_some());
        assert!(ui.debug_bounds("editor-remote-copy").is_none());
        let dest = root.path().join(if modal { "modal" } else { "tab" });
        click(&mut ui, "editor-save-copy");
        app.simulate_new_path_selection(|_| Some(dest.clone()));
        until(&mut ui, &shell, |s| {
            let status = if modal {
                &s.editor_state.modal.as_ref().unwrap().copy_status
            } else {
                &s.editor_state.active_tab().unwrap().copy_status
            };
            status.result.as_ref().is_some_and(|r| r.error.is_none() && r.path == dest.to_str().unwrap())
        });
        let snapshot: &[u8] = if modal { b"caf\xe9\r\n\xf1!" } else { b"caf\xe9\r\n\xf1!!" };
        let before: &[u8] = if modal { b"caf\xe9\n\xf1" } else { b"caf\xe9\n\xf1!" };
        assert_eq!(std::fs::read(dest).unwrap(), snapshot);
        assert_eq!(std::fs::read(moved.join("latin.txt")).unwrap(), before);
        assert!(ui.debug_bounds("editor-header-save-error").is_some());

        std::fs::rename(&moved, &dir).unwrap();
        click(&mut ui, "editor-btn-save");
        until(&mut ui, &shell, |s| {
            if modal {
                let m = s.editor_state.modal.as_ref().unwrap();
                !m.is_saving() && !m.is_dirty() && m.save_error.is_none()
            } else {
                let t = s.editor_state.active_tab().unwrap();
                !t.is_saving() && !t.is_dirty() && t.save_error.is_none()
            }
        });
        assert!(ui.debug_bounds("editor-header-save-error").is_none());
        let saved: &[u8] = if modal { b"caf\xe9\n\xf1!" } else { b"caf\xe9\n\xf1!!" };
        assert_eq!(std::fs::read(&file).unwrap(), saved);
    }
}

#[::core::prelude::v1::test]
fn copy_result_follows_the_request_even_after_switching_documents() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    let dest = root.path().join("snapshot");
    let request = ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.editor_state.open_file("a".into(), "/a".into(), "remote".into(), "first".into());
        let id = s.editor_state.active_tab().unwrap().id.clone();
        s.editor_state.pop_out_tab(&id).unwrap();
        s.editor_state.open_file("b".into(), "/b".into(), "remote".into(), "second".into());
        s.editor_state.dispatch_to_detached = true;
        s.handle_editor_action(EditorAction::SaveCopy { modal: false, local: true }, cx);
        s.editor_state.dispatch_to_detached = false;
        let request = s.editor_state.active_detached_tab().unwrap().copy_status.pending.unwrap();
        s.editor_state.open_file("c".into(), "/c".into(), "remote".into(), "third".into());
        let other = s.editor_state.active_tab().unwrap().id.clone();
        s.editor_state.pop_out_tab(&other).unwrap();
        request
    }));
    app.simulate_new_path_selection(|_| Some(dest.clone()));
    until(&mut ui, &shell, |s| s.editor_state.tabs[0].copy_status.result.is_some());
    assert_eq!(std::fs::read(&dest).unwrap(), b"first");
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.finish_editor_copy(request, Err(anyhow::anyhow!("late")), cx);
        let receipt = s.editor_state.tabs[0].copy_status.result.as_ref().unwrap();
        assert!(receipt.error.is_none());
        assert_eq!(receipt.path, dest.to_str().unwrap());
        assert!(s.editor_state.active_tab().unwrap().copy_status.result.is_none());
        assert!(s.editor_state.active_detached_tab().unwrap().copy_status.result.is_none());
    }));
}

#[::core::prelude::v1::test]
fn remote_editor_copy_never_replaces_a_file_or_marks_the_source_saved() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, _| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.editor_state.open_modal("remote", "owner", "host", "lab", "a.txt", "/a.txt", "\u{feff}old", None).unwrap();
            let modal = s.editor_state.modal.as_mut().unwrap();
            modal.content = "草稿\r\n".into();
            modal.save_error = Some("Remote changed".into());
        });
        w.render_frame(cx);
    });
    let choose_new = ui.update(|_, cx| netcatty_ui::i18n::Messages::current(cx).text("sftp.editor.chooseNew"));
    let conflict = root.path().join("existing");
    std::fs::write(&conflict, b"original").unwrap();
    let copy = root.path().join("copy");
    for path in [None, Some(&conflict), Some(&copy)] {
        click(&mut ui, "editor-save-copy");
        assert!(app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| path.cloned());
        until(&mut ui, &shell, |s| {
            let status = &s.editor_state.modal.as_ref().unwrap().copy_status;
            status.pending.is_none() && match (path, &status.result) {
                (None, None) => true,
                (Some(p), Some(r)) if p == &conflict => r.error.as_ref().is_some_and(|msg| msg.split_once(": ").is_some_and(|(label, detail)| label == choose_new && !detail.is_empty())) && r.path == p.to_str().unwrap(),
                (Some(p), Some(r)) => r.error.is_none() && r.path == p.to_str().unwrap(),
                _ => false,
            }
        });
        assert_eq!(std::fs::read(&conflict).unwrap(), b"original");
        ui.update(|_, cx| {
            let m = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert!(m.is_dirty());
            assert_eq!(m.content, "草稿\r\n");
            assert_eq!(m.save_error.as_deref(), Some("Remote changed"));
        });
    }
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "\u{feff}草稿\r\n");
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(copy).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[::core::prelude::v1::test]
fn editor_modal_escape_respects_the_top_layer_and_viewport() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    for dirty in [false, true] {
        ui.update(|w, cx| {
            shell.update(cx, |s, _| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                s.editor_state.open_modal("remote", "owner", "host", "lab", "a.txt", "/a.txt", "old", None).unwrap();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        let height = ui.update(|w, _| w.viewport_size().height);
        let card = ui.debug_bounds("text-editor-modal-content").unwrap();
        assert!((card.size.height - height * 0.85).abs() <= px(1.));
        if dirty {
            ui.simulate_input("x");
            until(&mut ui, &shell, |s| s.editor_state.modal.as_ref().unwrap().is_dirty());
        }
        ui.simulate_keystrokes("escape");
        if !dirty {
            until(&mut ui, &shell, |s| s.editor_state.modal.is_none());
            continue;
        }
        until(&mut ui, &shell, |s| s.editor_state.unsaved_prompt.is_open());
        ui.simulate_keystrokes("escape");
        until(&mut ui, &shell, |s| !s.editor_state.unsaved_prompt.is_open());
        ui.simulate_input("y");
        until(&mut ui, &shell, |s| s.editor_state.modal.as_ref().unwrap().content.contains("xy"));
    }
}

#[::core::prelude::v1::test]
fn editor_workflow_opens_real_file_saves_reloads_and_honors_close_choices() {
    close_dirty_editor(false);
}

#[::core::prelude::v1::test]
fn closing_dirty_editor_restores_only_the_remaining_session() {
    close_dirty_editor(true);
}

fn close_dirty_editor(keep_session: bool) {
    let root =
        std::env::temp_dir().join(format!("netcatty-editor-window-{}", uuid::Uuid::new_v4()));
    let dir = root.join("files");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("notes.txt");
    std::fs::write(&file, "\u{feff}from disk\r\n").unwrap();
    let (mut test, shell, mut ui) = window(&root);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            let side = SftpPaneSide::Left;
            s.sftp_state
                .pane_mut(side)
                .active_tab_mut()
                .unwrap()
                .current_path = dir.to_str().unwrap().into();
            let entries = TokioRuntime::handle(cx)
                .block_on(
                    s.sftp_controller
                        .list_dir(LOCAL_FS_KEY, dir.to_str().unwrap()),
                )
                .unwrap();
            s.sftp_state
                .set_directory_entries(LOCAL_FS_KEY, dir.to_str().unwrap(), entries);
            s.handle_sftp_action(
                SftpAction::ActivateEntry {
                    side,
                    name: "notes.txt".into(),
                },
                cx,
            );
        })
    });
    until(&mut ui, &shell, |s| s.editor_state.file_opener.is_some());
    click(&mut ui, "file-opener-builtin-btn");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.loading && m.content == "from disk\r\n" && m.has_bom)
    });
    click(&mut ui, "editor-btn-promote");
    until(&mut ui, &shell, |s| {
        s.active_tab_id.starts_with(EDITOR_TAB_ID_PREFIX)
    });
    let edit = |ui: &mut VisualTestContext, content: &str| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let tab_id = s.editor_state.active_tab_id.clone().unwrap();
                s.handle_editor_action(
                    EditorAction::UpdateContent {
                        tab_id,
                        content: content.into(),
                    },
                    cx,
                );
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    edit(&mut ui, "written\r\n");
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .active_tab()
            .is_some_and(|t| !t.is_dirty() && !t.is_saving())
    });
    let saved_message = ui.update(|_, cx| crate::chrome::i18n::Messages::current(cx).text("sftp.editor.saved"));
    assert!(crate::chrome::overlays::ToastHub::global().snapshot().iter().any(|toast|
        toast.title.as_deref() == Some("SFTP")
            && toast.kind == crate::chrome::overlays::ToastKind::Success
            && toast.message == saved_message
    ));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "\u{feff}written\r\n"
    );
    // The shared local filesystem still exists if the tab is reassigned. A draft
    // must not be written through its old connection, even if that path remains writable.
    let previous_host = ui.update(|_, cx| shell.update(cx, |s, _| {
        s.sftp_state.left.active_tab_mut().unwrap().host_id.replace("replacement-host".into())
    }));
    edit(&mut ui, "wrong-target draft");
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| s.editor_state.active_tab().is_some_and(|tab| {
        tab.is_dirty() && tab.save_error.as_deref().is_some_and(|err| err.contains("connection changed"))
    }));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "\u{feff}written\r\n");
    ui.update(|_, cx| shell.update(cx, |s, _| {
        s.sftp_state.left.active_tab_mut().unwrap().host_id = previous_host;
    }));
    edit(&mut ui, "written\r\n");
    click(&mut ui, "editor-btn-popout");
    until(&mut ui, &shell, |s| {
        s.editor_window.is_some() && s.editor_state.has_detached_tabs()
    });
    let mut detached = VisualTestContext::from_window(
        ui.update(|_, cx| shell.read(cx).editor_window.unwrap()),
        &test,
    );
    detached.update(|w, cx| w.render_frame(cx));
    detached.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    detached.simulate_input("detached edit");
    detached.update(|w, cx| w.render_frame(cx));
    // Reopen the same file from its owner pane while the detached window holds an unsaved draft.
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let side = SftpPaneSide::Left;
        let alias = format!("{}//./", dir.display());
        let entries = TokioRuntime::handle(cx).block_on(s.sftp_controller.list_dir(LOCAL_FS_KEY, &alias)).unwrap();
        s.sftp_state.set_directory_entries(LOCAL_FS_KEY, &alias, entries);
        s.sftp_state.pane_mut(side).active_tab_mut().unwrap().current_path = alias;
        s.handle_sftp_action(SftpAction::OpenEntryInEditor { side, name: "notes.txt".into() }, cx);
        assert!(s.editor_state.modal.is_none(), "reopening a different spelling of the same file must focus its existing editor");
        assert_eq!(s.editor_state.tabs.len(), 1);
        let detached = s.editor_state.active_detached_tab().unwrap();
        assert!(detached.is_dirty());
        assert_eq!(detached.content, "detached edit");
    }));
    let owner = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let side = SftpPaneSide::Left;
        let owner = s.sftp_state.pane(side).active_tab().unwrap().id.clone();
        s.handle_sftp_action(SftpAction::OpenLocalTab(side), cx);
        s.handle_sftp_action(SftpAction::CloseTab { side, tab_id: owner.clone() }, cx);
        owner
    }));
    until(&mut detached, &shell, |s| s.editor_state.detached_unsaved_prompt.is_open());
    assert!(ui.debug_bounds("editor-unsaved-backdrop").is_none());
    detached.simulate_keystrokes("escape");
    until(&mut detached, &shell, |s| !s.editor_state.detached_unsaved_prompt.is_open());
    assert!(ui.update(|_, cx| shell.read(cx).sftp_state.pane(SftpPaneSide::Left).tabs.iter().any(|t| t.id == owner)));
    ui.update(|_, cx| shell.update(cx, |s,cx| s.request_close_editor_window(cx)));
    until(&mut detached, &shell, |s| s.editor_state.detached_unsaved_prompt.is_open());
    detached.simulate_keystrokes("escape");
    until(&mut detached, &shell, |s| !s.editor_state.detached_unsaved_prompt.is_open());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "\u{feff}written\r\n");
    click(&mut detached, "editor-btn-save");
    until(&mut detached, &shell, |s| {
        s.editor_state
            .active_detached_tab()
            .is_some_and(|t| !t.is_dirty() && !t.is_saving())
    });
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "\u{feff}detached edit"
    );
    click(&mut detached, "editor-btn-dock");
    until(&mut ui, &shell, |s| {
        s.editor_window.is_none() && s.active_tab_id.starts_with(EDITOR_TAB_ID_PREFIX)
    });
    std::fs::write(&file, "outside\n").unwrap();
    edit(&mut ui, "unsaved draft");
    let tab = ui.read(|cx| shell.read(cx).editor_state.active_tab().unwrap().id.clone());
    let selector: &'static str = Box::leak(format!("editor-top-tab-{tab}").into_boxed_str());
    let reload = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("editor-btn-reload").is_none());
        let center = ui.debug_bounds(selector).unwrap().center();
        ui.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
        ui.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
        ui.run_until_parked();
        click(ui, "tab-ctx-editor-reload");
    };
    reload(&mut ui);
    ui.simulate_keystrokes("escape");
    until(&mut ui, &shell, |s| !s.editor_state.unsaved_prompt.is_open());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "outside\n");
    reload(&mut ui);
    let outside = ui.debug_bounds("editor-unsaved-backdrop").unwrap().origin + point(px(4.), px(4.));
    ui.simulate_mouse_down(outside, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    until(&mut ui, &shell, |s| !s.editor_state.unsaved_prompt.is_open());
    reload(&mut ui);
    click(&mut ui, "editor-unsaved-cancel");
    assert_eq!(
        ui.update(|_, cx| shell
            .read(cx)
            .editor_state
            .active_tab()
            .unwrap()
            .content
            .clone()),
        "unsaved draft"
    );
    reload(&mut ui);
    click(&mut ui, "editor-unsaved-discard");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .active_tab()
            .is_some_and(|t| !t.loading && t.content == "outside\n")
    });
    std::fs::rename(&dir, root.join("moved")).unwrap();
    edit(&mut ui, "recoverable draft");
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .active_tab()
            .is_some_and(|t| !t.is_saving() && t.save_error.is_some() && t.is_dirty())
    });
    assert!(crate::chrome::overlays::ToastHub::global().snapshot().iter().any(|toast|
        toast.title.as_deref() == Some("SFTP")
            && toast.kind == crate::chrome::overlays::ToastKind::Error
            && !toast.message.is_empty()
    ));
    std::fs::rename(root.join("moved"), &dir).unwrap();
    edit(&mut ui, "saved before closing");
    ui.update(|_, cx| shell.update(cx, |s, _| {
        if !keep_session { return; }
        s.tabs.push(crate::model::WorkTabItem {
            id: "kept-session".into(), title: "Fixture".into(), kind: crate::model::WorkTabKind::Ssh,
            distro: None, host_id: Some("fixture".into()), address: Some("fixture.invalid".into()),
            status: crate::model::SessionStatus::Connected,
        });
    }));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.on_close_active_tab_action(&CloseActiveTabAction, w, cx)
        })
    });
    until(&mut ui, &shell, |s| s.editor_state.unsaved_prompt.is_open());
    let backdrop = ui.debug_bounds("editor-unsaved-backdrop").unwrap();
    let viewport = ui.update(|window, _| window.viewport_size());
    assert_eq!(backdrop.origin, point(px(0.), px(0.)));
    assert_eq!(backdrop.size, viewport);
    let error_toast = crate::chrome::overlays::ToastHub::global().snapshot().into_iter()
        .find(|toast| toast.kind == crate::chrome::overlays::ToastKind::Error && toast.title.as_deref() == Some("SFTP"))
        .expect("the failed save still has a visible notification");
    let close: &'static str = Box::leak(format!("toast-close-{}", error_toast.id).into_boxed_str());
    click(&mut ui, close);
    assert!(ui.update(|_, cx| shell.read(cx).editor_state.unsaved_prompt.is_open()));
    click(&mut ui, "editor-unsaved-save");
    until(&mut ui, &shell, |s| {
        s.active_tab_id == (if keep_session { "kept-session" } else { VAULT_TAB_ID }) && s.editor_state.tabs.is_empty()
    });
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "saved before closing"
    );
    if !keep_session {
        test.quit();
        std::fs::remove_dir_all(root).unwrap();
        return;
    }
    ui.update(|_, cx| shell.read(cx).persist_session_tabs(cx));
    test.quit();
    let (mut reopened, shell, ui) = super::super::ui_test_support::offline_window(&root);
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.editor_state.tabs.is_empty());
        assert!(!s.editor_state.unsaved_prompt.is_open());
        assert_eq!(s.active_tab_id, "kept-session");
        assert_eq!(s.tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["kept-session"]);
    });
    reopened.quit();
    assert_eq!(std::fs::read_to_string(file).unwrap(), "saved before closing");
    std::fs::remove_dir_all(root).unwrap();
}

#[::core::prelude::v1::test]
fn language_picker_supports_filter_keyboard_reset_and_escape() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        shell.update(cx, |s, _| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.editor_state
                .open_modal(
                    "local",
                    "owner",
                    "local",
                    "Local",
                    "config.json",
                    "/config.json",
                    "{\"alpha\":true}",
                    None,
                )
                .unwrap();
        });
        w.render_frame(cx);
    });
    for language in ["rust", "swift"] {
        click(&mut ui, "editor-btn-language");
        ui.simulate_input(language);
        until(&mut ui, &shell, |s| s.editor_state.language_picker_open());
        ui.simulate_keystrokes("enter");
        until(&mut ui, &shell, |s| !s.editor_state.language_picker_open());
        ui.read(|cx| {
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.language_id, language);
        });
    }
    click(&mut ui, "editor-btn-language");
    ui.simulate_keystrokes("up enter");
    until(&mut ui, &shell, |s| !s.editor_state.language_picker_open());
    ui.read(|cx| {
        assert_eq!(
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .language_id,
            "yaml"
        )
    });
    click(&mut ui, "editor-clear-language");
    click(&mut ui, "editor-btn-language");
    ui.simulate_input("does-not-exist");
    ui.simulate_keystrokes("enter escape");
    until(&mut ui, &shell, |s| !s.editor_state.language_picker_open());
    ui.read(|cx| {
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.language_id, "plaintext");
        assert_eq!(modal.content, "{\"alpha\":true}");
        assert!(!modal.is_dirty());
    });
}

#[::core::prelude::v1::test]
fn language_line_comment_shortcut_toggles_and_undoes_as_one_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.rs");
    let original = "猫🐾\r\n河\r\n猫🐾\r\n河\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.read(|cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    let command = if cfg!(target_os = "macos") {
        "cmd-a cmd-/"
    } else {
        "ctrl-a ctrl-/"
    };
    ui.simulate_keystrokes(command);
    let expected = "// 猫🐾\r\n// 河\r\n// 猫🐾\r\n// 河\r\n";
    assert_eq!(text(&mut ui), expected);
    ui.simulate_keystrokes(command);
    assert_eq!(text(&mut ui), original);
    let undo = if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    };
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), expected);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
}

#[::core::prelude::v1::test]
fn block_comment_shortcut_preserves_inner_selection_and_crlf_on_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.rs");
    let original = "猫🐾\r\n河\r\n猫🐾\r\n河\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.read(|cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    let select = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    let undo = if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    };
    let block = if cfg!(target_os = "linux") {
        "ctrl-shift-a"
    } else {
        "alt-shift-a"
    };
    let expected = format!("/* {original} */");
    ui.simulate_keystrokes(select);
    ui.simulate_keystrokes(block);
    assert_eq!(text(&mut ui), expected);
    ui.simulate_keystrokes(block);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), expected);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(select);
    ui.simulate_keystrokes("left");
    ui.simulate_keystrokes(block);
    ui.simulate_input("x");
    assert_eq!(text(&mut ui), format!("/* x */{original}"));
    ui.simulate_keystrokes(undo);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(select);
    ui.simulate_keystrokes(block);
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    let saved = std::fs::read_to_string(path).unwrap();
    assert_eq!(saved, expected);
    if let Some(out) = std::env::var_os("NETCATTY_FILES_CAPTURE") {
        std::fs::write(
            std::path::PathBuf::from(out).join("g-editor-block-saved.txt"),
            saved,
        )
        .unwrap();
    }
}

#[::core::prelude::v1::test]
fn occurrence_shortcuts_edit_all_matching_cursors_then_undo_and_save() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.rs");
    let original = "猫🐾\r\n河\r\n猫🐾\r\n河\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.read(|cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    let (start, next, all, undo) = if cfg!(target_os = "macos") {
        ("cmd-a left", "cmd-d", "cmd-shift-l", "cmd-z")
    } else {
        ("ctrl-a left", "ctrl-d", "ctrl-shift-l", "ctrl-z")
    };
    let expected = "\r\n河\r\n\r\n河\r\n";
    ui.simulate_keystrokes(start);
    ui.simulate_keystrokes(next);
    ui.simulate_keystrokes(next);
    ui.simulate_keystrokes("backspace");
    assert_eq!(text(&mut ui), expected);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(start);
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes("backspace");
    assert_eq!(text(&mut ui), expected);
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    let saved = std::fs::read_to_string(path).unwrap();
    assert_eq!(saved, expected);
    if let Some(out) = std::env::var_os("NETCATTY_FILES_CAPTURE") {
        std::fs::write(
            std::path::PathBuf::from(out).join("g-editor-occurrences-saved.txt"),
            saved,
        )
        .unwrap();
    }
}

#[::core::prelude::v1::test]
fn multiple_comment_ranges_share_rows_preserve_undo_and_save_with_crlf() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.rs");
    let original = "猫🐾 猫🐾\r\n河\r\n  猫🐾\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.read(|cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    let (start, line, undo, redo, save) = if cfg!(target_os = "macos") {
        (
            "cmd-a left cmd-shift-l",
            "cmd-/",
            "cmd-z",
            "cmd-shift-z",
            "cmd-s",
        )
    } else {
        (
            "ctrl-a left ctrl-shift-l",
            "ctrl-/",
            "ctrl-z",
            "ctrl-y",
            "ctrl-s",
        )
    };
    let block = if cfg!(target_os = "linux") {
        "ctrl-shift-a"
    } else {
        "alt-shift-a"
    };
    ui.simulate_keystrokes(start);
    for (key, label, expected) in [
        (line, "line", "// 猫🐾 猫🐾\r\n河\r\n  // 猫🐾\r\n"),
        (
            block,
            "block",
            "/* 猫🐾 */ /* 猫🐾 */\r\n河\r\n  /* 猫🐾 */\r\n",
        ),
    ] {
        ui.simulate_keystrokes(key);
        assert_eq!(text(&mut ui), expected, "first {label} toggle");
        ui.simulate_keystrokes(save);
        until(&mut ui, &shell, |s| {
            s.editor_state
                .modal
                .as_ref()
                .is_some_and(|m| !m.is_dirty() && !m.is_saving())
        });
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(saved, expected);
        if let Some(out) = std::env::var_os("NETCATTY_FILES_CAPTURE") {
            std::fs::write(
                std::path::PathBuf::from(out).join(format!("g-editor-many-{label}-saved.txt")),
                saved,
            )
            .unwrap();
        }
        ui.simulate_keystrokes(key);
        assert_eq!(text(&mut ui), original, "second {label} toggle");
        ui.simulate_keystrokes(undo);
        assert_eq!(text(&mut ui), expected);
        ui.simulate_keystrokes(undo);
        assert_eq!(text(&mut ui), original);
        ui.simulate_keystrokes(redo);
        assert_eq!(text(&mut ui), expected);
        ui.simulate_keystrokes(undo);
        assert_eq!(text(&mut ui), original);
    }
    ui.simulate_keystrokes("backspace");
    assert_eq!(
        text(&mut ui),
        " \r\n河\r\n  \r\n",
        "all three selection anchors must survive undo"
    );
}

#[::core::prelude::v1::test]
fn comment_vertical_cursors_and_repeated_occurrences_on_one_line() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.rs");
    let original = "猫🐾 猫🐾\r\n河\r\n  猫🐾\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.read(|cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    let (start, down, next, line, undo) = if cfg!(target_os = "macos") {
        ("cmd-a left", "cmd-alt-down", "cmd-d", "cmd-/", "cmd-z")
    } else if cfg!(target_os = "linux") {
        ("ctrl-a left", "alt-shift-down", "ctrl-d", "ctrl-/", "ctrl-z")
    } else {
        ("ctrl-a left", "ctrl-alt-down", "ctrl-d", "ctrl-/", "ctrl-z")
    };
    ui.simulate_keystrokes(start);
    ui.simulate_keystrokes(down);
    ui.simulate_keystrokes(down);
    ui.simulate_keystrokes(line);
    assert_eq!(text(&mut ui), "// 猫🐾 猫🐾\r\n// 河\r\n  // 猫🐾\r\n");
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(start);
    let target = ui.update(|w, cx| {
        w.render_frame(cx);
        let id = shell
            .read(cx)
            .editor_state
            .modal
            .as_ref()
            .unwrap()
            .instance_id;
        crate::chrome::editor::cursor_point(
            &format!("modal-{id}"),
            original.find('河').unwrap(),
            cx,
        )
    });
    ui.simulate_click(target, Modifiers::alt());
    ui.simulate_keystrokes(line);
    assert_eq!(text(&mut ui), "// 猫🐾 猫🐾\r\n// 河\r\n  猫🐾\r\n");
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(start);
    ui.simulate_keystrokes(next);
    ui.simulate_keystrokes(next);
    ui.simulate_keystrokes(line);
    assert_eq!(text(&mut ui), "// 猫🐾 猫🐾\r\n河\r\n  猫🐾\r\n");
    ui.simulate_keystrokes(undo);
    ui.simulate_keystrokes("backspace");
    assert_eq!(text(&mut ui), " \r\n河\r\n  猫🐾\r\n");
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(start);
    for _ in 0..3 {
        ui.simulate_keystrokes(next);
    }
    ui.simulate_keystrokes(line);
    assert_eq!(text(&mut ui), "// 猫🐾 猫🐾\r\n河\r\n  // 猫🐾\r\n");
}

#[::core::prelude::v1::test]
fn editor_close_follows_live_scheme_secondary_chords_and_disabled() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    let publish = |ui: &mut VisualTestContext, scheme: &str| {
        let mut settings = netcatty_domain::models::AppSettings::default();
        settings.extras.insert("hotkeyScheme".into(), scheme.into());
        settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
            "close-tab":{"mac":"Disabled","pc":"Ctrl + F8","extra":[{"pc":"Alt + F9","mac":"⌘ + F10"}]}
        })).unwrap();
        ui.update(|w,cx| {
            crate::chrome::settings::font_zoom::publish(Some(&settings),cx);
            w.render_frame(cx);
        });
    };
    for (scheme, key) in [("pc", "ctrl-f8"), ("pc","alt-f9"), ("mac","cmd-f10")] {
        publish(&mut ui, "disabled");
        ui.update(|w,cx| {
            shell.update(cx, |s,_| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                s.editor_state.open_modal("remote","owner","host","lab","a.txt","/a.txt","old",None).unwrap();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.simulate_keystrokes("cmd-w ctrl-w ctrl-f8 alt-f9 cmd-f10");
        ui.run_until_parked();
        assert!(ui.read(|cx| shell.read(cx).editor_state.modal.is_some()));
        publish(&mut ui,scheme);
        ui.simulate_keystrokes("ctrl-w cmd-w");
        ui.run_until_parked();
        assert!(ui.read(|cx| shell.read(cx).editor_state.modal.is_some()));
        ui.simulate_keystrokes(key);
        until(&mut ui, &shell, |s| s.editor_state.modal.is_none());
    }
}

#[::core::prelude::v1::test]
fn editor_modal_transfer_ignores_pending_save_and_keeps_the_latest_snapshot() {
    use crate::chrome::editor::EditorViewState;
    for detach in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        let transfer = || if detach { EditorAction::PopOutModal } else { EditorAction::PromoteModalToTab };
        let ticket = ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            let state = &mut s.editor_state;
            // An unrelated detached document can exist before its window is mounted.
            state.open_modal("remote", "owner", "host", "lab", "a.txt", "/a.txt", "a", None).unwrap();
            state.pop_out_modal().unwrap().unwrap();
            state.open_modal("remote", "owner", "host", "lab", "b.txt", "/b.txt", "old", None).unwrap();
            state.modal.as_mut().unwrap().content = "saved".into();
            let ticket = state.begin_save_modal().unwrap();
            state.drain_save_tickets();
            s.handle_editor_action(transfer(), cx);
            ticket
        }));
        ui.run_until_parked();
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            assert!(s.editor_window.is_none(), "ignored action opened the other document");
            let state = &mut s.editor_state;
            assert_eq!(state.tabs.len(), 1);
            assert!(state.modal.as_ref().unwrap().is_saving());
            state.complete_modal_save_success(ticket.generation);
            let modal = state.modal.as_mut().unwrap();
            modal.content = "saved draft".into();
            modal.word_wrap = true;
            modal.language_id = "ini".into();
            modal.view_state = Some(EditorViewState {
                cursor_col: 6, selection_start: 1, selection_end: 5, ..Default::default()
            });
            s.handle_editor_action(transfer(), cx);
            let state = &s.editor_state;
            assert!(state.modal.is_none());
            let tab = if detach { state.active_detached_tab() } else { state.active_tab() }.unwrap();
            assert_eq!(tab.content, "saved draft");
            assert_eq!(tab.saved_content, "saved");
            assert!(tab.is_dirty() && tab.word_wrap);
            assert_eq!(tab.language_id, "ini");
            let view = tab.view_state.as_ref().unwrap();
            assert_eq!((view.cursor_col, view.selection_start, view.selection_end), (6, 1, 5));
        }));
        if detach {
            until(&mut ui, &shell, |s| s.editor_window.is_some());
        }
    }
}

#[::core::prelude::v1::test]
fn editor_modal_transfer_returns_to_an_existing_window_without_selecting_a_phantom_tab() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(SFTP_TAB_ID.into());
        for name in ["a.txt", "b.txt", "a.txt"] {
            s.editor_state.open_modal("remote", "owner", "host", "lab", name,
                format!("/{name}"), "old", None).unwrap();
            if s.editor_state.tabs.len() < 2 {
                s.editor_state.pop_out_modal().unwrap().unwrap();
            }
        }
        s.handle_editor_action(EditorAction::PromoteModalToTab, cx);
        assert_eq!(s.active_tab_id, SFTP_TAB_ID);
        assert!(s.editor_state.modal.is_none());
        assert_eq!(s.editor_state.tabs.len(), 2);
        assert_eq!(s.editor_state.active_detached_tab().unwrap().title, "a.txt");
    }));
    until(&mut ui, &shell, |s| s.editor_window.is_some());
}

#[::core::prelude::v1::test]
fn editor_document_preferences_keep_two_toolbars_independent() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    let default_wrap = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let initial = s.settings_runtime.as_ref().unwrap().settings().editor_word_wrap;
        s.set_active_tab_id(SFTP_TAB_ID.into());
        s.editor_state.open_modal("s", "owner", "host", "lab", "a.txt", "/a.txt", "one", None).unwrap();
        s.handle_editor_action(EditorAction::PopOutModal, cx);
        s.editor_state.open_modal("s", "owner", "host", "lab", "b.txt", "/b.txt", "two", None).unwrap();
        initial
    }));
    until(&mut ui, &shell, |s| s.editor_window.is_some());
    let mut detached = VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
    click(&mut detached, "editor-btn-wrap");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.settings_runtime.as_ref().unwrap().settings().editor_word_wrap, default_wrap);
        assert_eq!(s.editor_state.active_detached_tab().unwrap().word_wrap, !default_wrap);
        assert_eq!(s.editor_state.modal.as_ref().unwrap().word_wrap, default_wrap);
    });
    click(&mut detached, "editor-btn-language");
    detached.update(|w, cx| w.render_frame(cx));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(detached.debug_bounds("editor-language-layer").is_some());
    assert!(ui.debug_bounds("editor-language-layer").is_none());
    detached.simulate_input("rust");
    detached.run_until_parked();
    detached.simulate_keystrokes("enter");
    until(&mut detached, &shell, |s| s.editor_state.active_detached_tab().unwrap().language_id == "rust");
    ui.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
    click(&mut ui, "editor-btn-wrap");
    click(&mut ui, "editor-btn-language");
    ui.update(|w, cx| w.render_frame(cx));
    detached.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("editor-language-layer").is_some());
    assert!(detached.debug_bounds("editor-language-layer").is_none());
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.settings_runtime.as_ref().unwrap().settings().editor_word_wrap, !default_wrap);
        assert_eq!(s.editor_state.modal.as_ref().unwrap().language_id, "plaintext");
        assert_eq!(s.editor_state.active_detached_tab().unwrap().language_id, "rust");
    });
}
