use super::*;
use crate::shell::ui_test_support::{click, offline_window, scroll_click};
use serde_json::json;

#[::core::prelude::v1::test]
fn startup_landing_distinguishes_placeholder_from_explicit_navigation() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            assert!(!s.keep_loading_tab(window, cx));
            s.vault_search_input.update(cx, |field, cx| field.set_value("lab", window, cx));
            assert!(s.keep_loading_tab(window, cx));
            s.vault_search_input.update(cx, |field, cx| field.set_value("", window, cx));
            s.set_active_tab_id(SFTP_TAB_ID.into());
            assert_eq!(s.active_tab_id, SFTP_TAB_ID);
            assert!(s.keep_loading_tab(window, cx));
            s.set_active_tab_id(VAULT_TAB_ID.into());
            assert!(s.keep_loading_tab(window, cx));
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn startup_landing_preference_defaults_and_invalid_values() {
    let root = tempfile::tempdir().unwrap();
    let mut prefs = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    assert_eq!(prefs.startup_landing(), "vault");
    assert!(prefs.restore_previous_session());
    assert!(!prefs.restore_terminal_cwd());
    for (input, expected) in [
        ("local-terminal", "local-terminal"),
        ("Local terminal", "vault"),
        ("Last active tab", "vault"),
        ("vault", "vault"),
        ("unsupported", "vault"),
    ] {
        prefs
            .update_settings(|s| {
                s.extras
                    .insert("systemPrefs".into(), json!({"startupLanding":input}));
            })
            .unwrap();
        assert_eq!(
            SettingsRuntime::open_in_dir(root.path().into())
                .unwrap()
                .startup_landing(),
            expected
        );
    }
}

#[::core::prelude::v1::test]
fn startup_landing_controls_persist_and_disabling_restore_clears_old_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(1060.), px(780.)));
    scroll_click(&mut ui, "settings-tab-system");
    scroll_click(&mut ui, "sys-startup-landing");
    assert!(ui
        .debug_bounds("sys-startup-landing-popover-option-2")
        .is_none());
    click(&mut ui, "sys-startup-landing-popover-option-1");
    let prefs = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    assert_eq!(prefs().startup_landing(), "local-terminal");
    let snapshot = root.path().join("session-restore.json");
    std::fs::write(&snapshot, b"{}").unwrap();
    scroll_click(&mut ui, "sys-restore-session");
    assert!(!prefs().restore_previous_session());
    assert!(!snapshot.exists());
    scroll_click(&mut ui, "sys-restore-cwd");
    assert!(prefs().restore_terminal_cwd());
    assert!(!prefs().restore_previous_session());
    assert_eq!(prefs().startup_landing(), "local-terminal");
    app.quit();
}

#[cfg(unix)]
fn configure(root: &std::path::Path) {
    SettingsRuntime::open_in_dir(root.into())
        .unwrap()
        .update_settings(|s| {
            s.extras.insert(
                "systemPrefs".into(),
                json!({"startupLanding":"local-terminal"}),
            );
            s.terminal_settings.local_shell = "/usr/bin/true".into();
            s.terminal_settings.local_start_dir = root.to_string_lossy().into_owned();
            s.terminal_settings.local_shell_args = vec!["fixture".into()];
        })
        .unwrap();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn startup_landing_waits_for_unlock_uses_configured_shell_and_never_duplicates() {
    use crate::runtime::terminal_runtime::TerminalLaunchSpec;
    let root = tempfile::tempdir().unwrap();
    configure(root.path());
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| s.app_locked = true);
        NetcattyShell::schedule_startup_landing(&shell, false, cx);
    });
    ui.run_until_parked();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.tabs.is_empty());
            assert_eq!(s.startup_landing, StartupLanding::Ready);
            let mut snapshot = s.app_lock_runtime.read(cx).snapshot();
            snapshot.locked = false;
            s.apply_profile_lock(snapshot, cx);
            assert_eq!(s.tabs.len(), 1);
            assert_eq!(s.active_tab_id, s.tabs[0].id);
            let id = format!("sess-{}", s.active_tab_id);
            let Some(TerminalLaunchSpec::Local(cfg)) =
                s.workspace_controller.sessions.session_launch_spec(&id)
            else {
                panic!("no local terminal")
            };
            assert_eq!(cfg.program.as_deref(), Some("/usr/bin/true"));
            assert_eq!(cfg.args, vec!["fixture"]);
            assert_eq!(cfg.cwd.as_deref(), Some(root.path()));
            assert!(cfg.startup_command.is_none());
        });
        NetcattyShell::schedule_startup_landing(&shell, false, cx);
    });
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), 1);
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn startup_landing_yields_to_restored_tabs_peer_and_launch_intents() {
    for case in [
        "restored",
        "peer",
        "queued",
        "late-link",
        "explorer",
        "sftp",
    ] {
        let root = tempfile::tempdir().unwrap();
        configure(root.path());
        let (app, shell, mut ui) = offline_window(root.path());
        ui.update(|_, cx| {
            shell.update(cx, |s, _| match case {
                "restored" => s.tabs.push(WorkTabItem {
                    id: "restored".into(),
                    title: "Restored".into(),
                    kind: WorkTabKind::Ssh,
                    host_id: None,
                    distro: None,
                    address: None,
                    status: SessionStatus::Disconnected,
                }),
                "peer" => s.window_role = ShellWindowRole::SessionPeer,
                "sftp" => s.set_active_tab_id(SFTP_TAB_ID.into()),
                _ => {}
            });
            NetcattyShell::schedule_startup_landing(&shell, case == "queued", cx);
            shell.update(cx, |s, cx| match case {
                "late-link" => {
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    {
                        s.enqueue_ssh_link("ssh://example.invalid".into(), cx);
                        // Simulate the dispatch consuming its queue without contacting a server.
                        s.pending_deep_links.clear();
                    }
                    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                    s.cancel_startup_landing();
                }
                "explorer" => {
                    s.app_locked = true;
                    let request = crate::explorer::requests::Request {
                        path: Some(root.path().into()),
                        shell: None,
                    };
                    assert!(!s.open_explorer_requests(&[request], cx));
                    s.app_locked = false;
                }
                _ => {}
            });
        });
        ui.run_until_parked();
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_eq!(s.tabs.len(), usize::from(case == "restored"), "{case}");
            assert_eq!(s.startup_landing, StartupLanding::Done, "{case}");
        });
        app.quit();
    }
}
