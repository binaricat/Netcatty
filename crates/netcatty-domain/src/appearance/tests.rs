use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::models::{BuiltInHostProtocol, Host, HostAuthMethod, HostProtocol, SftpBookmark};
use crate::workspace::{SplitDirection, Workspace, WorkspaceNode, WorkspaceViewMode};

fn snow_theme() -> TerminalTheme {
    TerminalTheme {
        id: "ui-snow".into(),
        name: "Snow".into(),
        theme_type: TerminalThemeType::Light,
        is_custom: None,
        colors: TerminalThemeColors {
            background: "#f1f4f8".into(),
            foreground: "#24292f".into(),
            foreground_intense: None,
            cursor: "#0969da".into(),
            selection: "#add6ff".into(),
            black: "#24292f".into(),
            red: "#cf222e".into(),
            green: "#116329".into(),
            yellow: "#9a6700".into(),
            blue: "#0969da".into(),
            magenta: "#8250df".into(),
            cyan: "#0e7574".into(),
            white: "#6e7781".into(),
            bright_black: "#57606a".into(),
            bright_red: "#a40e26".into(),
            bright_green: "#1a7f37".into(),
            bright_yellow: "#7d4e00".into(),
            bright_blue: "#218bff".into(),
            bright_magenta: "#a475f9".into(),
            bright_cyan: "#0c7875".into(),
            bright_white: "#8c959f".into(),
        },
    }
}

fn make_theme(id: &str, theme_type: TerminalThemeType) -> TerminalTheme {
    let is_dark = theme_type.is_dark();
    TerminalTheme {
        id: id.into(),
        name: id.into(),
        theme_type,
        is_custom: None,
        colors: TerminalThemeColors {
            background: if is_dark { "#111111" } else { "#eeeeee" }.into(),
            foreground: if is_dark { "#eeeeee" } else { "#111111" }.into(),
            foreground_intense: None,
            cursor: "#22aaff".into(),
            selection: "#22aaff44".into(),
            black: "#000000".into(),
            red: "#ff0000".into(),
            green: "#00ff00".into(),
            yellow: "#ffff00".into(),
            blue: "#0000ff".into(),
            magenta: "#ff00ff".into(),
            cyan: "#00ffff".into(),
            white: "#ffffff".into(),
            bright_black: "#000000".into(),
            bright_red: "#ff0000".into(),
            bright_green: "#00ff00".into(),
            bright_yellow: "#ffff00".into(),
            bright_blue: "#0000ff".into(),
            bright_magenta: "#ff00ff".into(),
            bright_cyan: "#00ffff".into(),
            bright_white: "#ffffff".into(),
        },
    }
}

fn saved_host() -> Host {
    Host {
        id: "host-1".into(),
        label: "Core switch".into(),
        hostname: "10.0.0.2".into(),
        username: "admin".into(),
        port: Some(22),
        os: "linux".into(),
        group: Some(String::new()),
        tags: vec![],
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
        mosh_enabled: Some(true),
        telnet_enabled: Some(true),
        telnet_port: Some(23),
        ..Host::default()
    }
}

fn base_runtime_settings() -> TerminalAppearanceSettings {
    TerminalAppearanceSettings {
        terminal_theme_id: "netcatty-dark".into(),
        terminal_theme_dark_id: "auto".into(),
        terminal_theme_light_id: "auto".into(),
        follow_app_terminal_theme: true,
        resolved_theme: TerminalThemeType::Dark,
        light_ui_theme_id: "snow".into(),
        dark_ui_theme_id: "github".into(),
        accent_mode: AccentModeKind::Theme,
        custom_accent: String::new(),
    }
}

fn lookup_test_theme(id: &str) -> Option<TerminalTheme> {
    let is_light = id.contains("light") || id.starts_with("ui-snow") || id == "ui-pure-white";
    Some(make_theme(
        id,
        if is_light {
            TerminalThemeType::Light
        } else {
            TerminalThemeType::Dark
        },
    ))
}

// ---- Ports of domain/terminalAppearance.test.ts ----

#[test]
fn custom_accent_applies_to_terminal_cursor_and_selection() {
    let base = snow_theme();
    let accented =
        apply_custom_accent_to_terminal_theme(&base, AccentModeKind::Custom, "160 70% 40%");
    assert_ne!(accented, base);
    assert_eq!(accented.colors.cursor, "#1fad7e");
    assert_eq!(accented.colors.selection, "#b1f1dc");
    assert_eq!(base.colors.cursor, "#0969da");
    assert_eq!(base.colors.selection, "#add6ff");
}

#[test]
fn custom_accent_keeps_theme_unchanged_without_valid_accent() {
    let base = snow_theme();
    assert_eq!(
        apply_custom_accent_to_terminal_theme(&base, AccentModeKind::Theme, "160 70% 40%"),
        base
    );
    assert_eq!(
        apply_custom_accent_to_terminal_theme(&base, AccentModeKind::Custom, "not-a-color"),
        base
    );
}

