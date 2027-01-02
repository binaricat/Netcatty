use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

fn wait_bounds(
    ui: &mut gpui_kit::VisualTestContext,
    id: &'static str,
    visible: bool,
) {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(15));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds(id).is_some() == visible {
            return;
        }
        assert!(
            std::time::Instant::now() < limit,
            "Timed out waiting for {id} visible={visible}"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

#[::core::prelude::v1::test]
fn cold_start_app_lock_withholds_children_validates_errors_and_accepts_whitespace_password() {
    let profile = tempfile::tempdir().unwrap();
    {
        let mut rt = SettingsRuntime::open_in_dir(profile.path().to_path_buf()).unwrap();
        rt.set_app_lock_password(" ").unwrap();
    }
    let (_app, shell, mut main) = window(profile.path());
    main.update(|w, cx| w.render_frame(cx));

    // shell-248: cold-start locked withholds netcatty-shell-content until unlock
    assert!(main.debug_bounds("app-lock-overlay").is_some());
    assert!(main.debug_bounds("netcatty-shell-content").is_none());
    assert!(main.debug_bounds("top-tabs-lock").is_none());

    assert_eq!(main.debug_bounds("app-lock-password-lock-icon").unwrap().size.width, px(40.));

    // shell-257: cold-start auto-focuses password input; empty submit -> Empty error
    main.update(|w, cx| {
        let input_focused = shell.read(cx).app_lock_input.focus_handle(cx).is_focused(w);
        assert!(input_focused, "cold-start locked overlay should focus password input");
    });
    click(&mut main, "app-lock-unlock-btn");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(
            shell.read(cx).app_lock_state.error,
            Some(AppLockUnlockError::Empty)
        );
    });
    assert!(main.debug_bounds("app-lock-error").is_some());

    // The click focused the submit button. Return to the password field to edit it.
    click(&mut main, "app-lock-password");
    main.simulate_input("x");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(shell.read(cx).app_lock_state.error, None);
    });
    assert!(main.debug_bounds("app-lock-error").is_none());

    // Wrong password -> Incorrect error
    main.simulate_keystrokes("enter");
    wait_bounds(&mut main, "app-lock-error", true);
    main.update(|_, cx| {
        assert_eq!(
            shell.read(cx).app_lock_state.error,
            Some(AppLockUnlockError::Incorrect)
        );
    });

    // Whitespace-only password " " is submitted unchanged and unlocks (`shell-257`)
    click(&mut main, "app-lock-password");
    main.update(|w, cx| {
        let input = shell.read(cx).app_lock_input.clone();
        input.update(cx, |s, cx| s.set_value(" ", w, cx));
        w.render_frame(cx);
    });
    main.simulate_keystrokes("enter");
    wait_bounds(&mut main, "app-lock-overlay", false);
    assert!(main.debug_bounds("netcatty-shell-content").is_some());
    assert!(main.debug_bounds("top-tabs-lock").is_some());
}

