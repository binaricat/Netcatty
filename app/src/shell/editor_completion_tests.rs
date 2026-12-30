use super::super::ui_test_support::{click, window};
use super::tests::until;
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn word_completion_invokes_navigates_cancels_undoes_and_saves() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("completion.txt");
    let original = "server_name server_port server_name 324 变量名\r\nser";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    let text = |ui: &mut VisualTestContext| {
        frame(ui);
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
    let (end, undo) = if cfg!(target_os = "macos") {
        ("cmd-a right", "cmd-z")
    } else {
        ("ctrl-a right", "ctrl-z")
    };
    ui.simulate_keystrokes(end);
    ui.simulate_keystrokes("ctrl-space");
    frame(&mut ui);
    ui.simulate_keystrokes("escape");
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes("ctrl-space");
    frame(&mut ui);
    ui.simulate_keystrokes("down");
    frame(&mut ui);
    ui.simulate_keystrokes("enter");
    let expected = format!("{original}ver_port");
    assert_eq!(text(&mut ui), expected);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(end);
    ui.simulate_input("v");
    frame(&mut ui);
    ui.simulate_keystrokes("tab");
    let expected = format!("{original}ver_name");
    assert_eq!(text(&mut ui), expected);
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
}

#[::core::prelude::v1::test]
fn spreading_crlf_clipboard_strips_separator_from_each_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("words.txt");
    let original = "name=1\r\nname=2\r\n";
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
    let (select, paste, undo) = if cfg!(target_os = "macos") {
        ("cmd-a left cmd-d cmd-d", "cmd-v", "cmd-z")
    } else {
        ("ctrl-a left ctrl-d ctrl-d", "ctrl-v", "ctrl-z")
    };
    ui.simulate_keystrokes(select);
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("甲\r\n乙".to_owned())));
    ui.simulate_keystrokes(paste);
    assert_eq!(text(&mut ui), "甲=1\r\n乙=2\r\n");
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(select);
    ui.simulate_keystrokes(paste);
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), "甲=1\r\n乙=2\r\n");
}

#[::core::prelude::v1::test]
fn multi_cursor_completion_preserves_different_prefix_undo_and_crlf() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("multi.txt");
    let original = "ser\r\nser\r\nalt\r\nserver_name server_port";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    let text = |ui: &mut VisualTestContext| {
        frame(ui);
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
    let (begin, down, undo) = if cfg!(target_os = "macos") {
        ("cmd-a left right right right", "cmd-alt-down", "cmd-z")
    } else if cfg!(target_os = "linux") {
        ("ctrl-a left right right right", "alt-shift-down", "ctrl-z")
    } else {
        ("ctrl-a left right right right", "ctrl-alt-down", "ctrl-z")
    };
    ui.simulate_keystrokes(begin);
    ui.simulate_keystrokes(down);
    ui.simulate_keystrokes(down);
    ui.simulate_keystrokes("ctrl-space");
    frame(&mut ui);
    ui.simulate_keystrokes("down");
    frame(&mut ui);
    ui.simulate_keystrokes("tab");
    assert_eq!(
        text(&mut ui),
        "server_port\r\nserver_port\r\naltserver_port\r\nserver_name server_port"
    );
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes("ctrl-space");
    frame(&mut ui);
    ui.simulate_keystrokes("enter");
    let expected = "server_name\r\nserver_name\r\naltserver_name\r\nserver_name server_port";
    assert_eq!(text(&mut ui), expected);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes("ctrl-space");
    frame(&mut ui);
    click(&mut ui, "multi-completion-1");
    assert_eq!(
        text(&mut ui),
        "server_port\r\nserver_port\r\naltserver_port\r\nserver_name server_port"
    );
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_input("v");
    assert_eq!(
        text(&mut ui),
        "serv\r\nserv\r\naltv\r\nserver_name server_port"
    );
    ui.simulate_keystrokes("ctrl-space");
    frame(&mut ui);
    ui.simulate_keystrokes("up");
    frame(&mut ui);
    ui.simulate_keystrokes("enter");
    let expected = "server_port\r\nserver_port\r\naltvserver_port\r\nserver_name server_port";
    assert_eq!(text(&mut ui), expected);
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
}

