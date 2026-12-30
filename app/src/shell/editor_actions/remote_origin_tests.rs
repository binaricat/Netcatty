use super::*;
use netcatty_transport::sftp::{ActiveFileProtocol, LocalFsSession};

fn connect(shell: &NetcattyShell, endpoint: &str) {
    shell.sftp_controller.register_ssh_filesystem(
        "test-key",
        endpoint.to_owned(),
        Arc::new(LocalFsSession::new(None)),
        ActiveFileProtocol::Scp,
    );
}

#[::core::prelude::v1::test]
fn editor_reconnect_checks_the_opened_endpoint_after_promotion_and_before_saving() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("test.txt");
    std::fs::write(&file, b"source").unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            connect(s, "first@example.invalid:22");
            let owner = s.sftp_state.left.active_tab_mut().unwrap();
            owner.fs_key = "test-key".into();
            owner.host_id = Some("host".into());
            let owner_tab_id = owner.id.clone();
            s.open_builtin_editor(
                OpenEditorRequest {
                    title: "test.txt".into(),
                    path: file.to_str().unwrap().into(),
                    host_label: "lab".into(),
                    fs_key: "test-key".into(),
                    owner_tab_id,
                    host_id: "host".into(),
                    size: 6,
                    encoding: "UTF-8".into(),
                },
                cx,
            );
        })
    });
    tests::until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| m.content == "source")
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            connect(s, "second@example.invalid:22");
            s.editor_state.modal.as_mut().unwrap().content = "draft".into();
            s.handle_editor_action(EditorAction::SaveModal, cx);
        })
    });
    tests::until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_saving())
    });
    assert_eq!(std::fs::read(&file).unwrap(), b"source");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let modal = s.editor_state.modal.as_ref().unwrap();
            assert!(modal.is_dirty() && modal.save_error.is_some());
            s.handle_editor_action(EditorAction::PromoteModalToTab, cx);
            s.handle_editor_action(EditorAction::SaveActive, cx);
        })
    });
    tests::until(&mut ui, &shell, |s| {
        s.editor_state.active_tab().is_some_and(|t| !t.is_saving())
    });
    assert_eq!(std::fs::read(&file).unwrap(), b"source");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.editor_state.active_tab().unwrap();
            assert!(tab.is_dirty() && tab.save_error.is_some());
            connect(s, "first@example.invalid:22");
            s.handle_editor_action(EditorAction::SaveActive, cx);
        })
    });
    tests::until(&mut ui, &shell, |s| {
        s.editor_state.active_tab().is_some_and(|t| !t.is_dirty())
    });
    assert_eq!(std::fs::read(&file).unwrap(), b"draft");

    // Clean reload must not fetch content from a replacement endpoint either.
    std::fs::write(&file, b"other endpoint").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            connect(s, "first@example.invalid:2222");
            s.handle_editor_action(EditorAction::ReloadActive, cx);
        })
    });
    tests::until(&mut ui, &shell, |s| {
        s.editor_state.active_tab().is_some_and(|t| !t.loading)
    });
    ui.read(|cx| {
        let tab = shell.read(cx).editor_state.active_tab().unwrap();
        assert_eq!(tab.content, "draft");
        assert!(tab.save_error.is_some());
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            connect(s, "first@example.invalid:22");
            s.handle_editor_action(EditorAction::ReloadActive, cx);
        })
    });
    tests::until(&mut ui, &shell, |s| {
        s.editor_state
            .active_tab()
            .is_some_and(|t| !t.loading && t.content == "other endpoint")
    });
}
