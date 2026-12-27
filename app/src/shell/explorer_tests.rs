use super::*;
use crate::shell::ui_test_support::{offline_window, scroll_click};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn explorer_system_toggle_uses_isolated_menu() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            crate::explorer::test_menu(root.path(), cx);
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(980.), px(720.)));
    scroll_click(&mut ui, "settings-tab-system");
    for value in [true, false] {
        scroll_click(&mut ui, "sys-explorer-context-menu");
        assert_eq!(ui.read(crate::explorer::enabled), Some(value));
        let data =
            std::fs::read(root.path().join("explorer-context-menu-preferences.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&data).unwrap()["enabled"],
            value
        );
    }
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn explorer_app_lock_and_local_terminal_cwd() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Test & 目录");
    std::fs::create_dir(&dir).unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|settings| {
                    settings.terminal_settings.local_shell = "/usr/bin/true".into();
                    settings.terminal_settings.local_start_dir =
                        root.path().to_string_lossy().into_owned();
                })
                .unwrap();
            let requests = [crate::explorer::requests::Request {
                path: Some(dir.clone()),
                shell: None,
            }];
            let count = s.tabs.len();
            s.app_locked = true;
            assert!(!s.open_explorer_requests(&requests, cx));
            assert_eq!(s.tabs.len(), count);
            s.app_locked = false;
            assert!(s.open_explorer_requests(&requests, cx));
            assert_eq!(s.tabs.len(), count + 1);
            let id = format!("sess-{}", s.active_tab_id);
            let Some(crate::runtime::terminal_runtime::TerminalLaunchSpec::Local(config)) =
                s.workspace_controller.sessions.session_launch_spec(&id)
            else {
                panic!("missing local terminal")
            };
            assert_eq!(config.cwd.as_deref(), Some(dir.as_path()));
            assert_eq!(config.program.as_deref(), Some("/usr/bin/true"));
            assert!(config.startup_command.is_none());
            assert_eq!(
                s.local_sessions[&s.active_tab_id]
                    .local_start_dir
                    .as_deref(),
                dir.to_str()
            );
        })
    });
    app.quit();
}