#[test]
fn terminal_updates_preserve_saved_connection_protocol_and_port() {
    let saved = saved_host();
    let mut telnet_session = saved.clone();
    telnet_session.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet));
    telnet_session.port = Some(23);
    telnet_session.mosh_enabled = Some(false);
    telnet_session.font_family = Some("jetbrains-mono".into());
    telnet_session.font_family_override = Some(true);

    let merged = merge_terminal_host_snapshot(&saved, &telnet_session);
    assert_eq!(
        merged.protocol,
        Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh))
    );
    assert_eq!(merged.port, Some(22));
    assert_eq!(merged.mosh_enabled, Some(true));
    assert_eq!(merged.telnet_enabled, Some(true));
    assert_eq!(merged.telnet_port, Some(23));
    assert_eq!(merged.font_family.as_deref(), Some("jetbrains-mono"));
    assert_eq!(merged.font_family_override, Some(true));
}

#[test]
fn terminal_updates_persist_credentials_and_sftp_bookmarks() {
    let saved = saved_host();
    let mut cred_update = saved.clone();
    cred_update.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet));
    cred_update.port = Some(23);
    cred_update.mosh_enabled = Some(false);
    cred_update.username = "deploy".into();
    cred_update.auth_method = Some(HostAuthMethod::Password);
    cred_update.password = Some("secret".into());

    let merged = merge_terminal_host_snapshot(&saved, &cred_update);
    assert_eq!(merged.port, Some(22));
    assert_eq!(merged.username, "deploy");
    assert_eq!(merged.auth_method, Some(HostAuthMethod::Password));
    assert_eq!(merged.password.as_deref(), Some("secret"));

    let mut bookmark_update = saved.clone();
    bookmark_update.sftp_bookmarks = Some(vec![SftpBookmark {
        id: "bookmark-1".into(),
        path: "/srv/www".into(),
        label: "/srv/www".into(),
        global: None,
    }]);
    let merged_bm = merge_terminal_host_snapshot(&saved, &bookmark_update);
    assert_eq!(merged_bm.sftp_bookmarks.as_ref().map(Vec::len), Some(1));
}

#[test]
fn partial_terminal_updates_and_session_font_size_overlay() {
    let mut host = saved_host();
    host.font_size = None;
    host.font_size_override = Some(false);

    let merged = merge_terminal_host_update(
        &host,
        &TerminalHostUpdate {
            id: host.id.clone(),
            show_line_timestamps: Some(true),
            ..TerminalHostUpdate::default()
        },
    );
    assert_eq!(merged.show_line_timestamps, Some(true));
    assert_eq!(serde_json::to_value(&merged).unwrap()["showLineTimestamps"], json!(true));
    let hidden = merge_terminal_host_update(&merged, &TerminalHostUpdate {
        show_line_timestamps: Some(false),
        ..Default::default()
    });
    let reopened: Host = serde_json::from_slice(&serde_json::to_vec(&hidden).unwrap()).unwrap();
    assert_eq!(reopened.show_line_timestamps, Some(false));
    assert!(!reopened.extras.contains_key("showLineTimestamps"));
    assert_eq!(merged.font_size, None);
    assert_eq!(merged.font_size_override, Some(false));
    assert_eq!(merged.hostname, host.hostname);

    let session = SessionFontSizeOverride {
        font_size: Some(18.0),
        font_size_override: Some(true),
    };
    let overlaid = apply_session_font_size_to_host(&host, Some(&session));
    assert_eq!(overlaid.font_size, Some(18.0));
    assert_eq!(overlaid.font_size_override, Some(true));
}

