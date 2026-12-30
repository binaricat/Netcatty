use super::terminal_emulation_tests::{activate, wait};
use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn workspace_append_shortcut_preserves_pty_input_and_focus_sidebar_target() {
    let root = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings
        .update_settings(|s| {
            s.extras.insert("hotkeyScheme".into(), "pc".into());
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"capture", "label":"Keyboard capture", "protocol":"local", "hostname":"localhost",
        "localShell":"/bin/sh", "localShellArgs":["-c","stty raw -echo && exec cat > receipt-$$"],
        "localStartDir":root.path()
    })).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let session = activate(&mut ui, &shell, "vault-host-card-capture");
    let receipt = || {
        std::fs::read_dir(root.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("receipt-")
            })
    };
    wait(&mut ui, "the standalone PTY enters raw mode", |_| {
        receipt().is_some()
    });
    let receipt = receipt().unwrap();
    let sid = ui.update(|_, cx| session.read(cx).session_id.clone());
    let workspace = ui.update(|_, cx| {
        let s = shell.read(cx);
        s.workspace_controller
            .get_workspace(&s.active_tab_id)
            .unwrap()
    });
    let focus_terminal = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            workspace.update(cx, |ws, cx| ws.set_focused(sid.clone(), cx));
            let focus = workspace.read(cx).panes[&sid].read(cx).focus_handle.clone();
            focus.focus(w, cx);
            w.render_frame(cx);
        });
    };
    focus_terminal(&mut ui);
    ui.simulate_keystrokes("ctrl-n");
    wait(&mut ui, "Ctrl+N reaches the standalone PTY", |_| {
        std::fs::read(&receipt).unwrap() == [0x0e]
    });
    assert!(ui.debug_bounds("workspace-add-picker").is_none());

    // Ctrl+Shift+N opens the add-session picker directly on a standalone terminal tab;
    // cancelling keeps it a standalone session without promoting it to a workspace.
    let open_and_close = |ui: &mut VisualTestContext, chord: &str| {
        focus_terminal(ui);
        ui.simulate_keystrokes(chord);
        wait(ui, "append picker visible", |ui| {
            ui.debug_bounds("workspace-add-picker").is_some()
        });
        click(ui, "workspace-add-cancel");
        wait(ui, "append picker closed", |ui| {
            ui.debug_bounds("workspace-add-picker").is_none()
        });
    };
    open_and_close(&mut ui, "ctrl-shift-n");
    assert!(ui.update(|_, cx| !shell.read(cx).is_workspace_add_target(&shell.read(cx).active_tab_id, cx)));

    ui.update(|_, cx| shell.update(cx, |s, cx| s.on_split_action(true, cx)));
    open_and_close(&mut ui, "ctrl-shift-n");

    let refresh = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| shell.update(cx, |s, cx| s.sync_settings_from_disk(cx)));
    };
    settings
        .update_settings(|s| {
            s.custom_key_bindings.insert(
                "sftp-new-folder".into(),
                serde_json::from_value(serde_json::json!({"pc":"Ctrl + Shift + N"})).unwrap(),
            );
        })
        .unwrap();
    refresh(&mut ui);
    open_and_close(&mut ui, "ctrl-shift-n");
    settings
        .update_settings(|s| {
            s.custom_key_bindings.insert(
                "open-settings".into(),
                serde_json::from_value(serde_json::json!({"extra":[{"pc":"Ctrl + Shift + N"}]})).unwrap(),
            );
        })
        .unwrap();
    refresh(&mut ui);
    ui.update(|_, cx| {
        let bindings = cx.global::<netcatty_terminal::input::font_zoom::Bindings>();
        assert_eq!(
            bindings.application_action(&Keystroke::parse("ctrl-shift-n").unwrap()),
            Some("open-settings")
        );
    });
    settings
        .update_settings(|s| {
            s.custom_key_bindings.remove("open-settings");
            s.custom_key_bindings.insert(
                "add-session-to-workspace".into(),
                serde_json::from_value(serde_json::json!({
                    "pc":"Ctrl + Y", "mac":"⌘ + N", "extra":[{"pc":"Ctrl + G"},{"pc":"Ctrl + Shift + I"}]
                }))
                .unwrap(),
            );
        })
        .unwrap();
    refresh(&mut ui);
    focus_terminal(&mut ui);
    ui.simulate_keystrokes("ctrl-n");
    wait(&mut ui, "replaced binding returns to the PTY", |_| {
        std::fs::read(&receipt).unwrap() == [0x0e, 0x0e]
    });
    open_and_close(&mut ui, "ctrl-y");
    open_and_close(&mut ui, "ctrl-g");
    open_and_close(&mut ui, "ctrl-shift-i");
    settings
        .update_settings(|s| {
            s.extras.insert("hotkeyScheme".into(), "mac".into());
        })
        .unwrap();
    refresh(&mut ui);
    open_and_close(&mut ui, "cmd-n");

    settings
        .update_settings(|s| {
            s.extras.insert("hotkeyScheme".into(), "disabled".into());
        })
        .unwrap();
    refresh(&mut ui);
    focus_terminal(&mut ui);
    ui.simulate_keystrokes("ctrl-y");
    wait(
        &mut ui,
        "disabling shortcuts returns the custom key to the PTY",
        |_| std::fs::read(&receipt).unwrap() == [0x0e, 0x0e, 0x19],
    );

    ui.update(|w, cx| {
        workspace.update(cx, |ws, cx| ws.toggle_view_mode(cx));
        w.render_frame(cx);
    });
    click(&mut ui, "workspace-focus-add-session");
    wait(&mut ui, "focus sidebar opens the picker", |ui| {
        ui.debug_bounds("workspace-add-picker").is_some()
    });
    click(&mut ui, "workspace-add-cancel");
    click(&mut ui, "workspace-show-split-panes");
    assert!(ui.debug_bounds("workspace-focus-add-session").is_none());
    assert_eq!(ui.update(|_, cx| workspace.read(cx).root.pane_count()), 2);
    assert_eq!(std::fs::read(receipt).unwrap(), [0x0e, 0x0e, 0x19]);
}

