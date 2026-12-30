use super::*;
use crate::shell::ui_test_support::{click, scroll_click, window};
use gpui_kit::test::TestWindowExt;
use std::time::{Duration, Instant};

fn paste(ui: &mut VisualTestContext, value: &str) {
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned())));
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    });
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn multiline_local_startup_survives_save_edit_copy_and_runs_in_a_real_pty() {
    let profile = tempfile::tempdir().unwrap();
    let work = profile.path().join("shell cwd");
    std::fs::create_dir(&work).unwrap();
    let (app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.open_new_local_shell_aside(w, cx);
            s.local_label_input
                .update(cx, |i, cx| i.set_value("Multiline", w, cx));
            s.local_shell_input
                .update(cx, |i, cx| i.set_value("/bin/sh", w, cx));
            s.local_start_dir_input
                .update(cx, |i, cx| i.set_value(work.to_str().unwrap(), w, cx));
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "local-shell-startup-label");
    ui.simulate_input("  printf first > first-result");
    ui.simulate_keystrokes("enter");
    paste(&mut ui, "\tprintf second > second-result  \n");
    let command = "  printf first > first-result\n\tprintf second > second-result  \n";
    ui.read(|cx| {
        assert_eq!(
            shell
                .read(cx)
                .local_startup_cmd_input
                .read(cx)
                .value()
                .as_ref(),
            command
        )
    });
    click(&mut ui, "local-shell-save-connect-btn");
    let saved = ui.read(|cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        vault
            .payload()
            .hosts
            .iter()
            .find(|h| h.label == "Multiline")
            .unwrap()
            .clone()
    });
    assert_eq!(saved.startup_command.as_deref(), Some(command));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(25));
        ui.run_until_parked();
        if std::fs::read(work.join("first-result")).as_deref().ok() == Some(b"first".as_slice())
            && std::fs::read(work.join("second-result")).as_deref().ok()
                == Some(b"second".as_slice())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "both startup command lines must execute"
        );
        std::thread::sleep(Duration::from_millis(15));
    }

    // Keep an unsaved duplicate on the Vault surface while independently editing
    // the saved host in its live terminal. Each textarea owns its text and selection.
    let tab = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.duplicate_host_by_id(&saved.id, w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "local-shell-startup-command");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    paste(&mut ui, "copy line one\ncopy line two");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(tab.clone(), w, cx);
            s.open_edit_host_aside(&saved.id, w, cx);
            assert_eq!(s.local_startup_cmd_input.read(cx).value().as_ref(), command);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "local-shell-startup-command");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    paste(&mut ui, "  \n\t ");
    click(&mut ui, "local-shell-save-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            assert!(vault
                .find_domain_host(&saved.id)
                .unwrap()
                .startup_command
                .is_none());
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            assert_eq!(
                s.local_startup_cmd_input.read(cx).value().as_ref(),
                "copy line one\ncopy line two"
            );
        })
    });
    app.quit();
}