#[test]
fn follow_and_manual_theme_resolvers_match_official_test_suite() {
    assert_eq!(
        resolve_followed_terminal_theme_id(FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Dark,
            light_ui_theme_id: "snow",
            dark_ui_theme_id: "midnight",
            fallback_theme_id: "netcatty-dark",
        }),
        "ui-midnight"
    );
    assert_eq!(
        resolve_followed_terminal_theme_id(FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Light,
            light_ui_theme_id: "snow",
            dark_ui_theme_id: "midnight",
            fallback_theme_id: "netcatty-dark",
        }),
        "ui-snow"
    );
    assert_eq!(
        resolve_followed_terminal_theme_id(FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Light,
            light_ui_theme_id: "github",
            dark_ui_theme_id: "github",
            fallback_theme_id: "netcatty-dark",
        }),
        "system-github-light"
    );
    assert_eq!(
        resolve_followed_terminal_theme_id(FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Dark,
            light_ui_theme_id: "github",
            dark_ui_theme_id: "github",
            fallback_theme_id: "netcatty-dark",
        }),
        "system-github-dark"
    );
    assert_eq!(
        resolve_manual_terminal_theme_id(ManualThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Dark,
            terminal_theme_dark_id: "dracula",
            terminal_theme_light_id: TERMINAL_THEME_AUTO,
            light_ui_theme_id: "snow",
            dark_ui_theme_id: "midnight",
            fallback_theme_id: "netcatty-dark",
        }),
        "dracula"
    );
    assert_eq!(
        resolve_manual_terminal_theme_id(ManualThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Light,
            terminal_theme_dark_id: TERMINAL_THEME_AUTO,
            terminal_theme_light_id: "solarized-light",
            light_ui_theme_id: "snow",
            dark_ui_theme_id: "midnight",
            fallback_theme_id: "netcatty-dark",
        }),
        "solarized-light"
    );
    assert_eq!(
        resolve_manual_terminal_theme_id(ManualThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Dark,
            terminal_theme_dark_id: TERMINAL_THEME_AUTO,
            terminal_theme_light_id: TERMINAL_THEME_AUTO,
            light_ui_theme_id: "snow",
            dark_ui_theme_id: "midnight",
            fallback_theme_id: "dracula",
        }),
        "dracula"
    );
    assert_eq!(
        resolve_follow_app_terminal_theme_id(
            Some("system-flexoki-light"),
            FollowThemeResolutionArgs {
                resolved_theme: TerminalThemeType::Dark,
                light_ui_theme_id: "flexoki",
                dark_ui_theme_id: "github",
                fallback_theme_id: "netcatty-dark",
            }
        ),
        "system-flexoki-light"
    );
    assert!(!is_follow_app_theme_pick_settled(
        "system-flexoki-light",
        FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Dark,
            light_ui_theme_id: "snow",
            dark_ui_theme_id: "github",
            fallback_theme_id: "netcatty-dark",
        }
    ));
    assert!(!is_follow_app_theme_pick_settled(
        "system-flexoki-light",
        FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Light,
            light_ui_theme_id: "snow",
            dark_ui_theme_id: "github",
            fallback_theme_id: "netcatty-dark",
        }
    ));
    assert!(is_follow_app_theme_pick_settled(
        "system-flexoki-light",
        FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Light,
            light_ui_theme_id: "flexoki",
            dark_ui_theme_id: "github",
            fallback_theme_id: "netcatty-dark",
        }
    ));
    assert_eq!(
        get_follow_app_theme_pick_expected_settled_id("system-flexoki-light").as_deref(),
        Some("system-flexoki-light")
    );
    assert_eq!(
        get_follow_app_terminal_theme_selection_update("ui-snow"),
        Some(FollowAppTerminalThemeSelection {
            app_theme: TerminalThemeType::Light,
            ui_theme_id: "snow".into(),
        })
    );
    assert_eq!(
        get_follow_app_terminal_theme_selection_update("system-github-dark"),
        Some(FollowAppTerminalThemeSelection {
            app_theme: TerminalThemeType::Dark,
            ui_theme_id: "github".into(),
        })
    );
    let light_ids = get_follow_app_terminal_theme_ids(Some(TerminalThemeType::Light));
    let dark_ids = get_follow_app_terminal_theme_ids(Some(TerminalThemeType::Dark));
    assert_eq!(light_ids.len(), 62);
    assert_eq!(dark_ids.len(), 62);
    assert!(light_ids.contains(&"ui-snow"));
    assert!(light_ids.contains(&"system-github-light"));
    assert!(dark_ids.contains(&"ui-midnight"));
    assert!(dark_ids.contains(&"system-github-dark"));
    assert!(!is_follow_app_terminal_theme_id("dracula"));
    assert!(!is_follow_app_terminal_theme_id("custom-theme"));
    assert_eq!(
        resolve_followed_terminal_theme_id(FollowThemeResolutionArgs {
            resolved_theme: TerminalThemeType::Dark,
            light_ui_theme_id: "no-such-ui-theme",
            dark_ui_theme_id: "no-such-ui-theme",
            fallback_theme_id: "netcatty-dark",
        }),
        "netcatty-dark"
    );
}

// ---- Ports of domain/terminalAppearanceRuntime.test.ts ----

#[test]
fn runtime_follow_app_intent_and_settlement() {
    let default_theme = make_theme("netcatty-dark", TerminalThemeType::Dark);
    let mut settings = base_runtime_settings();
    settings.resolved_theme = TerminalThemeType::Dark;
    settings.light_ui_theme_id = "snow".into();

    let appearance = resolve_global_terminal_appearance(
        &picking_theme_user_intent("system-flexoki-light", 100, None),
        &settings,
        None,
        &[],
        lookup_test_theme,
        &default_theme,
    );
    assert_eq!(appearance.theme_id, "system-flexoki-light");
    assert_eq!(appearance.source, AppearanceSource::Intent);
    assert_eq!(
        appearance.app_theme_update,
        Some(FollowAppTerminalThemeSelection {
            app_theme: TerminalThemeType::Light,
            ui_theme_id: "flexoki".into(),
        })
    );

    let idle = resolve_global_terminal_appearance(
        &idle_theme_user_intent(),
        &base_runtime_settings(),
        None,
        &[],
        lookup_test_theme,
        &default_theme,
    );
    assert_eq!(idle.theme_id, "system-github-dark");
    assert_eq!(idle.source, AppearanceSource::FollowApp);

    assert!(!is_follow_app_intent_settled("system-flexoki-light", &settings));
    settings.resolved_theme = TerminalThemeType::Light;
    assert!(!is_follow_app_intent_settled("system-flexoki-light", &settings));
    settings.light_ui_theme_id = "flexoki".into();
    assert!(is_follow_app_intent_settled("system-flexoki-light", &settings));

    // All 124 follow-app theme IDs round-trip through intent resolution.
    for theme_id in get_follow_app_terminal_theme_ids(None) {
        let sel = get_follow_app_terminal_theme_selection_update(theme_id)
            .expect("missing follow-app selection");
        let mut s = base_runtime_settings();
        s.resolved_theme = sel.app_theme;
        if sel.app_theme == TerminalThemeType::Light {
            s.light_ui_theme_id = sel.ui_theme_id.clone();
        } else {
            s.dark_ui_theme_id = sel.ui_theme_id.clone();
        }
        let res = resolve_global_terminal_appearance(
            &picking_theme_user_intent(theme_id, 1, None),
            &s,
            None,
            &[],
            lookup_test_theme,
            &default_theme,
        );
        assert_eq!(res.theme_id, theme_id);
    }
}

