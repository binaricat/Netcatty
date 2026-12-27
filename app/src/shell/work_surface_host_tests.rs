use super::super::ui_test_support::{click, menu, window};
use super::super::*;
use super::tests::open_default_sidebar;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;

const SELECT_ALL: &str = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };

fn seed_window(
    dir: &std::path::Path,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    let (app, shell, mut ui) = window(dir);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.custom_groups = vec!["Lab".into()];
            payload.hosts = vec![("server", "ssh"), ("local", "local"), ("serial", "serial")]
                .into_iter()
                .map(|(id, protocol)| Host {
                    id: id.into(),
                    label: id.into(),
                    hostname: "localhost".into(),
                    protocol: Some(serde_json::from_value(protocol.into()).unwrap()),
                    group: Some("Lab".into()),
                    ..Default::default()
                })
                .collect();
            v.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    open_default_sidebar(&mut ui);
    (app, shell, ui)
}

fn select(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, tab: &str) {
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(tab.to_owned(), w, cx)));
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn work_and_vault_environment_subpanels_keep_independent_pending_input() {
    use super::super::ui_test_support::scroll_click;
    use crate::chrome::vault::aside::{KEY_SUB_ENV_KEY, KEY_SUB_ENV_VAL};

    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = seed_window(dir.path());
    let session = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    let enter = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.edit_host_from_overlay("server", w, cx));
            w.render_frame(cx);
        });
        scroll_click(ui, "host-aside-open-env");
    };
    let pending = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            (
                UiInputRegistry::value(owner, KEY_SUB_ENV_KEY, cx),
                UiInputRegistry::value(owner, KEY_SUB_ENV_VAL, cx),
            )
        })
    };
    enter(&mut ui);
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_SUB_ENV_KEY, "WORK", w, cx);
        UiInputRegistry::set_value(KEY_SUB_ENV_VAL, "work value", w, cx);
    });
    select(&mut ui, &shell, VAULT_TAB_ID);
    enter(&mut ui);
    assert_eq!(pending(&mut ui), (String::new(), String::new()));
    ui.update(|w, cx| UiInputRegistry::set_value(KEY_SUB_ENV_KEY, "VAULT", w, cx));
    select(&mut ui, &shell, &session);
    assert_eq!(pending(&mut ui), ("WORK".to_owned(), "work value".to_owned()));
    click(&mut ui, "host-env-save");
    click(&mut ui, "host-aside-save-footer");
    select(&mut ui, &shell, VAULT_TAB_ID);
    assert_eq!(pending(&mut ui), ("VAULT".to_owned(), String::new()));
    click(&mut ui, "host-details-sub-panel-close");
    ui.update(|_, cx| {
        let disk = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let env = disk.find_domain_host("server").unwrap().environment_variables.as_ref().unwrap();
        assert_eq!(env.len(), 1);
        assert_eq!(env[0].name, "WORK");
        assert_eq!(env[0].value, "work value");
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn work_surface_new_host_stays_on_terminal_and_keeps_its_own_draft_through_root_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = seed_window(dir.path());
    let session = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    click(&mut ui, "host-tree-new-host");
    assert!(ui.debug_bounds("work-host-editor").is_some());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.aside_group.is_empty());
        assert_eq!(s.active_tab_id, session);
    });
    click(&mut ui, "host-aside-save-check");
    assert!(
        ui.debug_bounds("work-host-editor").is_some(),
        "invalid new host stays in the form"
    );
    click(&mut ui, "host-details-panel-close");
    menu(&mut ui, "sidebar-group-Lab");
    click(&mut ui, "sidebar-group-new-host");
    ui.update(|w, cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, session);
        assert_eq!(s.aside_group, "Lab");
        s.aside_label_input.read(cx).focus_handle(cx).focus(w, cx);
    });
    ui.simulate_input("工作页草稿");
    ui.update(|w, cx| {
        shell
            .read(cx)
            .aside_hostname_input
            .read(cx)
            .focus_handle(cx)
            .focus(w, cx)
    });
    ui.simulate_input("work.invalid");
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-aside-group-trigger");
    assert!(ui.debug_bounds("host-aside-group-list").is_some());
    select(&mut ui, &shell, SFTP_TAB_ID);
    assert!(ui.debug_bounds("host-details-panel-close").is_none());
    assert!(ui.debug_bounds("host-aside-group-list").is_none());
    select(&mut ui, &shell, VAULT_TAB_ID);
    assert!(ui.debug_bounds("host-details-panel-close").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            s.aside_label_input
                .update(cx, |v, cx| v.set_value("Vault draft", w, cx));
        })
    });
    select(&mut ui, &shell, &session);
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert_eq!(s.aside_label_input.read(cx).value().as_ref(), "工作页草稿");
        assert_eq!(
            s.aside_hostname_input.read(cx).value().as_ref(),
            "work.invalid"
        );
    });
    let second = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            s.active_tab_id.clone()
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert_ne!(second, session);
    assert!(ui.debug_bounds("host-details-panel-close").is_some());
    assert_eq!(
        ui.update(|_, cx| shell
            .read(cx)
            .aside_label_input
            .read(cx)
            .value()
            .to_string()),
        "工作页草稿"
    );
    select(&mut ui, &shell, &session);
    click(&mut ui, "sidebar-group-Lab");
    assert!(
        ui.debug_bounds("sidebar-host-server").is_some(),
        "the editor must let the underlying host tree receive clicks"
    );
    let handle = ui
        .debug_bounds("vault-aside-resize-handle")
        .unwrap()
        .center();
    assert_eq!(
        ui.debug_bounds("work-host-editor").unwrap().size.width,
        px(420.)
    );
    let moved = handle - point(px(54.), px(0.));
    ui.simulate_event(MouseDownEvent {
        position: handle,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseMoveEvent {
        position: moved,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: moved,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    let width = ui.update(|_, cx| ResizeLayoutGlobal::vault_aside_width(cx));
    assert!(width > 420., "dragging the left edge enlarges the panel");
    // The chrome outside the form still receives pointer events.
    click(&mut ui, "top-tabs-host-tree-toggle");
    assert!(ui.debug_bounds("host-details-panel-close").is_some());
    click(&mut ui, "host-aside-save-check");
    assert!(ui.debug_bounds("host-details-panel-close").is_none());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, session);
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let host = reopened
            .payload()
            .hosts
            .iter()
            .find(|h| h.hostname == "work.invalid")
            .unwrap();
        assert_eq!(host.label, "工作页草稿");
        assert_eq!(host.group.as_deref(), Some("Lab"));
    });
    select(&mut ui, &shell, VAULT_TAB_ID);
    assert!(ui.debug_bounds("host-details-panel-close").is_some());
    ui.update(|_, cx| {
        assert_eq!(
            shell.read(cx).aside_label_input.read(cx).value().as_ref(),
            "Vault draft"
        )
    });
    assert_eq!(
        ui.update(|_, cx| ResizeLayoutGlobal::vault_aside_width(cx)),
        width
    );
    click(&mut ui, "host-details-panel-close");
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&session, cx)));
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&second, cx)));
    app.quit();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx)));
    assert_eq!(
        ui.update(|_, cx| ResizeLayoutGlobal::vault_aside_width(cx)),
        width
    );
    app.quit();
}