#[::core::prelude::v1::test]
fn new_workspace_and_quick_switch_use_the_effective_keys_and_input_scope() {
    let root = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings
        .update_settings(|s| {
            s.extras.insert("hotkeyScheme".into(), "pc".into());
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"keys", "label":"Shortcut PTY", "protocol":"local", "hostname":"localhost",
        "localShell":"/bin/sh", "localShellArgs":["-c",
            "printf 'EARLY-ROW\\n'; i=0; while [ $i -lt 80 ]; do echo next; i=$((i+1)); done; stty raw -echo && exec cat > bytes"],
        "localStartDir":root.path()
    })).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        let focus = shell.read(cx).focus_handle.clone();
        focus.focus(w, cx);
        w.render_frame(cx);
        assert_eq!(
            crate::chrome::settings::font_zoom::quick_switch_label(cx),
            Some("Ctrl+J")
        );
    });
    let switcher =
        |ui: &mut VisualTestContext| ui.update(|_, cx| shell.read(cx).quick_switcher_open);
    let picker = |ui: &mut VisualTestContext| ui.debug_bounds("workspace-add-picker").is_some();
    let create = |ui: &mut VisualTestContext, key: &str| {
        ui.simulate_keystrokes(key);
        wait(ui, "create picker", |ui| picker(ui));
        click(ui, "workspace-add-cancel");
        wait(ui, "dismiss create picker", |ui| !picker(ui));
    };
    create(&mut ui, "ctrl-shift-j");
    ui.simulate_keystrokes("ctrl-shift-j");
    wait(&mut ui, "workspace picker before Quick Switch", |u| {
        picker(u)
    });
    let lower = ui.update(|_, cx| {
        shell
            .read(cx)
            .workspace_add_dialog
            .as_ref()
            .unwrap()
            .picker
            .clone()
    });
    ui.simulate_input("retain");
    ui.simulate_keystrokes("ctrl-j");
    wait(&mut ui, "both pickers open", |u| picker(u) && switcher(u));
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "only the upper picker closed", |u| {
        picker(u) && !switcher(u)
    });
    assert!(ui.update(|w, cx| shell.read(cx).focus_handle.is_focused(w)));
    assert!(
        ui.update(|_, cx| shell.read(cx).workspace_add_dialog.as_ref().unwrap().picker == lower)
    );
    ui.simulate_keystrokes("ctrl-j");
    wait(
        &mut ui,
        "Quick Switch reopened over the same workspace picker",
        |u| switcher(u),
    );
    click(&mut ui, "qs-new-workspace");
    wait(
        &mut ui,
        "New Workspace replaced the picker under the button",
        |u| {
            !switcher(u)
                && u.update(|_, cx| {
                    shell
                        .read(cx)
                        .workspace_add_dialog
                        .as_ref()
                        .is_some_and(|d| d.picker != lower)
                })
        },
    );
    click(&mut ui, "workspace-add-cancel");
    wait(&mut ui, "fresh workspace picker dismissed", |u| !picker(u));
    let vault_search = ui.update(|w, cx| {
        let handle = shell.read(cx).vault_search_input.focus_handle(cx);
        handle.focus(w, cx);
        w.render_frame(cx);
        handle
    });
    ui.simulate_keystrokes("ctrl-j");
    wait(&mut ui, "quick switch", |u| switcher(u));
    ui.simulate_input("typing");
    ui.simulate_keystrokes("ctrl-shift-j");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(switcher(&mut ui) && !picker(&mut ui));
    ui.simulate_keystrokes("ctrl-j");
    wait(
        &mut ui,
        "Quick Switch toggles closed from its search field",
        |u| !switcher(u),
    );

    assert!(
        ui.update(|w, _| vault_search.is_focused(w)),
        "Quick Switch restores its prior editable focus"
    );
    let session = activate(&mut ui, &shell, "vault-host-card-keys");
    let receipt = root.path().join("bytes");
    wait(&mut ui, "running terminal", |u| {
        receipt.is_file()
            && u.update(|_, cx| {
                session
                    .read(cx)
                    .screen_snapshot_text(200)
                    .contains("EARLY-ROW")
            })
    });
    let focus_pane = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let s = shell.read(cx);
            let ws = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap();
            let focus = ws.read(cx).panes[&session.read(cx).session_id]
                .read(cx)
                .focus_handle
                .clone();
            focus.focus(w, cx);
            w.render_frame(cx);
        });
    };
    let refresh = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| shell.update(cx, |s, cx| s.sync_settings_from_disk(cx)));
    };
    focus_pane(&mut ui);
    ui.simulate_keystrokes("ctrl-shift-k");
    wait(
        &mut ui,
        "Ctrl+Shift+K clears actual terminal history",
        |u| {
            u.update(|_, cx| {
                !session
                    .read(cx)
                    .screen_snapshot_text(200)
                    .contains("EARLY-ROW")
            })
        },
    );
    assert!(!switcher(&mut ui));
    create(&mut ui, "ctrl-shift-j");
    ui.simulate_keystrokes("ctrl-k");
    wait(&mut ui, "command palette opens quick switch", |u| {
        switcher(u)
    });
    ui.simulate_keystrokes("ctrl-k");
    assert!(switcher(&mut ui));
    ui.simulate_keystrokes("ctrl-j");
    wait(&mut ui, "quick switch closes", |u| !switcher(u));

    settings
        .update_settings(|s| {
            for (id, binding) in [
                (
                    "quick-switch",
                    serde_json::json!({"pc":"Ctrl + Y","extra":[{"pc":"Ctrl + G"}]}),
                ),
                (
                    "new-workspace",
                    serde_json::json!({"pc":"Ctrl + Shift + G"}),
                ),
                (
                    "add-session-to-workspace",
                    serde_json::json!({"pc":"Ctrl + Shift + I"}),
                ),
            ] {
                s.custom_key_bindings
                    .insert(id.into(), serde_json::from_value(binding).unwrap());
            }
        })
        .unwrap();
    refresh(&mut ui);
    assert_eq!(
        ui.update(
            |_, cx| crate::chrome::settings::font_zoom::quick_switch_label(cx).map(str::to_owned)
        ),
        Some("Ctrl+Y".into())
    );
    focus_pane(&mut ui);
    ui.simulate_keystrokes("ctrl-j ctrl-shift-i");
    wait(&mut ui, "shifted append opens the picker on a standalone terminal", |u| {
        u.debug_bounds("workspace-add-picker").is_some()
    });
    click(&mut ui, "workspace-add-cancel");
    wait(&mut ui, "append picker closes", |u| {
        u.debug_bounds("workspace-add-picker").is_none()
    });
    focus_pane(&mut ui);
    ui.simulate_keystrokes("ctrl-i");
    wait(
        &mut ui,
        "plain Ctrl reaches the standalone PTY without a control byte from shifted append",
        |_| std::fs::read(&receipt).unwrap() == b"\n\t",
    );
    ui.simulate_keystrokes("ctrl-g");
    wait(&mut ui, "secondary quick switch chord", |u| switcher(u));
    ui.simulate_keystrokes("ctrl-y");
    wait(&mut ui, "primary quick switch chord closes search", |u| {
        !switcher(u)
    });
    focus_pane(&mut ui);
    create(&mut ui, "ctrl-shift-g");
    settings
        .update_settings(|s| {
            s.extras.insert("hotkeyScheme".into(), "mac".into());
        })
        .unwrap();
    refresh(&mut ui);
    assert_eq!(
        ui.update(
            |_, cx| crate::chrome::settings::font_zoom::quick_switch_label(cx).map(str::to_owned)
        ),
        Some("⌘+J".into())
    );
    focus_pane(&mut ui);
    create(&mut ui, "cmd-shift-j");
    ui.simulate_keystrokes("cmd-k");
    wait(&mut ui, "Mac command palette opens", |u| switcher(u));
    ui.simulate_keystrokes("cmd-j");
    wait(&mut ui, "Mac Quick Switch toggles", |u| !switcher(u));
    settings
        .update_settings(|s| {
            s.extras.insert("hotkeyScheme".into(), "disabled".into());
        })
        .unwrap();
    refresh(&mut ui);
    assert!(ui.update(|_, cx| crate::chrome::settings::font_zoom::quick_switch_label(cx).is_none()));
    focus_pane(&mut ui);
    ui.simulate_keystrokes("ctrl-j ctrl-y ctrl-shift-g ctrl-g");
    wait(
        &mut ui,
        "the disabled scheme sends plain Ctrl and leaves shifted letters untouched",
        |_| std::fs::read(&receipt).unwrap() == b"\n\t\n\x19\x07",
    );
    assert!(!switcher(&mut ui) && !picker(&mut ui));
}

