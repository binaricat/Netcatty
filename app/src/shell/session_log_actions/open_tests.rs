use super::*;
use crate::chrome::overlays::ToastHub;
use crate::shell::ui_test_support::{wait, window};

#[::core::prelude::v1::test]
fn unavailable_log_uses_a_translated_error_without_backend_text() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let before = ToastHub::global().snapshot().last().map(|t| t.id.clone());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.appearance
                .update(cx, |store, cx| store.set_ui_language("zh-CN", cx));
            s.start_local_tab(None, cx);
            let id = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            s.session_log_action(&id, SessionLogAction::Open, w, cx);
        })
    });
    wait(&mut ui, "missing log error", |_| {
        ToastHub::global()
            .snapshot()
            .last()
            .is_some_and(|t| Some(t.id.clone()) != before)
    });
    assert_eq!(
        ToastHub::global().snapshot().last().unwrap().message,
        "无法打开会话日志。"
    );
    app.quit();
}

// The disposable receiver writes the opened path and content to "received"
// next to the log. No system default handler or user documents are needed.
#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_LOG_PROBE_APP pointing at a disposable document receiver"]
fn session_log_opens_in_selected_macos_application_and_keeps_choice_on_failure() {
    use std::fs;
    let viewer = PathBuf::from(std::env::var_os("NETCATTY_LOG_PROBE_APP").unwrap());
    let dir = viewer.parent().unwrap();
    let root = tempfile::tempdir_in(dir).unwrap();
    let received = root.path().join("received");
    let target = root.path().join("日志 测试.txt");
    let (app, shell, mut ui) = window(root.path());
    let (id, terminal, recording) = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let sessions = &s.workspace_controller;
            let id = sessions.focused_session_id(&s.active_tab_id, cx).unwrap();
            let terminal = sessions.sessions.get_session(&id).unwrap();
            let (_, recording) = sessions.sessions.session_log_attempt(&id).unwrap();
            (id, terminal, recording)
        })
    });
    wait(&mut ui, "connected", |ui| {
        ui.read(|cx| {
            terminal.read(cx).display_status() == netcatty_terminal::SessionStatus::Connected
        })
    });
    let invoke = |ui: &mut VisualTestContext, action| {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.session_log_action(&id, action, w, cx)))
    };
    invoke(&mut ui, SessionLogAction::Toggle);
    app.simulate_new_path_selection(|_| Some(target.clone()));
    wait(&mut ui, "logging", |_| recording.status().manual_active);
    let choose = |ui: &mut VisualTestContext| {
        invoke(ui, SessionLogAction::ChooseApplication);
        wait(ui, "application picker", |_| app.did_prompt_for_paths());
    };
    choose(&mut ui);
    ui.read(|cx| {
        terminal
            .read(cx)
            .sink
            .send_bytes(bytes::Bytes::from_static(b"printf 'AFTER_%s\\n' PICKER\r"))
    });
    wait(&mut ui, "post-picker output", |ui| {
        ui.read(|cx| {
            terminal
                .read(cx)
                .screen_snapshot_text(100)
                .contains("AFTER_PICKER")
        })
    });
    app.simulate_path_prompt_response(|_| Some(vec![viewer.clone()]));
    let preferred = || {
        SettingsRuntime::open_in_dir(root.path().into())
            .unwrap()
            .log_application()
            .map(|v| v.path)
    };
    let check = |ui: &mut VisualTestContext| {
        wait(ui, "application received the current log", |_| {
            fs::read_to_string(&received).is_ok_and(|s| s.contains("AFTER_PICKER"))
        });
        let contents = fs::read_to_string(&received).unwrap();
        assert_eq!(
            Path::new(contents.lines().next().unwrap())
                .canonicalize()
                .unwrap(),
            target.canonicalize().unwrap()
        );
        fs::remove_file(&received).unwrap();
    };
    check(&mut ui);
    wait(&mut ui, "saved viewer", |_| {
        preferred().as_ref() == Some(&viewer)
    });
    choose(&mut ui);
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert_eq!(preferred().as_ref(), Some(&viewer));
    choose(&mut ui);
    app.simulate_path_prompt_response(|_| Some(vec![root.path().join("Missing Viewer.app")]));
    wait(&mut ui, "localized launch failure", |ui| {
        let messages = ui.read(crate::chrome::i18n::Messages::current);
        ToastHub::global()
            .snapshot()
            .last()
            .is_some_and(|t| t.message == messages.text("terminal.toolbar.openSessionLogFailed"))
    });
    assert_eq!(preferred().as_ref(), Some(&viewer));
    invoke(&mut ui, SessionLogAction::Open);
    check(&mut ui);
    invoke(&mut ui, SessionLogAction::Toggle);
    wait(&mut ui, "stop recording", |_| {
        !recording.status().manual_active
    });
    app.quit();
}