#[::core::prelude::v1::test]
fn work_surface_edit_dispatches_device_forms_cancels_and_preserves_concurrent_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = seed_window(dir.path());
    let session = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    click(&mut ui, "sidebar-group-Lab");
    for (row, close) in [
        ("sidebar-host-local", "local-shell-host-details-panel-close"),
        ("sidebar-host-serial", "serial-host-aside-close"),
        ("sidebar-host-server", "host-details-panel-close"),
    ] {
        menu(&mut ui, row);
        click(&mut ui, "host-ctx-edit");
        assert!(ui.debug_bounds(close).is_some(), "{row} editor");
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
            session
        );
        click(&mut ui, close);
        assert!(ui.debug_bounds(close).is_none());
    }
    menu(&mut ui, "sidebar-host-server");
    click(&mut ui, "host-ctx-edit");
    ui.update(|w, cx| {
        shell
            .read(cx)
            .aside_label_input
            .read(cx)
            .focus_handle(cx)
            .focus(w, cx)
    });
    ui.simulate_keystrokes(SELECT_ALL);
    ui.simulate_input("discarded on new request");
    menu(&mut ui, "sidebar-host-server");
    click(&mut ui, "host-ctx-edit");
    ui.update(|_, cx| {
        assert_eq!(
            shell.read(cx).aside_label_input.read(cx).value().as_ref(),
            "server"
        )
    });
    let previous_notices: std::collections::HashSet<_> =
        crate::chrome::overlays::ToastHub::global()
            .snapshot()
            .into_iter()
            .map(|toast| toast.id)
            .collect();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.aside_label_input
                .update(cx, |v, cx| v.set_value("from editor", w, cx));
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut host = vault.find_domain_host("server").unwrap().clone();
            host.hostname = "changed-elsewhere.invalid".into();
            host.notes = Some("external".into());
            host.show_line_timestamps = Some(true);
            host.sftp_follow_terminal_cwd = Some(true);
            vault.upsert_host(host).unwrap();
            cx.notify();
        })
    });
    click(&mut ui, "host-aside-save-check");
    ui.update(|_, cx| {
        let data = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let host = data.find_domain_host("server").unwrap();
        assert_eq!(host.label, "from editor");
        assert_eq!(host.hostname, "changed-elsewhere.invalid");
        assert_eq!(host.notes.as_deref(), Some("external"));
        assert_eq!(host.show_line_timestamps, Some(true));
        assert_eq!(host.sftp_follow_terminal_cwd, Some(true));
        let message = crate::chrome::i18n::Messages::current(cx)
            .text("terminal.layer.hostTree.hostSavedNextConnection")
            .to_string();
        assert!(
            crate::chrome::overlays::ToastHub::global()
                .snapshot()
                .iter()
                .any(|toast| !previous_notices.contains(&toast.id) && toast.message == message)
        );
    });
    menu(&mut ui, "sidebar-host-server");
    click(&mut ui, "host-ctx-edit");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.delete_hosts_by_id(&["server".into()]).unwrap();
            cx.notify();
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("host-details-panel-close").is_none(),
        "removed host cannot be resurrected by saving"
    );
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&session, cx)));
    app.quit();
}