#[::core::prelude::v1::test]
fn relock_keeps_children_mounted_traps_tab_focus_and_blocks_shortcuts_and_popovers() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(profile.path());
    main.update(|w, cx| w.render_frame(cx));
    // Lock button absent when unconfigured (`shell-082`)
    assert!(main.debug_bounds("top-tabs-lock").is_none());

    // Configure app lock and open a context menu + quick controls before locking
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            if let Some(rt) = s.settings_runtime.as_mut() {
                rt.set_app_lock_password("secret-pass").unwrap();
            }
            // Menus targeting closed sessions are discarded during render.
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            s.top_bar_popover = Some(TopBarPopover::QuickControls);
            s.tab_context_menu = Some(TopTabContextMenuState {
                focus: netcatty_ui::overlay::MenuFocus::open(w, cx),
                tab_id: s.tabs[0].id.clone(),
                tab_index: 0,
                total_tabs: 1,
                can_rename: false,
                editor_detached: None,
                kind: TopTabContextKind::Session {
                    is_active: true,
                    can_add_session: true,
                },
                anchor: point(px(20.0), px(10.0)),
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(main.debug_bounds("top-tabs-lock").is_some());
    assert!(main.debug_bounds("top-tabs-quick-controls-popover").is_some());
    // Radix keeps a right-side menu attached to a title-bar click (`shell-333`).
    let ctx_bounds = main.debug_bounds("top-tab-context-menu").unwrap();
    assert_eq!(ctx_bounds.origin, point(px(22.), px(10.)));
    let pointer = main.update(|w, cx| {
        let pointer = point(w.viewport_size().width - px(4.), px(22.));
        shell.update(cx, |s, cx| {
            s.tab_context_menu.as_mut().unwrap().anchor = pointer;
            cx.notify();
        });
        w.render_frame(cx);
        pointer
    });
    let flipped = main.debug_bounds("top-tab-context-menu").unwrap();
    assert_eq!(flipped.right(), pointer.x - px(2.));
    assert_eq!(flipped.top(), pointer.y);
    // Move the menu back off the lock button before exercising that control.
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tab_context_menu.as_mut().unwrap().anchor = point(px(20.), px(10.));
            cx.notify();
        });
        w.render_frame(cx);
    });

    // Lock via top-bar button (`shell-082`, `shell-249`)
    click(&mut main, "top-tabs-lock");
    wait_bounds(&mut main, "app-lock-overlay", true);

    // Children stay mounted under overlay (`shell-249`), popovers/context menus suppressed (`shell-258`)
    assert!(main.debug_bounds("netcatty-shell-content").is_some());
    assert!(main.debug_bounds("top-tabs-quick-controls-popover").is_none());
    assert!(main.debug_bounds("top-tab-context-menu").is_none());

    // Shortcuts (Quick Switch, Escape) do not open QuickSwitcher or dismiss lock (`shell-258`)
    main.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-j" } else { "ctrl-j" });
    main.simulate_keystrokes("escape");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert!(shell.read(cx).app_locked);
        assert!(!shell.read(cx).quick_switcher_open);
    });

    // Tab / Shift+Tab stays strictly trapped inside the lock overlay focus handles (`shell-258`)
    let (password, submit, logo) = main.read(|cx| {
        let s = shell.read(cx);
        (s.app_lock_input.focus_handle(cx), s.app_lock_focus.unlock_btn.clone(), s.app_lock_focus.logo.clone())
    });
    main.update(|w, _| assert!(password.is_focused(w)));
    for (key, expected) in [
        ("tab", &submit), ("tab", &logo), ("tab", &password),
        ("shift-tab", &logo), ("shift-tab", &submit),
    ] {
        main.update(|w, cx| {
            w.press(key, cx);
            w.render_frame(cx);
            assert!(expected.is_focused(w), "wrong lock control after {key}");
        });
    }
}

#[::core::prelude::v1::test]
fn quick_controls_external_mcp_toggle_and_escape_aside_menu_behave_faithfully() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(profile.path());
    main.update(|w, cx| w.render_frame(cx));

    // Open Quick Controls and verify External MCP switch toggles & persists (`shell-099`)
    click(&mut main, "top-tabs-quick-controls");
    wait_bounds(&mut main, "top-tabs-quick-controls-popover", true);
    assert!(main.debug_bounds("qc-external-mcp").is_some());
    assert!(main.debug_bounds("qc-external-mcp-switch").is_some());
    click(&mut main, "qc-external-mcp");
    main.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.quick_controls.external_mcp_enabled);
        assert!(!s.settings_runtime.as_ref().unwrap().settings().external_mcp_enabled);
    });
    click(&mut main, "qc-external-mcp-switch");
    main.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        assert!(s.quick_controls.external_mcp_enabled);
        assert!(s.settings_runtime.as_ref().unwrap().settings().external_mcp_enabled);
    });

    // Gating via show_external_mcp_toggle hides the row (`shell-099`)
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.quick_controls.show_external_mcp_toggle = false;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(main.debug_bounds("qc-external-mcp").is_none());

    // shell-324: Escape closes open HostAside menu WITHOUT closing vault_aside
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.top_bar_popover = None;
            s.set_vault_aside(Some(VaultAsideKind::Host));
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |st| {
                st.open_menu = Some(crate::chrome::vault::aside::AsideOpenMenu::ParentGroup);
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.on_dismiss_overlay_action(&DismissOverlayAction, w, cx);
        });
        w.render_frame(cx);
        assert!(
            HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).open_menu.is_none(),
            "first Escape should close open aside menu"
        );
        assert!(
            shell.read(cx).vault_aside.is_some(),
            "first Escape must NOT close vault_aside when a nested menu was open"
        );
    });
}

