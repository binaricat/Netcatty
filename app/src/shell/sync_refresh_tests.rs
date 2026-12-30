use super::*;
use crate::chrome::settings::sync_overview::VaultSyncApplied;
use crate::chrome::vault::HostListPreferences;
use crate::shell::ui_test_support::offline_window;

#[::core::prelude::v1::test]
fn merged_display_settings_refresh_open_shell_and_peer_changes_restore_defaults() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().to_path_buf();
    let mut settings = SettingsRuntime::open_in_dir(profile.clone()).unwrap();
    settings.update_settings(|s| {
        s.editor_word_wrap = false;
        s.sftp_show_hidden_files = false;
        s.sftp_default_view_mode = "list".into();
    }).unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, _| {
        assert!(s.show_sftp_tab);
        s.set_active_tab_id(SFTP_TAB_ID.to_owned());
    }));
    let mut vault = VaultRuntime::open_in_dir(profile.clone(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.settings = None;
    payload.raw_settings_json = Some(serde_json::json!({
        "showRecentHosts": false,
        "showOnlyUngroupedHostsInRoot": true,
        "showHostTreeSidebar": false,
        "hostClickBehavior": "select",
        "showSftpTab": false,
        "shellOnlyTabNumberShortcuts": true,
        "editorWordWrap": true,
        "sftpShowHiddenFiles": true,
        "sftpDefaultViewMode": "tree"
    }));
    vault.replace_payload(payload).unwrap();
    ui.update(|_, cx| cx.set_global(VaultSyncApplied(profile.clone())));
    ui.run_until_parked();
    ui.read(|cx| {
        let s = shell.read(cx);
        let prefs = cx.global::<HostListPreferences>();
        assert!(!s.settings_runtime.as_ref().unwrap().settings().show_recent_hosts);
        assert!(!prefs.recent && prefs.only_ungrouped && prefs.select_before_connect);
        assert!(!prefs.show_host_tree_sidebar && prefs.shell_only_tab_numbers);
        assert!(!prefs.show_sftp_tab && !s.show_sftp_tab);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        assert!(s.editor_state.word_wrap);
        assert!(s.sftp_state.default_show_hidden && s.sftp_state.display.default_tree);
    });

    let mut peer = SettingsRuntime::open_in_dir(profile).unwrap();
    peer.update_settings(|s| {
        s.extras.insert("appearancePrefs".into(), serde_json::json!({"removeTopTabsDragArea": true}));
        s.show_recent_hosts = true;
        s.show_only_ungrouped_hosts_in_root = false;
        s.host_click_behavior = "connect".into();
        s.show_host_tree_sidebar = true;
        s.show_sftp_tab = true;
        s.shell_only_tab_number_shortcuts = false;
        s.editor_word_wrap = false;
        s.sftp_show_hidden_files = false;
        s.sftp_default_view_mode = "list".into();
    }).unwrap();
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.last_settings_mtime = None;
        s.sync_settings_from_disk(cx);
    }));
    ui.run_until_parked();
    ui.read(|cx| {
        let s = shell.read(cx);
        let prefs = cx.global::<HostListPreferences>();
        assert!(cx.global::<crate::chrome::top_tabs::RemoveDragArea>().0);
        assert!(prefs.recent && !prefs.only_ungrouped && !prefs.select_before_connect);
        assert!(prefs.show_host_tree_sidebar && !prefs.shell_only_tab_numbers);
        assert!(prefs.show_sftp_tab && s.show_sftp_tab);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        assert!(!s.editor_state.word_wrap);
        assert!(!s.sftp_state.default_show_hidden && !s.sftp_state.display.default_tree);
    });
}

