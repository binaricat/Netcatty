//! Capture the real settings window in an isolated profile with Metal, without
//! opening the user's profile or requiring macOS screen recording permission.
use super::*;
use crate::chrome::settings::{AiSubTab, HotkeyScheme, SettingsTab, SettingsWindowView};
use gpui_kit::{test::TestWindowExt, HeadlessAppContext};

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_SETTINGS_CAPTURE to an output directory on macOS"]
fn settings_parity_capture() {
    let out = std::path::PathBuf::from(std::env::var_os("NETCATTY_SETTINGS_CAPTURE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let page = std::env::var("NETCATTY_CAPTURE_PAGE").unwrap_or_default();
    let extras = page == "shortcuts-extra";
    let arabic = page == "ar-all";
    let review = matches!(page.as_str(), "review-light" | "review-dark");
    let dark = page == "review-dark";
    let locale = if arabic { "ar" } else if dark { "zh-CN" } else { "en" };
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, view) = app.update(|cx| {
        cx.set_global(ui_test_support::OfflineHome(root.to_owned()));
        cx.set_global(
            crate::chrome::side_panel::ai_chat::codex_model::FixtureHome(root.join("codex")),
        );
        cx.set_global(
            crate::chrome::side_panel::ai_chat::agent_discovery::FixtureDirectory(
                root.join("agents"),
            ),
        );
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        netcatty_ui::init_markdown_editor(cx);
        UiInputRegistry::init(cx);
        ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        cx.set_reduce_motion(true);
        let appearance = crate::theme::init_appearance(cx);
        if arabic || review {
            let mut initial = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
            initial.update_settings(|s| s.ui_language = locale.into()).unwrap();
        }
        if extras {
            let mut initial = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
            initial.update_settings(|s| {
                s.extras.insert("hotkeyScheme".into(), "pc".into());
                s.custom_key_bindings = serde_json::from_value(serde_json::json!({
                    "next-tab": {"extra": [{"pc":"Alt + F"}]}
                })).unwrap();
            }).unwrap();
        }
        let settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        if arabic || review {
            crate::chrome::settings::hydrate_appearance_from_runtime(&appearance, &settings, cx);
            assert_eq!(netcatty_ui::i18n::Messages::current(cx).locale(), locale);
        }
        let vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
        let (main, shell) = gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx))
        })
        .unwrap();
        main.update(cx, |_, w, cx| {
            shell.update(cx, |s, cx| s.open_settings(w, cx))
        })
        .unwrap();
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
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
        (handle, view)
    });
    if review {
        app.update_window(handle, |_, w, cx| {
            let theme = if dark {
                crate::theme::ThemeModePreference::Dark
            } else {
                crate::theme::ThemeModePreference::Light
            };
            view.read(cx).appearance.clone().update(cx, |store, cx| store.set_theme_mode(theme, cx));
            w.resize(gpui_kit::size(px(if dark { 800. } else { 980. }), px(680.)));
            w.bounds_changed(cx);
        }).unwrap();
        app.run_until_parked();
    }
    for (name, tab, sub) in [
        ("plugins", SettingsTab::Plugins, AiSubTab::Providers),
        ("storage-css", SettingsTab::Appearance, AiSubTab::Providers),
        ("storage-logs", SettingsTab::System, AiSubTab::Providers),
        ("storage-temp", SettingsTab::System, AiSubTab::Providers),
        ("storage-download", SettingsTab::Sftp, AiSubTab::Providers),
        ("application", SettingsTab::Application, AiSubTab::Providers),
        ("system", SettingsTab::System, AiSubTab::Providers),
        ("recordings", SettingsTab::System, AiSubTab::Providers),
        ("restore", SettingsTab::System, AiSubTab::Providers),
        ("protocols", SettingsTab::System, AiSubTab::Providers),
        ("ssh-debug", SettingsTab::System, AiSubTab::Providers),
        ("theme-picker", SettingsTab::Terminal, AiSubTab::Providers),
        ("search-open", SettingsTab::Application, AiSubTab::Providers),
        ("search-proxy", SettingsTab::Application, AiSubTab::Providers),
        ("search-empty", SettingsTab::Application, AiSubTab::Providers),
        ("search-pinyin", SettingsTab::Application, AiSubTab::Providers),
        ("sync", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-setup", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-backups", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-list", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-retention", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-return", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-cloud-providers", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-cloud-history", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-cloud-preview", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-cloud-status", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("sync-cloud-conflict", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("ai", SettingsTab::Ai, AiSubTab::Providers),
        ("codex", SettingsTab::Ai, AiSubTab::Agents),
        ("codex-questions", SettingsTab::Ai, AiSubTab::Agents),
        ("agents", SettingsTab::Ai, AiSubTab::Agents),
        ("agents-list", SettingsTab::Ai, AiSubTab::Agents),
        ("agents-cursor", SettingsTab::Ai, AiSubTab::Agents),
        ("agents-cli", SettingsTab::Ai, AiSubTab::Agents),
        ("agents-claude", SettingsTab::Ai, AiSubTab::Agents),
        ("safety", SettingsTab::Ai, AiSubTab::Safety),
        ("safety-list", SettingsTab::Ai, AiSubTab::Safety),
        ("safety-invalid", SettingsTab::Ai, AiSubTab::Safety),
        ("safety-end", SettingsTab::Ai, AiSubTab::Safety),
        ("web", SettingsTab::Ai, AiSubTab::Search),
        ("web-menu", SettingsTab::Ai, AiSubTab::Search),
        ("web-searxng", SettingsTab::Ai, AiSubTab::Search),
        ("provider", SettingsTab::Ai, AiSubTab::Providers),
        ("provider-local", SettingsTab::Ai, AiSubTab::Providers),
        ("provider-empty", SettingsTab::Ai, AiSubTab::Providers),
        ("provider-form", SettingsTab::Ai, AiSubTab::Providers),
        ("provider-headers", SettingsTab::Ai, AiSubTab::Providers),
        ("provider-invalid", SettingsTab::Ai, AiSubTab::Providers),
        ("provider-advanced", SettingsTab::Ai, AiSubTab::Providers),
        ("tools", SettingsTab::Ai, AiSubTab::Tools),
        ("behavior", SettingsTab::Ai, AiSubTab::Tools),
        ("http", SettingsTab::Ai, AiSubTab::Tools),
        ("tools-center", SettingsTab::Ai, AiSubTab::Tools),
        ("clients", SettingsTab::Ai, AiSubTab::Tools),
        ("chat-storage", SettingsTab::Ai, AiSubTab::Tools),
        ("messages", SettingsTab::Ai, AiSubTab::Tools),
        ("messages-form", SettingsTab::Ai, AiSubTab::Tools),
        ("privacy", SettingsTab::Ai, AiSubTab::Tools),
        ("prompt", SettingsTab::Ai, AiSubTab::Tools),
        ("skill-unavailable", SettingsTab::Ai, AiSubTab::Tools),
        ("sftp", SettingsTab::Sftp, AiSubTab::Providers),
        ("sftp-editor", SettingsTab::Sftp, AiSubTab::Providers),
        ("sftp-associations", SettingsTab::Sftp, AiSubTab::Providers),
        ("sftp-rules", SettingsTab::Sftp, AiSubTab::Providers),
        ("terminal", SettingsTab::Terminal, AiSubTab::Providers),
        ("scrollback", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-actions", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-paste", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-links", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-images", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-reconnect", SettingsTab::Terminal, AiSubTab::Providers),
        ("completion", SettingsTab::Terminal, AiSubTab::Providers),
        ("completion-off", SettingsTab::Terminal, AiSubTab::Providers),
        ("local-shell", SettingsTab::Terminal, AiSubTab::Providers),
        ("local-shell-dialog", SettingsTab::Terminal, AiSubTab::Providers),
        ("local-shell-args", SettingsTab::Terminal, AiSubTab::Providers),
        ("local-shell-saved", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-stats", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-stats-hidden", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-manager", SettingsTab::Terminal, AiSubTab::Providers),
        ("term-hibernate", SettingsTab::Terminal, AiSubTab::Providers),
        ("appearance", SettingsTab::Appearance, AiSubTab::Providers),
        ("shortcuts", SettingsTab::Shortcuts, AiSubTab::Providers),
        ("shortcuts-pc", SettingsTab::Shortcuts, AiSubTab::Providers),
        (
            "shortcuts-disabled",
            SettingsTab::Shortcuts,
            AiSubTab::Providers,
        ),
        (
            "appearance-dark",
            SettingsTab::Appearance,
            AiSubTab::Providers,
        ),
        ("reset-panel", SettingsTab::SyncCloud, AiSubTab::Providers),
        ("reset-dialog", SettingsTab::SyncCloud, AiSubTab::Providers),
    ] {
        if name == "theme-picker" && page != name { continue; }
        if review {
            if !matches!(name, "application" | "plugins" | "system" | "appearance" | "terminal"
                | "shortcuts" | "ai" | "sftp" | "sync-cloud-providers" | "sync-cloud-status"
                | "provider-invalid" | "safety-invalid" | "storage-logs" | "storage-temp"
                | "storage-css" | "storage-download" | "search-empty" | "sftp-rules") { continue; }
        } else if name.starts_with("storage-") || name == "plugins" {
            continue;
        }
        if !review && name.starts_with("sync-cloud-") && !std::env::var("NETCATTY_CAPTURE_PAGE").is_ok_and(|page|page.starts_with("sync-cloud-")) { continue; }
        if !review && std::env::var("NETCATTY_CAPTURE_PAGE").is_ok_and(|page| {
            if extras { return name != "shortcuts-pc"; }
            if arabic { return !matches!(name, "application" | "appearance" | "system"); }
            page != name && !page.strip_suffix("-all").is_some_and(|prefix| name.starts_with(prefix))
        }) {continue;}
        app.update(|cx| {
            view.update(cx, |v, cx| {
                if review {
                    v.capture_tab_top(tab, cx);
                } else {
                    v.active_tab = tab;
                }
                if name == "theme-picker" {
                    v.appearance.update(cx, |store, cx| store.set_follow_app_terminal_theme(false, cx));
                    v.state.terminal_theme_filter = crate::chrome::settings::TerminalThemeFilter::Dark;
                    v.state.terminal_theme_picker_open = true;
                }
                v.state.sync_setup_open = name == "sync-setup";
                v.state.sync_backup_history_open = matches!(name, "sync-backups" | "sync-list" | "sync-retention" | "sync-return");
                v.state.sync_backup_retention_open = false;
                // Match the isolated Electron bridge without a system keychain.
                v.state.backup_encryption_available = name != "sync-backups" && !name.starts_with("reset-");
                if matches!(name, "sync-list" | "sync-cloud-status" | "sync-return") {
                    use netcatty_domain::models::{BackupVersions, VaultBackupInfo};
                    v.state.sync_backups = vec![VaultBackupInfo {
                        file_digest: [0; 32],
                        versions: BackupVersions {
                            sync_data_version: Some(12),
                            source_app_version: Some("1.0.0".into()),
                            target_app_version: Some("1.1.0".into()),
                        },
                        path: root.join("fixture"),
                        label: "fixture".into(),
                        created_at_ms: 1741093506000,
                        reason: "app_version_change".into(),
                        bytes: 0,
                        host_count: 4,
                        key_count: 2,
                        snippet_count: 1,
                        note_count: 3,
                        ai_session_count: 1,
                        setting_count: 5,
                        identity_count: 0,
                        port_forward_count: 0,
                    }];
                }
                if name == "sync-return" {
                    v.state.sync_backups = vec![v.state.sync_backups[0].clone(); 12];
                }
                if name.starts_with("sync-cloud-") { sync_cloud_capture::set(v,name); }
                v.state.ai_sub_tab = sub;
                match name {
                    "skill-unavailable" => v.state.ai_tool_integration_mode = "Built-in Only",
                    "shortcuts-pc" => v.state.hotkey_scheme = HotkeyScheme::Pc,
                    "shortcuts-disabled" => v.state.hotkey_scheme = HotkeyScheme::Disabled,
                    "appearance-dark" => v.appearance.update(cx, |store, cx| {
                        store.set_theme_mode(crate::theme::ThemeModePreference::Dark, cx)
                    }),
                    _ => {}
                }
                cx.notify();
            })
        });
        let tool_button = match name {
            "prompt" | "skill-unavailable" => Some("ai-mcp-guidance"),
            "behavior" => Some("ai-configure-behavior"),
            "http" | "tools-center" => Some("ai-configure-http"),
            "clients" => Some("ai-configure-clients"),
            "chat-storage" => Some("ai-chat-history-storage-usage"),
            "privacy" => Some("ai-privacy-configure"),
            _ => None,
        };
        app.update_window(handle, |_, w, cx| {
            if name.starts_with("term-") && name != "term-actions" {
                // Electron opens the first target immediately after clicking the
                // Terminal tab. Later switch/select targets follow keyboard input.
                w.press("tab", cx);
            }
            view.update(cx, |v, cx| {
                if name.starts_with("completion") || name.starts_with("local-shell") { v.capture_without_shell_probe(); }
                if name.starts_with("agents") || name.starts_with("codex") { v.capture_agents(name); }
                if name.starts_with("safety") { v.capture_safety(name,w,cx); }
                if name.starts_with("messages") { v.capture_quick_messages(name=="messages-form",w,cx); }
                if name.starts_with("web") { v.capture_web_search(name,w,cx); }
                if let Some(anchor) = match name {
                    n if n.starts_with("local-shell") => Some("terminal-local-shell"),
                    "completion" | "completion-off" => {
                        v.state.terminal_autocomplete=name=="completion";
                        Some("terminal-workspace-focus-style")
                    }
                    "storage-css" => Some("appearance-custom-css"),
                    "storage-logs" => Some("system-crash-logs"),
                    "storage-temp" => Some("system-temp-directory"),
                    "storage-download" => Some("sftp-default-download-directory"),
                    "scrollback" => Some("terminal-scrollback-rows"),
                    "term-actions" => Some("terminal-context-chips"),
                    "term-paste" => Some("terminal-confirm-multiline-paste-min-lines"),
                    "term-links" => Some("terminal-osc52-clipboard"),
                    "term-images" => {
                        v.state.hibernate_hidden_tabs = true;
                        v.state.terminal_inline_images.enabled = true;
                        Some("terminal-inline-images-enabled")
                    }
                    "term-reconnect" => Some("terminal-ssh-auto-reconnect-interval"),
                    "term-manager" => Some("terminal-system-manager-process-refresh-interval"),
                    "term-stats" | "term-stats-hidden" => {
                        v.state.terminal_show_host_info_bar = name == "term-stats";
                        v.state.terminal_server_stats = name == "term-stats";
                        Some("terminal-host-info-bar-show")
                    }
                    "term-hibernate" => {
                        v.state.hibernate_hidden_tabs = true;
                        Some("terminal-hibernate-hidden-tabs")
                    }
                    _ => None,
                } {
                    v.capture_search_target(anchor, w, cx);
                }
                if name == "recordings" {
                    v.capture_search_target("system-remote-desktop-recordings-auto", w, cx);
                }
                if name == "restore" {
                    v.capture_search_target("system-startup-landing", w, cx);
                }
                if name == "protocols" {
                    v.capture_search_target("system-ssh-deep-link", w, cx);
                }
                if name == "ssh-debug" {
                    v.capture_search_target("system-ssh-debug-logs", w, cx);
                }
                if name.starts_with("reset-") {
                    if !v.state.sync_master_key_unlocked {
                        v.sync_runtime.try_lock().unwrap()
                            .unlock_master_key("isolated test fixture").unwrap();
                    }
                    v.capture_search_target("sync-clear-local", w, cx);
                    v.capture_unavailable_backup_store();
                }
                if name == "sync-retention" {
                    v.open_backup_retention(w, cx);
                    assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), "settings.sync.backup_retention", cx), "20");
                }
                if name.starts_with("search-") {
                    v.open_sidebar_search(w, cx);
                    let query = match name {
                        "search-proxy" => "代理",
                        "search-empty" => "zz__nosuchsetting__zz",
                        "search-pinyin" => "yingyongsuo",
                        _ => "",
                    };
                    UiInputRegistry::set_value("settings.sidebar.search", query, w, cx);
                } else if v.search_expanded {
                    v.collapse_search(w,cx);
                }
                match name {
                    "behavior" => v.capture_search_target("ai-external-mcp-behavior", w, cx),
                    "http" | "tools-center" => v.capture_search_target("ai-external-mcp-http", w, cx),
                    "privacy" => v.capture_search_target("ai-privacy", w, cx),
                    "clients" => v.capture_search_target("ai-external-mcp-client-configuration", w, cx),
                    "sftp-editor" => v.capture_search_target("external-editor-default", w, cx),
                    "sftp-associations" => v.capture_search_target("sftp-file-associations-list", w, cx),
                    "sftp-rules" => {
                        use crate::chrome::settings::LocalSftpAssociation;
                        v.state.sftp_default_opener = "System Application";
                        v.state.sftp_default_app_path = Some("/Applications/Example Editor.app".into());
                        v.state.sftp_associations = [
                            ("yaml", "Built-in Editor"),
                            ("log", "/Applications/Example Editor.app"),
                            ("file", "Built-in Editor"),
                        ].map(|(ext, opener)| LocalSftpAssociation {
                            extension: ext.into(), opener: opener.into(),
                        }).into();
                        v.capture_search_target("sftp-file-associations-list", w, cx);
                    }
                    _ => {}
                }
                if matches!(name, "provider-form" | "provider-headers" | "provider-invalid" | "provider-advanced") {
                    v.capture_provider_editor(name != "provider-form", w, cx);
                } else if name.starts_with("provider") {
                    v.capture_provider_picker(match name {
                        "provider-local" => "本地与自定义",
                        "provider-empty" => "xxxzzzz",
                        _ => "",
                    }, w, cx);
                }
                v.capture_mcp_dialog(if tool_button.is_some() { "" } else { name }, w, cx);
                cx.notify();
            })
        }).unwrap();
        for _ in 0..4 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        if let Some(button) = tool_button {
            app.update_window(handle, |_, w, cx| {
                let y = w.find(button).bounds().center().y;
                view.update(cx, |v, cx| {
                    v.highlighted_anchor_id = None;
                    v.center_tool_capture(y);
                    cx.notify();
                });
                w.render_frame(cx);
                if name != "tools-center" { w.click(button, cx); }
                if name == "skill-unavailable" {
                    // Keep the real opener interaction, then force the missing-file result
                    // independently of the speed of the local filesystem.
                    view.update(cx, |v, cx| v.capture_mcp_dialog(name, w, cx));
                }
                if name == "chat-storage" {
                    use gpui_kit::{InputEvent, MouseMoveEvent};
                    w.dispatch_event(MouseMoveEvent {
                        position: point(px(7.), px(6.)),
                        ..Default::default()
                    }.to_platform_input(), cx);
                }
            }).unwrap();
            for _ in 0..4 {
                app.run_until_parked();
                app.update_window(handle, |_, w, cx| {
                    w.simulate_next_frame(cx);
                    w.render_frame(cx);
                }).unwrap();
            }
        } else if name.starts_with("storage-") || name.starts_with("messages") || name.starts_with("sftp-") || name.starts_with("reset-") || matches!(name, "ssh-debug" | "protocols" | "restore" | "recordings") {
            app.update_window(handle, |_, w, cx| {
                view.update(cx, |v, cx| {
                    v.highlighted_anchor_id = None;
                    if name == "reset-dialog" { v.ask_clear_local(cx); }
                    cx.notify();
                });
                w.render_frame(cx);
            }).unwrap();
        }
        if name == "provider-invalid" {
            app.update_window(handle, |_, w, cx| {
                UiInputRegistry::set_value("settings.ai.provider.hdr.0.name", "Content-Length", w, cx);
                w.render_frame(cx);
                w.render_frame(cx);
                assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), "settings.ai.provider.hdr.0.name", cx), "Content-Length");
            }).unwrap();
        }
        if name == "provider-advanced" {
            app.update_window(handle, |_, w, cx| {
                view.update(cx, |v, cx| v.capture_provider_end(-w.viewport_size().height * 3., cx));
                w.render_frame(cx);
                w.click("ai-provider-adv-toggle", cx);
                w.render_frame(cx);
            }).unwrap();
            app.run_until_parked();
        }
        if matches!(name, "provider-headers" | "provider-invalid" | "provider-advanced") {
            app.update_window(handle, |_, w, cx| {
                // First reveal the off-screen button so GPUI registers its bounds.
                view.update(cx, |v, cx| v.capture_provider_end(-w.viewport_size().height * 3., cx));
                w.render_frame(cx);
                // Invalid headers disable Save and Test. Cancel is on the same baseline.
                let delta = w.viewport_size().height - w.find("ai-provider-cancel").bounds().bottom();
                view.update(cx, |v, cx| v.capture_provider_end(delta, cx));
                w.render_frame(cx);
                if name == "provider-invalid" {
                    assert!(w.find("ai-provider-form-error").bounds().size.height > px(0.));
                }
            }).unwrap();
        }
        if matches!(name, "messages" | "messages-form") {
            app.update_window(handle, |_, w, _| {
                let mut mismatches = Vec::new();
                let mut check = |id: &'static str, y: f32, width: f32| {
                    let bounds = w.find(id).bounds();
                    eprintln!("layout {id}: {bounds:?}");
                    if (bounds.top() - px(y)).abs() > px(2.) || (bounds.size.width - px(width)).abs() > px(2.) {
                        mismatches.push((id, bounds));
                    }
                };
                if name == "messages" {
                    check("ai-naming-input", 184., 664.);
                    check("ai-naming-save", 310., 80.);
                    check("ai-user-skills-reload", 383., 142.);
                    check("ai-user-skills-open", 383., 159.);
                    check("quick-add", 553., 132.);
                } else {
                    check("quick-add", 179., 132.);
                    check("quick-save", 626., 52.);
                    check("quick-cancel", 626., 54.);
                }
                assert!(mismatches.is_empty(), "{mismatches:?}");
            }).unwrap();
        }
        if name == "sync-return" {
            app.update_window(handle, |_, w, cx| {
                let scroll = view.read(cx).backup_controls.scroll.clone();
                assert!(scroll.max_offset().y > px(246.));
                scroll.set_offset(point(px(0.), px(-246.)));
                w.render_frame(cx);
                let title = view.read(cx).backup_controls.title.clone();
                w.focus(&title, cx);
                for _ in 0..3 { w.press("tab", cx); }
                assert!(view.read(cx).backup_controls.edit.is_focused(w));
                w.press("enter", cx);
                w.render_frame(cx);
                assert!(view.read(cx).state.sync_backup_retention_open);
                w.press("escape", cx);
                w.render_frame(cx);
                w.render_frame(cx);
                let controls = &view.read(cx).backup_controls;
                assert!(controls.edit.is_focused(w));
                assert_eq!(scroll.offset().y, px(-246.));
            }).unwrap();
        }
        if name.starts_with("local-shell"){
            app.update_window(handle, |_,w,cx|{
                view.update(cx,|v,cx|v.capture_shell(name,w,cx));
                w.render_frame(cx);
                w.render_frame(cx);
            }).unwrap();
        }
        if name == "scrollback" {
            app.update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                assert!(view.read(cx).scrollback_field.focus_handle(cx).is_focused(w));
            }).unwrap();
        }
        if name == "theme-picker" {
            app.update_window(handle, |_, w, _| {
                assert!(w.find("terminal-theme-cancel").bounds().size.height > px(0.));
            }).unwrap();
        }
        let image = app.capture_screenshot(handle).unwrap();
        assert!(image.pixels().any(|p| p != image.get_pixel(0, 0)));
        let prefix = if arabic { "g-ar" } else { "g" };
        if extras {
            image.save(out.join("g-extra.png")).unwrap();
            let positions = |w: &mut gpui_kit::Window| {
                ["shortcut-pill-next-tab", "shortcut-extra-next-tab-0", "shortcut-pill-prev-tab"]
                    .map(|id| w.find(id).bounds())
            };
            let before = app.update_window(handle, |_, w, _| positions(w)).unwrap();
            for (id, state) in [("shortcut-pill-switch-tab-1-9", "record"), ("shortcut-extra-next-tab-0", "editing")] {
                app.update_window(handle, |_, w, cx| {
                    w.click(id, cx);
                    w.render_frame(cx);
                }).unwrap();
                app.run_until_parked();
                app.update_window(handle, |_, w, cx| {
                    w.render_frame(cx);
                    let rows = positions(w);
                    eprintln!("SHORTCUT {state} {rows:?}");
                    for (row, old) in rows.into_iter().zip(before) {
                        assert_eq!(row.top(), old.top(), "recording must not push subsequent rows down");
                    }
                    assert_eq!(rows[1].right() - rows[0].right(), px(56.));
                }).unwrap();
                app.capture_screenshot(handle).unwrap().save(out.join(format!("g-{state}.png"))).unwrap();
            }
            continue;
        }
        image.save(out.join(format!("{prefix}-{name}.png"))).unwrap();
        if name == "storage-css" {
            app.update_window(handle, |_, w, cx| {
                w.click("appearance-css-help", cx);
                w.render_frame(cx);
            }).unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                assert!(w.find("appearance-css-guide").bounds().size.height > px(120.));
            }).unwrap();
            app.capture_screenshot(handle).unwrap().save(out.join("g-css-guide.png")).unwrap();
            app.update_window(handle, |_, w, cx| {
                w.press("escape", cx);
                w.render_frame(cx);
            }).unwrap();
        }
        if name == "http" && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("http") {
            app.update_window(handle, |_, w, cx| {
                use gpui_kit::{InputEvent, MouseMoveEvent};
                w.dispatch_event(MouseMoveEvent {
                    position: point(px(450.), px(220.)),
                    ..Default::default()
                }.to_platform_input(), cx);
                for key in ["tab", "tab", "tab", "enter"] {
                    w.press(key, cx);
                    w.render_frame(cx);
                }
                assert!(view.read(cx).mcp_focus.http_controls.details.is_focused(w));
                w.render_frame(cx);
                view.read(cx).scroll_http_to_end();
                w.render_frame(cx);
                w.render_frame(cx);
            }).unwrap();
            app.capture_screenshot(handle).unwrap().save(out.join("g-http-details.png")).unwrap();
        }
        #[cfg(unix)]
        if name == "clients" && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("clients") {
            app.update_window(handle, |_, w, cx| {
                view.update(cx, |v, _| v.capture_client_example());
                for k in ["tab", "tab", "enter", "tab", "tab", "tab", "enter"] {
                    w.press(k, cx);
                    w.render_frame(cx);
                }
                w.render_frame(cx);
                assert!(view.read(cx).mcp_focus.client_controls.details.is_focused(w));
            }).unwrap();
            app.capture_screenshot(handle).unwrap().save(out.join("g-clients-expanded.png")).unwrap();
        }
        if name == "prompt" && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("prompt") {
            app.update_window(handle, |_, w, cx| {
                assert!(view.read(cx).mcp_focus.copy_guide.is_focused(w));
                for key in ["tab", "tab", "tab", "shift-tab"] {
                    w.press(key, cx);
                    w.render_frame(cx);
                }
                assert!(view.read(cx).mcp_focus.dismiss_guide.is_focused(w));
                w.resize(gpui_kit::size(px(540.), px(440.)));
                w.bounds_changed(cx);
            }).unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                assert_eq!(w.viewport_size(), gpui_kit::size(px(540.), px(440.)));
            }).unwrap();
            app.capture_screenshot(handle).unwrap().save(out.join("g-prompt-narrow.png")).unwrap();
        }
        if name == "privacy" && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("privacy") {
            app.update_window(handle, |_, w, cx| {
                UiInputRegistry::focus("settings.ai.privacy.patterns", w, cx);
                w.resize(gpui_kit::size(px(980.), px(480.)));
                w.bounds_changed(cx);
            }).unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                assert_eq!(w.viewport_size().height, px(480.));
                for key in ["shift-tab", "shift-tab", "shift-tab", "tab", "tab", "tab"] {
                    w.press(key, cx);
                    w.render_frame(cx);
                }
                let state = UiInputRegistry::ensure_textarea("settings.ai.privacy.patterns", "", "", w, cx);
                assert!(state.read(cx).focus_handle(cx).is_focused(w));
            }).unwrap();
            let short = app.capture_screenshot(handle).unwrap();
            // Electron measured the focused 62px textarea at y=220.75. Check
            // both horizontal edges with real fonts, away from the text/caret.
            let scale = short.width() as f32 / 980.;
            for edge in [220.75, 281.75] {
                let y = (edge * scale).round() as u32;
                assert!((y-3..=y+3).any(|row| {
                    let [r, _, b, _] = short.get_pixel((480. * scale) as u32, row).0;
                    b.saturating_sub(r) > 100
                }), "missing focus border at y={edge}");
            }
            short.save(out.join("g-privacy-short.png")).unwrap();
        }
        if name.starts_with("provider") {
            app.update_window(handle, |_, w, cx| {
                view.update(cx, |v, cx| v.close_provider_picker(w, cx));
            }).unwrap();
        }
    }
}