#[::core::prelude::v1::test]
fn quick_connect_wizard_step_chrome_auth_tabs_and_escape_match_official() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(profile.path());
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.open_quick_connect_from_input("ops@10.1.1.1", w, cx));
            cx.notify();
        });
        w.render_frame(cx);
    });

    // shell-238: on Protocol step, header X (`qc-close`) is NOT rendered; footer Close (`qc-back`) is
    assert!(main.debug_bounds("quick-connect-dialog").is_some());
    assert!(main.debug_bounds("qc-close").is_none());
    assert!(main.debug_bounds("qc-back").is_some());

    // Escape MUST NOT dismiss the wizard (`shell-238`)
    main.simulate_keystrokes("escape");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert!(shell.read(cx).quick_connect.open);
    });

    // VNC skips Username step directly to Auth (`shell-237`) and hides SSH auth tabs (`shell-244`)
    click(&mut main, "qc-vnc");
    click(&mut main, "qc-next");
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("qc-close").is_some(), "header X appears on non-protocol steps");
    assert!(main.debug_bounds("qc-auth-tabs").is_none(), "RDP/VNC hides Password/SSH Key tabs");
    assert!(main.debug_bounds("qc-save-menu").is_some());

    // Split primary CTA dropdown opens (`w=176px`), Escape closes dropdown without closing wizard (`shell-238`, `shell-247`)
    click(&mut main, "qc-save-menu");
    main.update(|w, cx| w.render_frame(cx));
    let dd = main.debug_bounds("qc-save-dropdown").unwrap();
    assert_eq!(dd.size.width, px(176.0));
    assert!(main.debug_bounds("qc-save").is_some());
    main.simulate_keystrokes("escape");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert!(shell.read(cx).quick_connect.open);
        assert!(!shell.read(cx).quick_connect.save_menu_open);
    });

    // Back returns to Protocol; switch to SSH -> Username -> Auth shows Password/SSH Key tabs + empty key state + footer Add key (`shell-237`, `shell-244`)
    click(&mut main, "qc-back");
    click(&mut main, "qc-ssh");
    click(&mut main, "qc-next");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(
            shell.read(cx).quick_connect.step,
            crate::chrome::overlays::QuickConnectStep::Username
        );
    });
    click(&mut main, "qc-next");
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("qc-auth-tabs").is_some());
    assert!(main.debug_bounds("qc-show-password").is_some());
    click(&mut main, "qc-key-mode");
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("qc-keys-empty").is_some());
    assert!(main.debug_bounds("qc-footer-add-key").is_some());

    let tabs = main.debug_bounds("qc-auth-tabs").unwrap();
    assert_eq!(tabs.size.height, px(46.));
    let key_mode = main.debug_bounds("qc-key-mode").unwrap();
    assert!((key_mode.size.width * 2. + px(14.) - tabs.size.width).abs() <= px(1.));
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.keys = serde_json::from_value(serde_json::json!([
                {"id":"ordinary","label":"Ordinary","type":"RSA","privateKey":"fixture","source":"imported","category":"key","created":1},
                {"id":"cert","label":"Cert","type":"RSA","privateKey":"fixture","certificate":"fixture","source":"imported","category":"certificate","created":2}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(main.debug_bounds("qc-key-cert").is_none());
    assert!(main.debug_bounds("qc-footer-add-key").is_none());
    assert_eq!(main.debug_bounds("qc-key-ordinary").unwrap().size.height, px(60.));
    assert_eq!(main.debug_bounds("qc-add-key").unwrap().size.height, px(36.));
    click(&mut main, "qc-key-ordinary");
    main.read(|cx| assert_eq!(shell.read(cx).quick_connect.selected_key_id.as_deref(), Some("ordinary")));

    // Header X closes the wizard cleanly (`shell-238`)
    click(&mut main, "qc-close");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert!(!shell.read(cx).quick_connect.open);
    });
}