#[::core::prelude::v1::test]
fn cloud_merge_protects_streaming_ai_turn_and_clears_replaced_idle_session() {
    use crate::chrome::side_panel::state::{AiChatMessage, AiMessageRole};

    let root = tempfile::tempdir().unwrap();
    let profile = root.path().to_path_buf();
    let (_app, shell, mut ui) = offline_window(root.path());

    // 1. Streaming AI turn must stay intact when incoming cloud merge arrives (`portable-012`).
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.side_panel_state.ai.active_session_id = "chat-local-stream".into();
            s.side_panel_state.ai.messages.push(AiChatMessage {
                id: "m-1".into(),
                role: AiMessageRole::Assistant,
                content: "partial stream...".into(),
                thinking: None,
                thinking_elapsed_secs: None,
                thinking_expanded: false,
                streaming: true,
                status_text: None,
                error_message: None,
                tool_call: None,
                tool_expanded: false,
                activities: Vec::new(),
                activities_expanded: false,
                token_usage: None,
            });
        })
    });

    let mut vault = VaultRuntime::open_in_dir(profile.clone(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.ai_sessions = Some(vec![serde_json::json!({
        "id": "chat-remote-1",
        "title": "Remote chat",
        "messages": []
    })]);
    vault.replace_payload(payload).unwrap();

    ui.update(|_, cx| cx.set_global(VaultSyncApplied(profile.clone())));
    ui.run_until_parked();

    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.side_panel_state.ai.active_session_id, "chat-local-stream");
        assert_eq!(s.side_panel_state.ai.messages.len(), 1);
        assert!(s.side_panel_state.ai.messages[0].streaming);
        assert!(s.side_panel_state.ai.status_notice.is_some());
    });

    // 2. Once idle, a cloud merge replacing the active session clears stale active session state.
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.side_panel_state.ai.messages[0].streaming = false;
            s.side_panel_state.ai.status_notice = None;
        })
    });
    ui.update(|_, cx| cx.set_global(VaultSyncApplied(profile)));
    ui.run_until_parked();

    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.side_panel_state.ai.active_session_id.is_empty());
        assert!(s.side_panel_state.ai.messages.is_empty());
    });
}

#[::core::prelude::v1::test]
fn settings_window_hosts_external_mcp_approvals_and_respects_close_tab_hotkey_and_accent_picker() {
    use crate::chrome::overlays::{ExternalMcpApprovalDecision, PendingExternalMcpApproval};
    use crate::chrome::settings::{HotkeyScheme, SettingsTab};
    use crate::theme::AccentMode;

    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());

    // Enqueue an External MCP approval on NetcattyShell while detached Settings is open (`settings-007`).
    let (tx, rx) = async_channel::bounded(1);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.pending_external_mcp_approvals.push(PendingExternalMcpApproval {
                id: "settings-mcp-1".into(),
                tool_name: "sftp_write".into(),
                arguments_preview: "/tmp/test".into(),
                target_label: "prod".into(),
                requires_fresh_approval: false,
                respond: tx,
            });
            cx.notify();
        })
    });

    let settings_win = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings_cx = gpui_kit::VisualTestContext::from_window(settings_win, &app);
    settings_cx.run_until_parked();

    // 1. Detached Settings renders ExternalMcpApprovalsHost and resolves ApproveOnce (`settings-007`).
    let approve_btn = settings_cx
        .debug_bounds("ext-mcp-approve-settings-mcp-1")
        .expect("ExternalMcpApprovalsHost must render inside detached Settings window");
    settings_cx.simulate_click(approve_btn.center(), gpui_kit::Modifiers::default());
    settings_cx.run_until_parked();
    assert_eq!(rx.try_recv().unwrap(), ExternalMcpApprovalDecision::ApproveOnce);

    // 2. Custom accent color renders interactive color picker trigger (`settings-161`).
    let _ = settings_cx.cx.update_window(settings_win, |root, _, cx| {
        let root = root.downcast::<gpui_kit::base::Root>().expect("settings window root");
        let view = root
            .read(cx)
            .view()
            .clone()
            .downcast::<crate::chrome::settings::SettingsWindowView>()
            .expect("settings view");
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Appearance;
            view.appearance.update(cx, |store, cx| {
                store.set_accent_mode(AccentMode::Custom, cx);
            });
            view.state.hotkey_scheme = HotkeyScheme::Disabled;
            cx.notify();
        });
    });
    settings_cx.run_until_parked();
    assert!(
        settings_cx.debug_bounds("appearance-custom-accent-picker").is_some(),
        "interactive custom accent color picker should render in Custom accent mode"
    );

    // 3. Ctrl+W (or Cmd+W on macOS) does NOT close Settings when hotkey_scheme is Disabled (`settings-005`).
    let close_key = if cfg!(target_os = "macos") { "cmd-w" } else { "ctrl-w" };
    settings_cx.simulate_keystrokes(close_key);
    settings_cx.run_until_parked();
    assert!(
        ui.read(|cx| shell.read(cx).settings_window(cx).is_some()),
        "Settings window must stay open when hotkeyScheme is Disabled"
    );
}

#[cfg(target_os = "macos")]
#[path = "sync_refresh_tests/protective_restore.rs"]
mod protective_restore;