#[test]
fn runtime_manual_mode_host_override_and_scoped_intent() {
    let default_theme = make_theme("netcatty-dark", TerminalThemeType::Dark);
    let mut host1 = saved_host();
    host1.id = "host-1".into();
    host1.theme = Some("dracula".into());
    host1.theme_override = Some(true);

    let mut host2 = saved_host();
    host2.id = "host-2".into();
    host2.theme = Some("netcatty-dark".into());
    host2.theme_override = Some(true);

    let mut settings = base_runtime_settings();
    settings.follow_app_terminal_theme = false;
    settings.terminal_theme_dark_id = "netcatty-dark".into();

    let idle_res = resolve_terminal_appearance(
        &idle_theme_user_intent(),
        &settings,
        TerminalAppearanceHostScope::for_host(Some(&host1)),
        &[],
        lookup_test_theme,
        &default_theme,
    );
    assert_eq!(idle_res.theme_id, "dracula");
    assert_eq!(idle_res.source, AppearanceSource::HostOverride);

    let intent = picking_theme_user_intent("solarized-light", 1, Some("host-1".into()));
    let scoped_match = resolve_terminal_appearance(
        &intent,
        &settings,
        TerminalAppearanceHostScope::for_host(Some(&host1)),
        &[],
        lookup_test_theme,
        &default_theme,
    );
    assert_eq!(scoped_match.theme_id, "solarized-light");
    assert_eq!(scoped_match.source, AppearanceSource::Intent);

    let other = resolve_terminal_appearance(
        &intent,
        &settings,
        TerminalAppearanceHostScope::for_host(Some(&host2)),
        &[],
        lookup_test_theme,
        &default_theme,
    );
    assert_eq!(other.theme_id, "netcatty-dark");

    assert_eq!(
        resolve_session_appearance_theme_id(true, "system-chai-light", Some(&host1)),
        "system-chai-light"
    );
    assert_eq!(
        resolve_session_appearance_theme_id(false, "netcatty-dark", Some(&host1)),
        "dracula"
    );
}

// ---- Ports of infrastructure/theme/terminalAppearanceTokens.test.ts ----

#[test]
fn appearance_css_vars_and_side_panel_contrast() {
    let mut t = make_theme("test", TerminalThemeType::Light);
    t.colors.background = "#f7f7f7".into();
    t.colors.foreground = "#100f0f".into();
    t.colors.cursor = "#24837b".into();
    t.colors.selection = "#24837b44".into();

    let vars = build_terminal_appearance_css_vars(&t);
    assert_eq!(vars.len(), TERMINAL_APPEARANCE_VAR_KEYS.len());
    assert_eq!(vars["--nc-term-bg"], "#f7f7f7");
    assert_eq!(vars["--nc-term-fg"], "#100f0f");
    assert_eq!(vars["--nc-term-panel-bg"], "#f7f7f7");
    assert_eq!(vars["--nc-term-host-tree-bg"], "#f7f7f7");

    let chrome = build_side_panel_chrome_theme_from_terminal_theme(&t);
    assert_eq!(chrome.term_bg, "#f7f7f7");
    assert_eq!(chrome.term_fg, "#100f0f");
    assert_eq!(chrome.accent, "#24837b");
    assert!(chrome.separator.starts_with("color-mix("));

    let mut hc = make_theme("high-contrast-mismatch", TerminalThemeType::Dark);
    hc.colors.background = "#000000".into();
    hc.colors.foreground = "#ffffff".into();
    hc.colors.cursor = "#ffffff".into();
    let sp = build_terminal_side_panel_css_vars(&hc);
    assert_eq!(sp["--background"], "0 0% 0%");
    assert_eq!(sp["--foreground"], "0 0% 100%");
    assert_ne!(sp["--accent"], sp["--accent-foreground"]);
    assert_eq!(sp["--accent-foreground"], sp["--foreground"]);
}

// ---- Ports of application/state/appearanceChromeStore.test.ts ----