#[::core::prelude::v1::test]
fn appearance_and_shortcut_controls_persist_across_scheme_changes() {
    use ui_test_support::{click, offline_window, scroll_click};
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let read = || SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
    let (app, shell, mut main) = offline_window(root);
    let settings = main.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(window, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-appearance");
    scroll_click(&mut ui, "opacity-preset-85");
    assert_eq!(read().settings().window_opacity, 0.85);
    scroll_click(&mut ui, "appearance-theme-mode-seg-dark");
    assert_eq!(
        main.update(|_, cx| shell.read(cx).appearance.read(cx).theme_mode),
        crate::theme::ThemeModePreference::Dark
    );
    scroll_click(&mut ui, "appearance-theme-mode-seg-light");
    assert_eq!(read().settings().window_opacity, 0.85);
    click(&mut ui, "settings-tab-shortcuts");
    let before = read().settings().shell_only_tab_number_shortcuts;
    scroll_click(&mut ui, "shortcuts-shell-only-nums");
    assert_eq!(read().settings().shell_only_tab_number_shortcuts, !before);
    scroll_click(&mut ui, "shortcuts-scheme");
    click(&mut ui, "shortcuts-scheme-popover-option-2");
    let next = ui.debug_bounds("shortcut-pill-next-tab").unwrap();
    let prev = ui.debug_bounds("shortcut-pill-prev-tab").unwrap();
    assert_eq!(next.size.height, px(26.));
    assert_eq!(prev.origin.y - next.origin.y, px(43.));
    scroll_click(&mut ui, "shortcut-pill-next-tab");
    ui.simulate_keystrokes("ctrl-f8");
    ui.update(|w, cx| w.render_frame(cx));
    let disk = read();
    assert_eq!(disk.settings().extras["hotkeyScheme"], "pc");
    assert!(disk
        .settings()
        .custom_key_bindings
        .get("next-tab")
        .unwrap()
        .pc
        .as_deref()
        .unwrap()
        .to_ascii_lowercase()
        .contains("f8"));
    scroll_click(&mut ui, "shortcuts-scheme");
    click(&mut ui, "shortcuts-scheme-popover-option-0");
    assert!(ui.debug_bounds("shortcut-pill-next-tab").is_none());
    assert_eq!(read().settings().extras["hotkeyScheme"], "disabled");
    scroll_click(&mut ui, "shortcuts-scheme");
    click(&mut ui, "shortcuts-scheme-popover-option-2");
    scroll_click(&mut ui, "shortcut-reset-next-tab");
    let disk = read();
    assert!(disk
        .settings()
        .custom_key_bindings
        .get("next-tab")
        .is_none_or(|x| x.pc.is_none()));
    app.quit();
}

#[path="sync_cloud_capture.rs"]
mod sync_cloud_capture;

#[::core::prelude::v1::test]
fn settings_arabic_title_tracks_language_and_keeps_tabs_on_left() {
    use ui_test_support::{click, offline_window, scroll_click};
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let (app, shell, mut main) = offline_window(root);
    let handle = main.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(window, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-appearance");
    for locale in ["ar", "en"] {
        scroll_click(&mut ui, "appearance-language");
        click(&mut ui, if locale == "ar" { "appearance-language-popover-option-5" }
            else { "appearance-language-popover-option-0" });
        ui.update(|w,cx| w.render_frame(cx));
        let title = ui.debug_bounds("settings-localized-title").unwrap();
        let nav = ui.debug_bounds("settings-tab-appearance").unwrap();
        let pane = ui.debug_bounds("settings-scroll-pane").unwrap();
        assert!(nav.right() <= pane.left());
        assert_eq!(title.center().x > pane.center().x, locale == "ar");
        let saved = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        assert_eq!(saved.settings().ui_language, locale);
        assert_eq!(ui.read(|cx| netcatty_ui::i18n::Messages::current(cx).locale()), locale);
    }
}