#[path = "work_surface_host_scroll_tests.rs"]
mod scroll;

#[::core::prelude::v1::test]
fn quick_switcher_host_menu_escape_preserves_the_query_in_both_languages() {
    for locale in ["en", "zh-CN"] {
        let dir = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = seed_window(dir.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.appearance.update(cx, |store, cx| store.set_ui_language(locale, cx));
                s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
            });
        });
        ui.simulate_input("server");
        menu(&mut ui, "qs-host-server");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("qs-host-connect").is_some());
        assert!(ui.debug_bounds("qs-host-edit").is_some());
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("qs-host-menu").is_none());
        assert!(ui.debug_bounds("qs-host-server").is_some());
        assert!(ui.debug_bounds("qs-host-local").is_none());
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn host_edit_from_switcher_and_tab_menu_uses_the_active_page() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = seed_window(dir.path());
    let session = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx)
        })
    });
    ui.simulate_input("tester@127.0.0.1");
    ui.update(|w, cx| w.render_frame(cx));
    menu(&mut ui, "qs-direct-connect");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("qs-host-connect").is_none());
    assert!(ui.debug_bounds("qs-host-edit").is_none());
    assert!(ui.debug_bounds("qs-direct-connect").is_some());
    click(&mut ui, "qs-search-input");
    ui.simulate_keystrokes(SELECT_ALL);
    ui.simulate_input("local");
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).quick_switcher_input.read(cx).value().to_string()),
        "local",
        "replacing the quick-connect query in the search field"
    );
    ui.update(|w, cx| w.render_frame(cx));
    menu(&mut ui, "qs-host-local");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "qs-host-connect");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(!s.quick_switcher_open);
            let tab = s.tabs.iter().find(|t| t.id == s.active_tab_id).unwrap();
            assert_eq!(tab.host_id.as_deref(), Some("local"));
            assert!(s.aside_editing_host_id.is_none());
            assert_eq!(tab.id, "tab-local");
        })
    });
    for (from, to) in [
        (session.as_str(), session.as_str()),
        (SFTP_TAB_ID, VAULT_TAB_ID),
    ] {
        select(&mut ui, &shell, from);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx)
            })
        });
        // Equal scores sort by label: serial precedes server.
        ui.simulate_input("ser");
        if from != SFTP_TAB_ID {
            ui.simulate_keystrokes("down");
        }
        ui.update(|w, cx| w.render_frame(cx));
        menu(&mut ui, "qs-host-server");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("qs-host-connect").is_some());
        assert_eq!(
            ui.debug_bounds("qs-host-connect-shortcut").is_some(),
            from != SFTP_TAB_ID
        );
        click(&mut ui, "qs-host-edit");
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_eq!(s.active_tab_id, to);
            assert!(!s.quick_switcher_open);
            assert_eq!(s.aside_editing_host_id.as_deref(), Some("server"));
        });
        assert!(ui.debug_bounds("host-details-panel-close").is_some());
        click(&mut ui, "host-details-panel-close");
        select(&mut ui, &shell, from);
        menu(&mut ui, "work-tab-tab-local");
        click(&mut ui, "tab-ctx-edit-host");
        assert_eq!(ui.update(|_, cx| shell.read(cx).active_tab_id.clone()), to);
        click(&mut ui, "local-shell-host-details-panel-close");
    }
    // A temporary local shell has its own session menu, with no Vault host to edit.
    let temporary_tab = Box::leak(format!("work-tab-{session}").into_boxed_str());
    let workspace_tab: &'static str =
        Box::leak(format!("workspace-tab-{session}").into_boxed_str());
    menu(&mut ui, temporary_tab);
    assert!(ui.debug_bounds("tab-ctx-convert-workspace").is_some());
    assert!(ui.debug_bounds("tab-ctx-edit-host").is_none());
    click(&mut ui, "tab-ctx-convert-workspace");
    menu(&mut ui, workspace_tab);
    assert!(ui.debug_bounds("tab-ctx-add-session").is_some());
    assert!(ui.debug_bounds("tab-ctx-edit-host").is_none());
    click(&mut ui, "tab-ctx-add-session");
    assert_eq!(ui.update(|_, cx| shell.read(cx).workspace_controller.pane_count(&session, cx)), 1);
    click(&mut ui, "workspace-add-cancel");
    assert!(ui.debug_bounds("workspace-add-picker").is_none());
    menu(&mut ui, workspace_tab);
    click(&mut ui, "tab-ctx-add-session");
    click(&mut ui, "workspace-add-local");
    click(&mut ui, "workspace-add-commit");
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).workspace_controller.pane_count(&session, cx)),
        2
    );
    menu(&mut ui, workspace_tab);
    assert!(ui.debug_bounds("tab-ctx-add-session").is_some());
    assert!(ui.debug_bounds("tab-ctx-edit-host").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::CloseAll, w, cx)
        })
    });

    // Keep the saved local session alive as its Vault record is deleted elsewhere.
    select(&mut ui, &shell, SFTP_TAB_ID);
    menu(&mut ui, "work-tab-tab-local");
    assert!(ui.debug_bounds("tab-ctx-edit-host").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.delete_hosts_by_id(&["local".into()]).unwrap();
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("tab-ctx-convert-workspace").is_some());
    assert!(ui.debug_bounds("tab-ctx-edit-host").is_none());
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
        SFTP_TAB_ID
    );
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab("tab-local", cx)));
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&session, cx)));
    app.quit();
}