#[test]
fn appearance_chrome_store_notifies_only_on_accent_change() {
    let mut store = AppearanceChromeStore::new();
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_clone = events.clone();
    let sub = store.subscribe(Arc::new(move |snap| {
        ev_clone
            .lock()
            .unwrap()
            .push(format!("{}:{}", snap.accent_mode.as_str(), snap.custom_accent));
    }));

    store.publish(AppearanceChromeSnapshot {
        accent_mode: AccentModeKind::Custom,
        custom_accent: "#ff0000".into(),
    });
    assert_eq!(events.lock().unwrap().last().map(String::as_str), Some("custom:#ff0000"));
    assert_eq!(store.get_snapshot().custom_accent, "#ff0000");

    // Duplicate publish does not notify.
    store.publish(AppearanceChromeSnapshot {
        accent_mode: AccentModeKind::Custom,
        custom_accent: "#ff0000".into(),
    });
    assert_eq!(events.lock().unwrap().len(), 1);

    store.publish(AppearanceChromeSnapshot {
        accent_mode: AccentModeKind::Custom,
        custom_accent: "#00ff00".into(),
    });
    assert_eq!(events.lock().unwrap().last().map(String::as_str), Some("custom:#00ff00"));

    store.publish(AppearanceChromeSnapshot {
        accent_mode: AccentModeKind::Theme,
        custom_accent: "#00ff00".into(),
    });
    assert_eq!(events.lock().unwrap().last().map(String::as_str), Some("theme:#00ff00"));
    store.unsubscribe(sub);
}

// ---- Ports of application/state/appearanceSync.test.ts ----