#[::core::prelude::v1::test]
fn document_language_tools_navigate_rename_format_and_preserve_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let original = "const 地址 = 'host';\r\nconsole.log(地址);\r\n地址.spli";
    let path = dir.path().join("document.js");
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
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
    let (end, undo, all) = if cfg!(target_os = "macos") {
        ("cmd-a right", "cmd-z", "cmd-a")
    } else {
        ("ctrl-a right", "ctrl-z", "ctrl-a")
    };
    ui.simulate_keystrokes(end);
    ui.simulate_keystrokes("ctrl-space");
    ui.run_until_parked();
    ui.simulate_keystrokes("enter");
    assert_eq!(text(&mut ui), format!("{original}t"));
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes("left left left left left f12");
    ui.run_until_parked();
    // A single replacement isolates navigation from subsequent typing transactions.
    ui.simulate_input("名");
    assert_eq!(text(&mut ui), original.replacen("地址", "名", 1));
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(end);
    ui.simulate_keystrokes("left left left left left f2");
    ui.run_until_parked();
    ui.simulate_input("hostName");
    assert_eq!(text(&mut ui), original.replace("地址", "hostName"));
    ui.simulate_keystrokes(all);
    ui.simulate_input("const x=1;\r\nif(x){log(x);}");
    ui.run_until_parked();
    ui.simulate_keystrokes("alt-shift-f");
    let expected = "const x = 1;\r\nif (x) {\r\n  log(x);\r\n}";
    assert_eq!(text(&mut ui), expected);
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
}

#[::core::prelude::v1::test]
fn json_validation_and_format_follow_modal_language() {
    check_json_editor("draft.json");
}

#[::core::prelude::v1::test]
fn json5_uses_the_electron_json_language_alias() {
    check_json_editor("draft.json5");
}

fn check_json_editor(name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, "{\"中文\":}").unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let errors = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(300));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            let id = shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id;
            crate::chrome::editor::document_errors(&format!("modal-{id}"), cx)
        })
    };
    assert_eq!(errors(&mut ui), 1);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("{\"z\":1,\"z\":2}");
    assert_eq!(errors(&mut ui), 0);
    ui.simulate_keystrokes("alt-shift-f");
    ui.run_until_parked();
    let expected = "{\n  \"z\": 1,\n  \"z\": 2\n}";
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).editor_state.modal.as_ref().unwrap().content,
            expected
        )
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("{bad}");
    assert_eq!(errors(&mut ui), 1);
    click(&mut ui, "editor-btn-language");
    ui.simulate_input("rust");
    ui.run_until_parked();
    ui.simulate_keystrokes("enter");
    until(&mut ui, &shell, |s| !s.editor_state.language_picker_open());
    assert_eq!(errors(&mut ui), 0);
}

#[::core::prelude::v1::test]
fn large_file_folds_follow_the_latest_document_after_rapid_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.js");
    let original = format!(
        "function first() {{\n  return 1;\n}}\n/*{}*/\n",
        "中".repeat(92000)
    );
    std::fs::write(&path, &original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let ranges = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(400));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            let id = shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id;
            crate::chrome::editor::document_folds(&format!("modal-{id}"), cx)
        })
    };
    assert_eq!(ranges(&mut ui), [(0, 2)]);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a left"
    } else {
        "ctrl-a left"
    });
    ui.simulate_input("// 注释");
    ui.simulate_keystrokes("enter enter");
    assert_eq!(ranges(&mut ui), [(2, 4)]);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("0");
    assert!(ranges(&mut ui).is_empty());
}

#[::core::prelude::v1::test]
fn vue_and_svelte_jump_into_typed_script_without_editing_markup() {
    for name in ["panel.vue", "panel.svelte"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        let source = "<p>名</p>\n<script lang=\"ts\">const 名: string = 'x'; 名</script>";
        std::fs::write(&path, source).unwrap();
        let (_app, shell, mut ui) = window(dir.path());
        click(&mut ui, "root-tab-sftp");
        super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
        click(&mut ui, "editor-code-surface");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a right"
        } else {
            "ctrl-a right"
        });
        ui.simulate_keystrokes("left left left left left left left left left left f12");
        ui.run_until_parked();
        ui.simulate_input("新");
        ui.run_until_parked();
        ui.read(|cx| {
            assert_eq!(
                shell.read(cx).editor_state.modal.as_ref().unwrap().content,
                source.replace("const 名", "const 新"),
                "{name}"
            );
        });
    }
}

#[::core::prelude::v1::test]
fn editor_clipboard_eol_follows_document_and_preserves_multi_cursor_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("cross-platform.txt");
    let original = "name=1\r\nname=2\r\n";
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
    let (all, multi, paste, undo) = if cfg!(target_os = "macos") {
        ("cmd-a", "cmd-a left cmd-d cmd-d", "cmd-v", "cmd-z")
    } else {
        ("ctrl-a", "ctrl-a left ctrl-d ctrl-d", "ctrl-v", "ctrl-z")
    };
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("甲\n乙\n丙".to_owned())));
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes(paste);
    assert_eq!(text(&mut ui), "甲\r\n乙\r\n丙");
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(multi);
    ui.simulate_keystrokes(paste);
    assert_eq!(text(&mut ui), "甲\r\n乙\r\n丙=1\r\n甲\r\n乙\r\n丙=2\r\n");
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
}