#[::core::prelude::v1::test]
fn sidebar_group_unmanage_focuses_vault_and_preserves_hosts_and_config() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = seed_window(dir.path());
    let config = dir.path().join("config");
    let text = "# keep this comment\nHost edge\n  HostName edge.invalid\n";
    std::fs::write(&config, text).unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.import_managed_ssh(&config, text, Some("Managed")).unwrap();
            assert!(vault.payload().hosts.iter().any(|h| {
                h.hostname == "edge.invalid" && h.managed_source_id.is_some()
            }));
            s.refresh_named_rows();
        });
        w.render_frame(cx);
    });
    menu(&mut ui, "sidebar-group-Lab");
    assert!(ui.debug_bounds("sidebar-group-delete").is_some());
    assert!(ui.debug_bounds("sidebar-group-unmanage").is_none());
    ui.simulate_keystrokes("escape");
    menu(&mut ui, "sidebar-group-Managed");
    let delete = ui.debug_bounds("sidebar-group-delete").unwrap();
    let unlink = ui.debug_bounds("sidebar-group-unmanage").unwrap();
    assert!(delete.bottom() <= unlink.top());
    // Import writes its managed block. Unmanaging must preserve that block
    // and any edits made outside Netcatty since the initial import.
    let mut managed = std::fs::read_to_string(&config).unwrap();
    assert!(managed.contains("Host edge") && managed.contains("# keep this comment"));
    managed.push_str("# external edit after import\n");
    std::fs::write(&config, &managed).unwrap();
    click(&mut ui, "sidebar-group-unmanage");
    assert!(ui.debug_bounds("sidebar-group-unmanage").is_none());
    ui.update(|_, cx| assert_eq!(shell.read(cx).active_tab_id, VAULT_TAB_ID));
    let saved = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let host = saved.payload().hosts.iter().find(|h| h.hostname == "edge.invalid").unwrap();
    assert_eq!(host.group.as_deref(), Some("Managed"));
    assert!(host.managed_source_id.is_none());
    assert!(!saved.payload().extras["managedSources"].as_array()
        .is_some_and(|sources| sources.iter().any(|s| s["groupName"] == "Managed")));
    assert_eq!(std::fs::read_to_string(config).unwrap(), managed);
    app.quit();
}