#[test]
fn appearance_sync_race_guards_and_sequential_ipc_compose() {
    let system_light = AppearanceRenderSnapshot {
        theme: AppThemePreference::System,
        resolved_theme: TerminalThemeType::Light,
        light_ui_theme_id: "snow".into(),
        dark_ui_theme_id: "midnight".into(),
        accent_mode: AccentModeKind::Theme,
        custom_accent: "208 100% 50%".into(),
        custom_accent_version: 0,
    };
    let mut system_dark = system_light.clone();
    system_dark.resolved_theme = TerminalThemeType::Dark;
    assert!(!has_persisted_appearance_changed(&system_light, &system_dark));

    let mut explicit_dark = system_light.clone();
    explicit_dark.theme = AppThemePreference::Dark;
    explicit_dark.resolved_theme = TerminalThemeType::Dark;
    assert!(has_persisted_appearance_changed(&system_light, &explicit_dark));

    let initial = AppearanceState {
        theme: AppThemePreference::System,
        light_ui_theme_id: "snow".into(),
        dark_ui_theme_id: "midnight".into(),
        accent_mode: AccentModeKind::Theme,
        custom_accent: "208 100% 50%".into(),
        custom_accent_version: 0,
    };
    let stale_stored = StoredAppearanceValues {
        theme: json!("system"),
        light_ui_theme_id: json!("snow"),
        dark_ui_theme_id: json!("midnight"),
        accent_mode: json!("theme"),
        custom_accent: json!("208 100% 50%"),
    };

    let next = resolve_appearance_sync_state(
        &initial,
        &stale_stored,
        Some(&AppearanceSyncEvent {
            key: STORAGE_KEY_THEME.into(),
            value: json!("dark"),
        }),
    );
    assert_eq!(next.theme, AppThemePreference::Dark);
    assert_eq!(next.dark_ui_theme_id, "midnight");

    // Second keyed IPC must not revert theme back to stale stored System.
    let next2 = resolve_appearance_sync_state(
        &next,
        &stale_stored,
        Some(&AppearanceSyncEvent {
            key: STORAGE_KEY_UI_THEME_DARK.into(),
            value: json!("github"),
        }),
    );
    assert_eq!(next2.theme, AppThemePreference::Dark);
    assert_eq!(next2.dark_ui_theme_id, "github");
    assert_eq!(next2.light_ui_theme_id, "snow");

    // Stale lower-version custom accent echo must not clobber newer local drag sample.
    let mut after_drag = next2.clone();
    after_drag.custom_accent = "199 89% 48%".into();
    after_drag.custom_accent_version = 2;
    let stale_echo = resolve_appearance_sync_state(
        &after_drag,
        &stale_stored,
        Some(&AppearanceSyncEvent {
            key: STORAGE_KEY_COLOR.into(),
            value: json!({ "color": "0 84% 60%", "version": 1 }),
        }),
    );
    assert_eq!(stale_echo.custom_accent, "199 89% 48%");
    assert_eq!(stale_echo.custom_accent_version, 2);

    // Storage event reducer updates detached terminal state.
    let detached = resolve_appearance_storage_event(&initial, Some("netcatty_theme_v1"), Some("dark"));
    assert!(detached.handled);
    assert_eq!(detached.next.theme, AppThemePreference::Dark);
    let color = resolve_appearance_storage_event(
        &after_drag,
        Some("netcatty_color_v1"),
        Some(r#"{"color":"120 70% 40%","version":"4.8"}"#),
    );
    assert!(color.handled);
    assert_eq!(color.next.custom_accent, "120 70% 40%");
    assert_eq!(color.next.custom_accent_version, 4);
    let settings = crate::models::AppSettings {
        custom_accent: Some(r#"{"color":"120 70% 40%","version":4}"#.into()),
        ..Default::default()
    };
    let terminal = TerminalAppearanceSettings::from_app_settings(&settings, TerminalThemeType::Dark);
    assert_eq!(terminal.custom_accent, "120 70% 40%");
}

// ---- Ports of application/app/activeChromeTheme.test.ts & terminalTopTabsTheme.test.ts ----

#[test]
fn active_chrome_theme_and_scoped_top_tabs_resolution() {
    let current = make_theme("current", TerminalThemeType::Dark);
    let host_t = make_theme("host-theme", TerminalThemeType::Dark);
    let log_t = make_theme("log-theme", TerminalThemeType::Light);
    let mut themes = HashMap::new();
    themes.insert(current.id.clone(), current.clone());
    themes.insert(host_t.id.clone(), host_t.clone());
    themes.insert(log_t.id.clone(), log_t.clone());

    let mut h1 = saved_host();
    h1.id = "host-1".into();
    h1.theme = Some(host_t.id.clone());
    h1.theme_override = Some(true);
    let mut hosts = HashMap::new();
    hosts.insert(h1.id.clone(), h1);

    let editor_tabs = vec![ActiveChromeEditorTab {
        id: "editor-1".into(),
        host_id: "host-1".into(),
    }];
    let sessions = HashMap::new();
    let workspaces = HashMap::new();
    let logs = vec![ActiveChromeLogView {
        id: "log-1".into(),
        theme_id: Some(log_t.id.clone()),
    }];

    let tab_id = to_editor_tab_id("editor-1");
    let input = ResolveActiveChromeThemeInput {
        accent_mode: AccentModeKind::Theme,
        active_tab_id: &tab_id,
        current_terminal_theme: &current,
        custom_accent: DEFAULT_CUSTOM_ACCENT,
        editor_tabs: &editor_tabs,
        follow_app_terminal_theme: false,
        host_by_id: &hosts,
        log_views: &logs,
        session_by_id: &sessions,
        theme_by_id: &themes,
        workspace_by_id: &workspaces,
    };
    let resolved =
        resolve_active_chrome_theme::<fn(TerminalAppearanceHostScope<'_>) -> ResolvedAppearance>(
            &input,
            None,
        );
    assert_eq!(resolved.map(|t| t.id), Some("host-theme".into()));

    // Root pages return None.
    let vault_input = ResolveActiveChromeThemeInput {
        active_tab_id: "vault",
        ..input
    };
    assert!(
        resolve_active_chrome_theme::<
            fn(TerminalAppearanceHostScope<'_>) -> ResolvedAppearance,
        >(&vault_input, None)
        .is_none()
    );

    // Scoped top tabs tests.
    let ws = Workspace {
        id: "ws-1".into(),
        title: "Workspace".into(),
        root: WorkspaceNode::Split {
            id: "split-1".into(),
            direction: SplitDirection::Vertical,
            children: vec![
                WorkspaceNode::Pane {
                    id: "p1".into(),
                    session_id: "s1".into(),
                },
                WorkspaceNode::Pane {
                    id: "p2".into(),
                    session_id: "s2".into(),
                },
            ],
            sizes: vec![50.0, 50.0],
        },
        focused_session_id: Some("s1".into()),
        view_mode: WorkspaceViewMode::Split,
        magnified_session_id: None,
        focus_session_order: vec![],
        snippet_id: None,
        auto_title: None,
        generated_title: None,
        anchor_chat_id: None,
    };
    // Same-theme workspace splits avoid scoped theme.
    assert_eq!(
        get_scoped_top_tabs_theme_id(
            None,
            None,
            Some(&ws),
            false,
            true,
            Some("s1"),
            "tokyo-night",
            |_| Some("tokyo-night".into()),
        ),
        None
    );
    // Mixed-theme workspace splits return scoped theme.
    assert_eq!(
        get_scoped_top_tabs_theme_id(
            None,
            None,
            Some(&ws),
            false,
            true,
            Some("s1"),
            "tokyo-night",
            |sid| Some(if sid == "s1" { "tokyo-night" } else { "solarized-light" }.into()),
        ),
        Some("tokyo-night".into())
    );
    // Follow-app avoids scoped theme.
    assert_eq!(
        get_scoped_top_tabs_theme_id(
            None,
            None,
            Some(&ws),
            true,
            true,
            Some("s1"),
            "app-theme",
            |sid| Some(if sid == "s1" { "tokyo-night" } else { "solarized-light" }.into()),
        ),
        None
    );
}

// ---- Ports of terminalThemeScheduler.test.ts & CustomThemeEditor.test.tsx ----

#[test]
fn scheduler_cancel_and_immediate_flush() {
    let mut sched = TerminalThemeScheduler::new();
    sched.schedule("session-1", make_theme("old-theme", TerminalThemeType::Dark));
    sched.cancel("session-1");
    let mut applied = Vec::new();
    sched.flush(|sid, t| applied.push((sid.to_string(), t.id.clone())));
    assert!(applied.is_empty());

    sched.schedule("session-2", make_theme("new-theme", TerminalThemeType::Dark));
    sched.flush(|sid, t| applied.push((sid.to_string(), t.id.clone())));
    assert_eq!(applied, vec![("session-2".to_string(), "new-theme".to_string())]);
}

#[test]
fn itermcolors_import_preserves_bold_color_and_omits_when_absent() {
    let color = |key: &str, r: f64, g: f64, b: f64| {
        format!(
            "<key>{key}</key><dict><key>Red Component</key><real>{r}</real><key>Green Component</key><real>{g}</real><key>Blue Component</key><real>{b}</real></dict>"
        )
    };
    let essential = format!(
        "{}{}",
        color("Background Color", 0.0, 0.0, 0.0),
        color("Foreground Color", 1.0, 1.0, 1.0)
    );
    let with_bold = format!(
        "<plist><dict>{}{}</dict></plist>",
        essential,
        color("Bold Color", 1.0, 0.5, 0.0)
    );
    let parsed = parse_itermcolors(&with_bold, "imported").expect("parse with bold");
    assert_eq!(parsed.colors.foreground_intense.as_deref(), Some("#ff8000"));
    assert_eq!(parsed.is_custom, Some(true));

    let without_bold = format!("<plist><dict>{essential}</dict></plist>");
    let parsed_older = parse_itermcolors(&without_bold, "older").expect("parse older");
    assert_eq!(parsed_older.colors.foreground_intense, None);
}

// ---- Ports of components/terminalLayer/useTerminalThemePanelState.test.ts ----

#[test]
fn terminal_theme_panel_state_all_8_handlers_target_focused_host_and_snapshot_safely() {
    let mut host_a = saved_host();
    host_a.id = "host-a".into();
    host_a.theme = Some("nord".into());
    host_a.theme_override = Some(true);
    host_a.font_family = Some("fira-code".into());
    host_a.font_family_override = Some(true);
    host_a.font_size = Some(15.0);
    host_a.font_size_override = Some(true);
    host_a.font_weight = Some(500);
    host_a.font_weight_override = Some(true);

    let mut host_b = saved_host();
    host_b.id = "host-b".into();
    host_b.theme = Some("solarized".into());
    host_b.theme_override = Some(true);
    host_b.font_family = Some("menlo".into());
    host_b.font_family_override = Some(true);
    host_b.font_size = Some(13.0);
    host_b.font_size_override = Some(true);
    host_b.font_weight = Some(400);
    host_b.font_weight_override = Some(true);

    let mut host_map = HashMap::new();
    host_map.insert(host_a.id.clone(), host_a.clone());
    host_map.insert(host_b.id.clone(), host_b.clone());

    let mut session_hosts_map = HashMap::new();
    session_hosts_map.insert("session-a".to_string(), host_a.clone());
    session_hosts_map.insert("session-b".to_string(), host_b.clone());

    let default_theme = make_theme("default-dark", TerminalThemeType::Dark);
    let resolve = |scope: TerminalAppearanceHostScope<'_>| {
        let tid = scope
            .host
            .filter(|h| h.theme_override == Some(true))
            .and_then(|h| h.theme.clone())
            .unwrap_or_else(|| default_theme.id.clone());
        ResolvedAppearance {
            theme: make_theme(&tid, TerminalThemeType::Dark),
            theme_id: tid,
            source: AppearanceSource::HostOverride,
            app_theme_update: None,
        }
    };

    let snap_b = compute_terminal_theme_panel_snapshot(
        &TerminalThemePanelInputs {
            active_session_id: Some("session-b"),
            active_side_panel_tab: Some(TopTabsSidePanelTab::Theme),
            active_workspace: None,
            follow_app_terminal_theme: false,
            focused_session_id: Some("session-b"),
            global_font_size: 14.0,
            host_map: &host_map,
            is_side_panel_open_for_current_tab: true,
            is_visible: true,
            session_hosts_map: &session_hosts_map,
            global_font_family_id: "jetbrains-mono",
            global_font_weight: 400,
            global_terminal_theme: &default_theme,
            navigator_platform: "MacIntel",
        },
        resolve,
    );
    assert!(!snap_b.should_clear_intent);
    assert!(!snap_b.is_focused_host_ephemeral);

    let theme_cmds = snap_b.target_snapshot.handle_theme_change("dracula");
    assert_eq!(theme_cmds.len(), 2);
    assert_eq!(
        theme_cmds[0],
        TerminalThemePanelCommand::PickTheme {
            theme_id: "dracula".into(),
            follow_app: false,
            scope_host_id: Some("host-b".into()),
        }
    );
    if let TerminalThemePanelCommand::UpdateHost(h) = &theme_cmds[1] {
        assert_eq!(h.id, "host-b");
        assert_eq!(h.theme.as_deref(), Some("dracula"));
        assert_eq!(h.theme_override, Some(true));
    } else {
        panic!("expected UpdateHost");
    }

    let reset_cmds = snap_b.target_snapshot.handle_theme_reset();
    assert_eq!(reset_cmds[0], TerminalThemePanelCommand::ClearIntent);
    if let TerminalThemePanelCommand::UpdateHost(h) = &reset_cmds[1] {
        assert_eq!(h.id, "host-b");
        assert_eq!(h.theme, None);
        assert_eq!(h.theme_override, Some(false));
    } else {
        panic!("expected UpdateHost");
    }

    assert!(matches!(
        &snap_b.target_snapshot.handle_font_family_change("jetbrains-mono")[0],
        TerminalThemePanelCommand::UpdateHost(h) if h.id == "host-b" && h.font_family.as_deref() == Some("jetbrains-mono") && h.font_family_override == Some(true)
    ));
    assert!(matches!(
        &snap_b.target_snapshot.handle_font_family_reset()[0],
        TerminalThemePanelCommand::UpdateHost(h) if h.id == "host-b" && h.font_family.is_none() && h.font_family_override == Some(false)
    ));
    assert!(matches!(
        &snap_b.target_snapshot.handle_font_size_change(18.0)[0],
        TerminalThemePanelCommand::UpdateHost(h) if h.id == "host-b" && h.font_size == Some(18.0) && h.font_size_override == Some(true)
    ));
    assert!(matches!(
        &snap_b.target_snapshot.handle_font_size_reset()[0],
        TerminalThemePanelCommand::UpdateHost(h) if h.id == "host-b" && h.font_size.is_none() && h.font_size_override == Some(false)
    ));
    assert!(matches!(
        &snap_b.target_snapshot.handle_font_weight_change(600)[0],
        TerminalThemePanelCommand::UpdateHost(h) if h.id == "host-b" && h.font_weight == Some(600) && h.font_weight_override == Some(true)
    ));
    assert!(matches!(
        &snap_b.target_snapshot.handle_font_weight_reset()[0],
        TerminalThemePanelCommand::UpdateHost(h) if h.id == "host-b" && h.font_weight.is_none() && h.font_weight_override == Some(false)
    ));

    let ws = Workspace {
        id: "ws-1".into(),
        title: "Workspace".into(),
        root: WorkspaceNode::Split {
            id: "split-1".into(),
            direction: SplitDirection::Vertical,
            children: vec![
                WorkspaceNode::Pane { id: "pa".into(), session_id: "session-a".into() },
                WorkspaceNode::Pane { id: "pb".into(), session_id: "session-b".into() },
            ],
            sizes: vec![0.5, 0.5],
        },
        focused_session_id: Some("session-b".into()),
        view_mode: WorkspaceViewMode::Split,
        magnified_session_id: None,
        focus_session_order: vec![],
        snippet_id: None,
        auto_title: None,
        generated_title: None,
        anchor_chat_id: None,
    };
    let snap_ws = compute_terminal_theme_panel_snapshot(
        &TerminalThemePanelInputs {
            active_session_id: None,
            active_side_panel_tab: Some(TopTabsSidePanelTab::Theme),
            active_workspace: Some(&ws),
            follow_app_terminal_theme: false,
            focused_session_id: Some("session-b"),
            global_font_size: 14.0,
            host_map: &host_map,
            is_side_panel_open_for_current_tab: true,
            is_visible: true,
            session_hosts_map: &session_hosts_map,
            global_font_family_id: "jetbrains-mono",
            global_font_weight: 400,
            global_terminal_theme: &default_theme,
            navigator_platform: "MacIntel",
        },
        resolve,
    );
    assert_eq!(
        snap_ws.target_snapshot.handle_font_size_change(20.0),
        vec![TerminalThemePanelCommand::UpdateSessionFontSize {
            session_id: "session-b".into(),
            font_size: 20.0,
        }]
    );
    assert_eq!(
        snap_ws.target_snapshot.handle_font_size_reset(),
        vec![TerminalThemePanelCommand::ClearSessionFontSizeOverride(
            "session-b".into()
        )]
    );
}

// ---- Ports of useActiveChromeTheme.ts + topTabsChromeTheme.ts ----

#[test]
fn active_chrome_coordinator_lru_cache_and_top_tabs_vars() {
    let mut cache = ChromeThemeCssCache::new();
    for i in 0..270 {
        let t = make_theme(&format!("t-{i}"), TerminalThemeType::Dark);
        let css = cache.get_or_build(&t);
        assert!(css.contains(":root {"));
    }
    assert_eq!(cache.len(), CHROME_THEME_CSS_CACHE_MAX_ENTRIES);

    let dark = make_theme("netcatty-dark", TerminalThemeType::Dark);
    let top_vars = build_top_tabs_chrome_theme_vars(&dark);
    assert_eq!(top_vars.len(), TOP_TABS_THEME_PROPERTIES.len());

    let mut coord = ActiveChromeThemeCoordinator::new();
    let eff1 = coord.sync_active_chrome_theme(
        Some(dark.clone()),
        AppThemePreference::System,
        false,
    );
    assert!(matches!(
        eff1,
        ActiveChromeThemeEffect::ApplyTerminalChrome {
            native_theme_source: "system",
            ..
        }
    ));
    assert!(coord.top_tabs_store.applied);

    let eff2 = coord.sync_active_chrome_theme(
        Some(dark.clone()),
        AppThemePreference::System,
        false,
    );
    assert_eq!(eff2, ActiveChromeThemeEffect::Noop);

    let eff3 = coord.sync_active_chrome_theme(None, AppThemePreference::System, false);
    assert_eq!(eff3, ActiveChromeThemeEffect::RestoreAppTheme);
    assert!(!coord.top_tabs_store.applied);
}