#[::core::prelude::v1::test]
fn session_and_workspace_top_tab_chrome_and_context_menus_match_official() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(profile.path());
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        });
        w.render_frame(cx);
    });
    let tab_id = main.update(|_, cx| shell.read(cx).tabs[0].id.clone());

    // Open SessionTopTab context menu (`shell-086`, `shell-114`, `shell-144`)
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_top_tabs_action(
                TopTabsAction::OpenTabContextMenu {
                    anchor: point(px(120.0), px(40.0)),
                    tab_id: tab_id.clone(),
                    tab_index: 0,
                    total_tabs: 1,
                },
                w,
                cx,
            );
        });
        w.render_frame(cx);
    });
    for item in [
        "tab-ctx-copy",
        "tab-ctx-copy-new-window",
        "tab-ctx-convert-workspace",
        "tab-ctx-move-new-window",
        "tab-ctx-duplicate",
        "tab-ctx-rename",
        "tab-ctx-reconnect",
        "tab-ctx-close",
        "tab-ctx-all",
    ] {
        assert!(
            main.debug_bounds(item).is_some(),
            "expected session context menu item {item}"
        );
    }

    // Convert to Workspace -> renders WorkspaceTopTab chrome with pane count pill (`shell-087`, `shell-145`)
    click(&mut main, "tab-ctx-convert-workspace");
    main.update(|w, cx| w.render_frame(cx));
    let ws_tab_sel: &'static str = Box::leak(format!("workspace-tab-{tab_id}").into_boxed_str());
    let ws_pill_sel: &'static str =
        Box::leak(format!("workspace-tab-pane-count-{tab_id}").into_boxed_str());
    assert!(main.debug_bounds(ws_tab_sel).is_some());
    assert!(main.debug_bounds(ws_pill_sel).is_some());

    // Open WorkspaceTopTab context menu (`shell-147`) and Add Session -> pane count becomes 2
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_top_tabs_action(
                TopTabsAction::OpenTabContextMenu {
                    anchor: point(px(120.0), px(40.0)),
                    tab_id: tab_id.clone(),
                    tab_index: 0,
                    total_tabs: 1,
                },
                w,
                cx,
            );
        });
        w.render_frame(cx);
    });
    assert!(main.debug_bounds("tab-ctx-rename").is_some());
    assert!(main.debug_bounds("tab-ctx-copy").is_some());
    assert!(main.debug_bounds("tab-ctx-add-session").is_some());
    click(&mut main, "tab-ctx-add-session");
    assert_eq!(main.update(|_, cx| shell.read(cx).workspace_controller.pane_count(&tab_id, cx)), 1);
    click(&mut main, "workspace-add-local");
    click(&mut main, "workspace-add-commit");
    main.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(shell.read(cx).workspace_controller.pane_count(&tab_id, cx), 2);
    });

    // Re-open workspace context menu -> shows per-session Detach rows; detaching spawns new tab (`shell-147`)
    let first_sid = main.update(|_, cx| {
        shell
            .read(cx)
            .workspace_controller
            .workspace_sessions_summary(&tab_id, cx)[0]
            .0
            .clone()
    });
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_top_tabs_action(
                TopTabsAction::OpenTabContextMenu {
                    anchor: point(px(120.0), px(40.0)),
                    tab_id: tab_id.clone(),
                    tab_index: 0,
                    total_tabs: 1,
                },
                w,
                cx,
            );
        });
        w.render_frame(cx);
    });
    let detach_sel: &'static str =
        Box::leak(format!("tab-ctx-detach-{first_sid}").into_boxed_str());
    assert!(main.debug_bounds(detach_sel).is_some());
    click(&mut main, detach_sel);
    main.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(shell.read(cx).tabs.len(), 2);
        assert_eq!(shell.read(cx).workspace_controller.pane_count(&tab_id, cx), 1);
    });
}