#[::core::prelude::v1::test]
fn quick_switcher_finds_a_detached_terminal_by_its_original_session_id() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let detached = ui.update(|w, cx| {
        let detached = shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let workspace = s.active_tab_id.clone();
            s.on_split_action(true, cx);
            let id = s.workspace_controller.get_workspace(&workspace).unwrap()
                .read(cx).root.collect_session_ids().pop().unwrap();
            s.set_quick_switcher_open(true, w, cx);
            s.quick_switcher_input.update(cx, |input, cx| input.set_value(id.clone(), w, cx));
            assert!(!s.quick_switcher_items(&[], &s.presented_terminal_tabs(cx), cx)
                .iter().any(|item| matches!(item, QuickSwitcherItem::SelectTab { .. })));
            s.set_quick_switcher_open(false, w, cx);
            s.detach_terminal_pane(&workspace, &id, cx);
            let tab = s.active_tab_id.clone();
            assert_ne!(tab, workspace);
            assert_ne!(tab, id);
            s.set_active_tab_id(workspace);
            s.set_quick_switcher_open(true, w, cx);
            s.quick_switcher_input.update(cx, |input, cx| input.set_value(id, w, cx));
            assert!(matches!(s.quick_switcher_items(&[], &s.presented_terminal_tabs(cx), cx).first(),
                Some(QuickSwitcherItem::SelectTab { tab_id, workspace: false, .. }) if tab_id == &tab));
            cx.notify();
            tab
        });
        w.render_frame(cx);
        detached
    });
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.read(|cx| {
        assert!(!shell.read(cx).quick_switcher_open);
        assert_eq!(shell.read(cx).active_tab_id, detached);
    });
    app.quit();
}