#[::core::prelude::v1::test]
fn biometric_unlock_settings_toggle_and_auto_prompt_one_shot_per_epoch() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use crate::chrome::settings::{SettingsTab, SettingsWindowView};
    use crate::shell::app_lock_system_auth::{
        SystemAuthPlatform, SystemAuthProvider, SystemAuthStatus, SystemAuthUnlockResult,
        normalize_system_auth_status,
    };

    struct MockBioProvider {
        calls: Arc<AtomicUsize>,
    }
    impl SystemAuthProvider for MockBioProvider {
        fn get_status(&self) -> SystemAuthStatus {
            normalize_system_auth_status(true, true, None, SystemAuthPlatform::Win32)
        }
        fn request_unlock(&self, _reason: &str) -> SystemAuthUnlockResult {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 1 {
                return SystemAuthUnlockResult::err(crate::shell::app_lock_system_auth::SystemAuthError::Cancelled);
            }
            SystemAuthUnlockResult::ok()
        }
    }

    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(profile.path());
    let calls = Arc::new(AtomicUsize::new(0));
    let provider: Arc<dyn SystemAuthProvider> = Arc::new(MockBioProvider {
        calls: Arc::clone(&calls),
    });

    // A device without an available provider should show password management only.
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            if let Some(rt) = s.settings_runtime.as_mut() {
                rt.set_app_lock_password("master-pw").unwrap();
            }
            s.open_settings(w, cx);
        });
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut settings_ui = VisualTestContext::from_window(settings, &app);
    settings_ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.active_tab = SettingsTab::System;
            v.state.system_unlock_available = false;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(settings_ui.debug_bounds("sys-system-unlock").is_none());
    let change = settings_ui.debug_bounds("sys-applock-change-btn").unwrap();
    let disable = settings_ui.debug_bounds("sys-applock-disable-btn").unwrap();
    assert!(change.bottom() < disable.top());

    // Inject mock Windows Hello provider, toggle system unlock + auto-prompt, and verify persistence
    settings_ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.system_auth_provider = Arc::clone(&provider);
            v.refresh_system_unlock_status();
            assert_eq!(v.state.system_unlock_label.as_deref(), Some("Windows Hello"));
            v.toggle_system_unlock(cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !view.read_with(&settings_ui, |v, _| v.state.system_unlock_enabled) {
        settings_ui.run_until_parked();
        assert!(std::time::Instant::now() < deadline, "Timed out enabling system unlock");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Keep the off switch reachable when a previously enabled provider goes offline.
    settings_ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.state.system_unlock_available = false;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(settings_ui.debug_bounds("sys-system-unlock").is_some());
    assert!(settings_ui.debug_bounds("sys-system-unlock-auto-prompt").is_some());
    settings_ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.refresh_system_unlock_status();
            v.toggle_system_unlock_auto_prompt(cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let reloaded = SettingsRuntime::open_in_dir(profile.path().to_path_buf()).unwrap();
    assert_eq!(
        reloaded.settings().extras.get("systemUnlockEnabled").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        reloaded.settings().extras.get("systemUnlockAutoPromptEnabled").and_then(|v| v.as_bool()),
        Some(true)
    );

    // Lock the shell with mock provider installed -> auto-prompt triggers once and unlocks
    calls.store(0, Ordering::SeqCst);
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.system_auth_provider = Arc::clone(&provider);
            let status = s.system_auth_provider.get_status();
            s.app_lock_state.system_unlock_available = status.supported && status.available;
            s.app_lock_state.system_unlock_label = status.label;
            s.refresh_lock_preferences(cx);
            s.lock_profile(AppLockReason::Manual, cx);
        });
        w.render_frame(cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while shell.read_with(&main, |s, _| s.app_locked) {
        main.cx.background_executor.advance_clock(std::time::Duration::from_millis(50));
        main.run_until_parked();
        main.update(|w, cx| w.render_frame(cx));
        assert!(std::time::Instant::now() < deadline, "Timed out waiting for auto biometric unlock");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1, "auto-prompt should fire exactly once per lock epoch");

    // A cancelled prompt on the next lock must leave password unlock available.
    main.update(|w, cx| {
        shell.update(cx, |s, cx| s.lock_profile(AppLockReason::Manual, cx));
        w.render_frame(cx);
    });
    assert!(main.debug_bounds("app-lock-password").is_none());
    assert!(main.debug_bounds("app-lock-use-password").is_some());
    wait_bounds(&mut main, "app-lock-system-unlock-error", true);
    main.update(|w, cx| assert!(shell.read(cx).app_lock_input.focus_handle(cx).is_focused(w)));
    assert!(main.debug_bounds("app-lock-password").is_some());
    assert!(shell.read_with(&main, |s, _| s.app_locked));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    click(&mut main, "app-lock-system-unlock-btn");
    wait_bounds(&mut main, "app-lock-overlay", false);
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    // Choosing the fallback by keyboard cancels the scheduled automatic prompt.
    main.update(|w, cx| {
        shell.update(cx, |s, cx| s.lock_profile(AppLockReason::Manual, cx));
        w.render_frame(cx);
        assert!(shell.read(cx).app_lock_state.auto_prompt_pending);
        assert!(shell.read(cx).app_lock_focus.use_password_btn.is_focused(w));
    });
    main.simulate_keystrokes("shift-tab tab enter");
    wait_bounds(&mut main, "app-lock-password", true);
    main.update(|w, cx| assert!(shell.read(cx).app_lock_input.focus_handle(cx).is_focused(w)));
    assert!(main.debug_bounds("app-lock-use-password").is_none());
    main.cx.background_executor.advance_clock(std::time::Duration::from_millis(1300));
    main.run_until_parked();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert!(shell.read_with(&main, |s, _| s.app_locked));
}

#[::core::prelude::v1::test]
fn quick_controls_keyboard_opacity_presets_and_reopening() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "top-tabs-quick-controls");
    let assert_anchor = |ui: &mut gpui_kit::VisualTestContext| {
        ui.update(|w, cx| w.render_frame(cx));
        let button = ui.debug_bounds("top-tabs-quick-controls").unwrap();
        let panel = ui.debug_bounds("top-tabs-quick-controls-popover").unwrap();
        assert!((panel.right() - button.right()).abs() <= px(1.), "{button:?} {panel:?}");
        assert!((panel.top() - button.bottom() - px(6.)).abs() <= px(1.), "{button:?} {panel:?}");
    };
    assert_anchor(&mut ui);
    let press = |ui: &mut gpui_kit::VisualTestContext, keys: &'static str| {
        // GPUI activates focused buttons on key release. Include both events
        // and let the next focused control mount before sending the next key.
        for key in keys.split_whitespace() {
            let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
            ui.simulate_event(gpui_kit::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
    };
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(shell.read(cx).quick_controls.focus.get().unwrap().opacity.is_focused(w));
    });
    press(&mut ui, "enter");
    assert!(ui.read(|cx| shell.read(cx).quick_controls.opacity_expanded));
    assert_anchor(&mut ui);
    press(&mut ui, "tab");
    for (key, percent) in [
        ("home", 50), ("left", 50), ("up", 51), ("pageup", 56),
        ("right", 57), ("pagedown", 52), ("down", 51), ("end", 100),
        ("right", 100), ("tab tab space", 85), ("tab enter", 70),
    ] {
        press(&mut ui, key);
        ui.run_until_parked();
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.appearance.read(cx).window_opacity_pct(), percent, "{key}");
            let settings = s.settings_runtime.as_ref().unwrap().settings();
            assert_eq!((settings.window_opacity * 100.).round() as u8, percent, "{key}");
        });
    }
    press(&mut ui, "escape");
    wait_bounds(&mut ui, "top-tabs-quick-controls-popover", false);
    click(&mut ui, "top-tabs-quick-controls");
    assert!(!ui.read(|cx| shell.read(cx).quick_controls.opacity_expanded));
    press(&mut ui, "tab enter");
    ui.run_until_parked();
    ui.read(|cx| assert_eq!(shell.read(cx).appearance.read(cx).theme_mode.id(), "light"));
}

#[::core::prelude::v1::test]
fn expired_shared_idle_deadline_wins_over_first_activity_after_resume() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(profile.path());
    main.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.settings_runtime.as_mut().unwrap().set_app_lock_password("fixture").unwrap();
            s.app_lock_state.idle_timeout_minutes = 1;
            let expired = app_lock_runtime::now_epoch_ms() - 60_001;
            s.app_lock_runtime.update(cx, |rt, _| {
                assert!(rt.record_activity(expired));
            });
            // Simulate focus before the scheduled timer can be dispatched.
            s.app_lock_state.last_activity_at = Instant::now() - std::time::Duration::from_secs(61);
            s.record_lock_activity(cx);
            let snapshot = s.app_lock_runtime.read(cx).snapshot();
            assert_eq!(snapshot.reason, Some(AppLockReason::Idle));
            assert_eq!(snapshot.last_activity_at_ms, Some(expired));
            assert!(s.app_locked);
            assert_eq!(s.idle_lock_remaining_ms(cx), None);
        });
        window.render_frame(cx);
    });
    wait_bounds(&mut main, "app-lock-overlay", true);
}
