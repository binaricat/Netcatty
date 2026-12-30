use super::ui_test_support::{scroll_click, window};
use super::*;
use crate::chrome::overlays::{ToastHub, ToastKind};
use crate::chrome::settings::{SettingsTab, SettingsWindowView};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::release_check::UpdatePhase;

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod chain;

#[::core::prelude::v1::test]
fn release_check_settings_only_warn_on_install_with_dirty_main_editor() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| {
            shell.editor_state.open_file(
                "Fixture".into(),
                "/fixture".into(),
                "Local".into(),
                "saved".into(),
            );
            shell.editor_state.tabs[0].content = "unsaved".into();
            assert!(shell.editor_state.has_unsaved_editors());
            shell.open_settings(w, cx);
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
    let mut ui = VisualTestContext::from_window(settings, &app);
    let messages = ui.update(|_, cx| crate::chrome::i18n::Messages::current(cx));
    let title = messages.text("update.needsSave.title");
    let warnings = || {
        ToastHub::global()
            .snapshot()
            .into_iter()
            .filter(|t| t.kind == ToastKind::Warning && t.title.as_deref() == Some(title))
            .collect::<Vec<_>>()
    };
    let count = warnings().len();
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::System;
            view.state.auto_update_enabled = false;
            view.apply_release_check("1.0", None, cx);
            assert!(view.state.update_download.error.is_some());
            assert_eq!(view.state.update_download.phase, UpdatePhase::Idle);
            view.apply_release_check("1.0", Some(r#"{"tag_name":"v1.0.0"}"#.into()), cx);
            assert!(view.state.update_download.error.is_none());
            assert_eq!(view.state.update_download.phase, UpdatePhase::Idle);
            // Auto-check must never fetch an Electron asset, even if it matches the
            // current platform, or an untrusted asset supplies a GPUI-looking name.
            view.state.auto_update_enabled = true;
            let release = serde_json::json!({
                "tag_name":"v1.1.0",
                "html_url":"file:///untrusted",
                "assets":(["Netcatty-1.1.0-mac-arm64.dmg","Netcatty-GPUI-win-x64.exe","Netcatty-linux-x64.AppImage"].map(|name|serde_json::json!({
                    "name":name, "size":10, "browser_download_url":format!("https://github.com/binaricat/Netcatty/releases/download/v1.1.0/{name}")
                }))),
            });
            view.apply_release_check("1.0", Some(release.to_string()), cx);
            assert!(view.state.update_asset.is_none() && view.state.update_package.is_none());
            assert!(!view.state.update_download.auto_download);
            assert_eq!(view.state.update_status.as_deref(), Some(messages.text("settings.update.available").replace("{version}", "1.1.0").as_str()));
            assert_eq!(cx.global::<AvailableUpdateState>().release_url.as_deref(), Some("https://github.com/binaricat/Netcatty/releases/tag/v1.1.0"));
            assert_eq!(view.state.update_download.phase, UpdatePhase::Available);
            assert_eq!(view.state.update_download.percent, 0);
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sys-open-releases").is_some());
    assert!(ui.debug_bounds("sys-install-update").is_none());
    assert!(ui.debug_bounds("sys-download-update").is_none());
    assert_eq!(warnings().len(), count);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.state.update_download.downloaded();
            use sha2::{Digest, Sha256};
            view.state.update_asset = Some(netcatty_domain::release_check::UpdateAsset {
                name: "synthetic-package".into(),
                size: 7,
                sha256: format!("{:x}", Sha256::digest(b"fixture")),
                url: "https://github.com/binaricat/Netcatty/releases/download/v1.1.0/fixture".into(),
            });
            view.state.update_package = Some(dir.path().join("synthetic-package"));
            cx.notify();
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "sys-install-update");
    ui.run_until_parked();
    let items = warnings();
    assert_eq!(items.len(), count + 1);
    let warning = items.last().unwrap();
    assert_eq!(warning.message, messages.text("update.needsSave.message"));
    assert_eq!(warning.duration_ms, 4000);
    ui.update(|w, cx| w.render_frame(cx));
    let selector = Box::leak(format!("toast-item-{}", warning.id).into_boxed_str());
    assert!(ui.debug_bounds(selector).is_some());
    assert!(shell.read_with(&ui, |shell, _| shell.editor_state.has_unsaved_editors()));
    assert_eq!(
        view.read_with(&ui, |view, _| view.state.update_download.phase),
        UpdatePhase::Ready
    );
    ToastHub::global().dismiss(&warning.id);
    ui.update(|_, cx| {
        shell.update(cx, |shell, _| {
            shell.editor_state.tabs[0].content = "saved".into();
            assert!(!shell.editor_state.has_unsaved_editors());
        })
    });
    let package = dir.path().join("synthetic-package");
    std::fs::write(&package, b"fixture").unwrap();
    scroll_click(&mut ui, "sys-install-update");
    ui.run_until_parked();
    assert_eq!(view.read_with(&ui, |v, _| v.state.update_download.phase), UpdatePhase::Ready);
    assert_eq!(warnings().len(), count);

    ui.update(|_, cx| {
        assert_eq!(cx.global::<crate::runtime::app_update::RevealedPackage>().0, package);
    });

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferItem, SftpTransferStatus};
        chain::register();
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.state.update_asset.as_mut().unwrap().name = "candidate.zip".into();
                cx.notify();
            });
            w.render_frame(cx);
            assert!(tray::update_exit_ready(w.window_handle(), cx));
        });
        scroll_click(&mut ui, "sys-install-update");
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer(messages.text("common.cancel"));
        ui.run_until_parked();
        assert!(!package.with_extension("authorized").exists());
        assert!(!view.read_with(&ui, |v, _| v.state.update_download.installing));

        for dirty in [false, true] {
            scroll_click(&mut ui, "sys-install-update");
            app.simulate_prompt_answer(messages.text("settings.update.restartNow"));
            ui.update(|_, cx| {
                if dirty {
                    shell.update(cx, |s, _| s.editor_state.tabs[0].content = "late".into());
                } else {
                    view.update(cx, |v, _| v.state.update_download.version = Some("2.0.0".into()));
                }
            });
            ui.run_until_parked();
            assert!(!package.with_extension("prepared").exists());
            assert!(!package.with_extension("authorized").exists());
            assert!(!view.read_with(&ui, |v, _| v.state.update_download.installing));
            ui.update(|_, cx| {
                shell.update(cx, |s, _| s.editor_state.tabs[0].content = "saved".into());
                view.update(cx, |v, _| v.state.update_download.version = Some("1.1.0".into()));
            });
        }

        let handle = ui.update(|w, _| w.window_handle());
        main.update(|_, cx| assert!(!tray::update_exit_ready(handle, cx)));
        ui.update(|_, cx| {
            let pending = crate::runtime::app_update::installer(view.read(cx).state.update_asset.as_ref().unwrap()).unwrap()(&package, "1.1.0", "").unwrap();
            shell.update(cx, |s, _| s.sftp_state.transfers.push(SftpTransferItem {
                id: "late".into(), file_name: "late".into(), source_path: "/source".into(),
                target_path: "/target".into(), source_label: "Local".into(), target_label: "Remote".into(),
                direction: SftpTransferDirection::Upload, status: SftpTransferStatus::Active,
                total_bytes: 128, transferred_bytes: 42, speed_bytes_per_sec: 0,
                details: Default::default(), error: None,
            }));
            assert!(!tray::update_exit_ready(handle, cx));
            view.update(cx, |v, cx| v.authorize_update(handle, pending, cx));
            assert!(!package.with_extension("authorized").exists());
            shell.update(cx, |s, _| s.sftp_state.transfers.clear());
        });
        // A failed authorization must discard the staged path and require fresh consent.
        let marker = package.with_extension("authorized");
        std::fs::create_dir(&marker).unwrap();
        scroll_click(&mut ui, "sys-install-update");
        app.simulate_prompt_answer(messages.text("settings.update.restartNow"));
        ui.run_until_parked();
        assert!(package.with_extension("prepared").is_file());
        std::fs::remove_dir(&marker).unwrap();
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                assert_eq!(v.state.update_download.phase, UpdatePhase::Error);
                assert!(v.state.update_package.is_none());
                assert!(!v.state.update_download.installing);
                // Simulate a successful re-download without contacting the release service.
                v.state.update_package = Some(package.clone());
                v.state.update_download.downloaded();
                cx.notify();
            });
            w.render_frame(cx);
        });
        for toast in ToastHub::global().snapshot() {
            if toast.title.as_deref() == Some(messages.text("update.downloadFailed.title")) {
                ToastHub::global().dismiss(&toast.id);
            }
        }
        assert!(!marker.exists());
        scroll_click(&mut ui, "sys-install-update");
        app.simulate_prompt_answer(messages.text("settings.update.restartNow"));
        ui.run_until_parked();
        assert_eq!(std::fs::read(package.with_extension("authorized")).unwrap(), b"once");
        ui.update(|_, cx| view.update(cx, |v, _| {
            v.state.update_asset.as_mut().unwrap().name = "synthetic-package".into();
        }));
    }

    // Equal size is not sufficient to authorize an installation handoff.
    std::fs::write(&package, b"changed").unwrap();
    scroll_click(&mut ui, "sys-install-update");
    ui.run_until_parked();
    ui.update(|w, cx| {
        view.update(cx, |view, _cx| {
            let update = &view.state.update_download;
            assert_eq!(update.phase, UpdatePhase::Error);
            assert!(!update.installing);
            assert!(update.error.is_some());
            assert_eq!(view.state.update_status, update.error);
            assert!(view.state.update_package.is_none());
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sys-install-update").is_none());
    assert!(ui.debug_bounds("sys-download-update").is_some());
    let errors = ToastHub::global()
        .snapshot()
        .into_iter()
        .filter(|t| t.kind == ToastKind::Error
            && t.title.as_deref() == Some(messages.text("update.downloadFailed.title")))
        .collect::<Vec<_>>();
    assert_eq!(errors.len(), 1);
    let selector = Box::leak(format!("toast-item-{}", errors[0].id).into_boxed_str());
    main.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds(&*selector).is_some());
    assert!(main.debug_bounds(&*selector).is_some());
    ToastHub::global().dismiss(&errors[0].id);
}

#[::core::prelude::v1::test]
fn startup_auto_update_check_populates_banner_respects_toggle_and_dismisses() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(dir.path());
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("shell-update-banner").is_none());

    // When autoUpdateEnabled is true (default), a newer release populates the global & renders the banner
    let applied = main.update(|w, cx| {
        let ok = shell.update(cx, |s, cx| {
            s.apply_startup_release_check(
                "1.0.0",
                Some(r#"{"tag_name":"v1.2.0","html_url":"https://github.com/binaricat/Netcatty/releases/tag/v1.2.0"}"#.into()),
                cx,
            )
        });
        w.render_frame(cx);
        ok
    });
    assert!(applied);
    assert!(main.debug_bounds("shell-update-banner").is_some());
    assert_eq!(
        main.read(|cx| cx.global::<AvailableUpdateState>().latest_version.clone()),
        Some("1.2.0".to_string())
    );

    // Dismissing hides the banner and persists dismissed version so repeat checks skip it
    main.update(|w, cx| {
        shell.update(cx, |s, cx| s.dismiss_update_banner(cx));
        w.render_frame(cx);
    });
    assert!(main.debug_bounds("shell-update-banner").is_none());
    let repeat = main.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.apply_startup_release_check(
                "1.0.0",
                Some(r#"{"tag_name":"v1.2.0"}"#.into()),
                cx,
            )
        })
    });
    assert!(!repeat);

    // When autoUpdateEnabled is false, startup check skips even a brand-new version
    let skipped = main.update(|_, cx| {
        shell.update(cx, |s, cx| {
            if let Some(rt) = s.settings_runtime.as_mut() {
                rt.update_settings(|cfg| {
                    cfg.extras.insert(
                        "systemPrefs".into(),
                        serde_json::json!({ "autoUpdateEnabled": false }),
                    );
                })
                .unwrap();
            }
            s.apply_startup_release_check(
                "1.0.0",
                Some(r#"{"tag_name":"v2.0.0"}"#.into()),
                cx,
            )
        })
    });
    assert!(!skipped);
}

#[::core::prelude::v1::test]
fn domain_settings_14_fields_roundtrip_and_recording_search() {
    use crate::chrome::settings::{SettingsPlatform, filter_settings_search_catalog};

    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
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
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.active_tab = SettingsTab::Terminal;
            v.state.terminal_link_modifier = "ctrl";
            v.state.terminal_local_shell_args = "-l -i".into();
            v.state.terminal_local_start_dir = "/tmp".into();
            v.state.terminal_temp_allow_legacy_algorithms = true;
            v.state.terminal_temp_network_device_mode = true;
            v.state.terminal_x11_display = "localhost:10.0".into();
            v.state.terminal_show_host_info_bar = false;
            v.state.terminal_host_info_bar_title_mode = "label";
            v.state.terminal_server_stats_refresh_interval = 12;
            v.state.terminal_clear_wipes_scrollback = false;
            v.state.terminal_osc52_clipboard = "read-write";
            v.state.terminal_show_line_timestamps = true;
            v.state.local_shell_side_panel_auto_open = true;
            v.state.local_shell_side_panel_tab = "ai";
            v.state.default_proxy_profile_id = Some("proxy-1".into());
            v.persist_settings(&*cx);
            cx.notify();
        });
        w.render_frame(cx);
    });

    // Verify persistence to disk
    let reloaded = SettingsRuntime::open_in_dir(dir.path().to_path_buf()).unwrap();
    let cfg = reloaded.settings();
    assert_eq!(cfg.terminal_settings.link_modifier, "ctrl");
    assert_eq!(cfg.terminal_settings.local_shell_args, vec!["-l", "-i"]);
    assert_eq!(cfg.terminal_settings.local_start_dir, "/tmp");
    assert!(cfg.terminal_settings.temporary_connections_allow_legacy_algorithms);
    assert!(cfg.terminal_settings.temporary_connections_network_device_mode);
    assert_eq!(cfg.terminal_settings.x11_display, "localhost:10.0");
    assert!(!cfg.terminal_settings.show_host_info_bar);
    assert_eq!(cfg.terminal_settings.host_info_bar_title_mode, "label");
    assert_eq!(cfg.terminal_settings.server_stats_refresh_interval, 12);
    assert!(!cfg.terminal_settings.clear_wipes_scrollback);
    assert_eq!(cfg.terminal_settings.osc52_clipboard, "read-write");
    assert!(cfg.terminal_settings.show_line_timestamps);
    assert!(cfg.local_shell_side_panel_auto_open);
    assert_eq!(cfg.local_shell_side_panel_auto_open_tab.as_deref(), Some("ai"));
    assert_eq!(cfg.default_proxy_profile_id.as_deref(), Some("proxy-1"));
    assert!(cfg.extras["systemPrefs"].get("rdRecordingFormat").is_none());

    // Verify search catalog indexes the new settings
    for query in [
        "clear wipes scrollback",
        "osc52",
        "x11 display",
        "biometric unlock",
        "recording format",
    ] {
        let hits = filter_settings_search_catalog(query, SettingsPlatform::Linux, 10);
        assert!(!hits.is_empty(), "expected search hit for {query}");
    }
}

#[::core::prelude::v1::test]
fn host_open_reuses_live_session_and_opens_new_on_config_drift() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(dir.path());
    let first = main.update(|w, cx| {
        let res = shell.update(cx, |s, cx| {
            let mut host = netcatty_domain::models::Host::default();
            host.id = "vault-local-1".into();
            host.label = "Local Test".into();
            host.protocol = Some(netcatty_domain::models::HostProtocol::BuiltIn(
                netcatty_domain::models::BuiltInHostProtocol::Local,
            ));
            host.hostname = "localhost".into();
            if let Some(vr) = s.vault_runtime.as_mut() {
                let mut payload = vr.payload().clone();
                payload.hosts.push(host);
                vr.replace_payload(payload).unwrap();
            }
            s.handle_ai_host_open(&serde_json::json!({ "hostId": "vault-local-1" }), cx)
        });
        w.render_frame(cx);
        res
    });
    assert_eq!(first["ok"], true);
    assert_eq!(first["reused"], false);
    let sid1 = first["sessionId"].as_str().unwrap().to_owned();

    // Second call for the same unchanged host reuses the live session
    let second = main.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_ai_host_open(&serde_json::json!({ "hostId": "vault-local-1" }), cx)
        })
    });
    assert_eq!(second["ok"], true);
    assert_eq!(second["reused"], true);
    assert_eq!(second["sessionId"].as_str(), Some(sid1.as_str()));

    // Config drift (changing starting directory) opens a fresh session
    let third = main.update(|w, cx| {
        let res = shell.update(cx, |s, cx| {
            if let Some(vr) = s.vault_runtime.as_mut() {
                let mut payload = vr.payload().clone();
                payload.hosts[0].local_start_dir = Some("/tmp".into());
                vr.replace_payload(payload).unwrap();
            }
            s.handle_ai_host_open(&serde_json::json!({ "hostId": "vault-local-1" }), cx)
        });
        w.render_frame(cx);
        res
    });
    assert_eq!(third["ok"], true);
    assert_eq!(third["reused"], false);
    assert_ne!(third["sessionId"].as_str(), Some(sid1.as_str()));
}

#[::core::prelude::v1::test]
fn inline_tab_rename_mounts_inside_top_tabs_without_modal_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut main) = window(dir.path());
    let tab_id = main.update(|w, cx| {
        let tid = shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            let tid = s.active_tab_id.clone();
            s.begin_session_name(&tid, w, cx);
            tid
        });
        w.render_frame(cx);
        tid
    });
    assert!(
        main.debug_bounds("tab-inline-rename").is_some(),
        "expected SessionInlineRenameInput mounted inline inside top_tabs"
    );
    assert!(
        main.debug_bounds("session-rename-dialog").is_none(),
        "tab rename must not open modal session-rename-dialog"
    );
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            if let Some(field) = s.inline_rename_field_for_tab(&tab_id) {
                field.update(cx, |input, cx| input.set_value("Renamed Tab", w, cx));
            }
            s.handle_top_tabs_action(TopTabsAction::CommitInlineRename, w, cx);
        });
        w.render_frame(cx);
    });
    assert!(main.debug_bounds("tab-inline-rename").is_none());
    main.read(|cx| {
        let title = shell
            .read(cx)
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.title.clone());
        assert_eq!(title.as_deref(), Some("Renamed Tab"));
    });
}

#[::core::prelude::v1::test]
fn release_notice_reopens_throttles_checks_and_syncs_dismissal_between_windows() {
    let dir=tempfile::tempdir().unwrap();
    let (app,shell,mut main)=window(dir.path());
    let announcement=netcatty_domain::release_check::parse_github_release(r#"{"tag_name":"v2.5.1"}"#).unwrap();
    let (settings,view)=main.update(|w,cx|{
        shell.update(cx,|s,cx|{
            s.settings_runtime.as_mut().unwrap().record_release(&announcement,1000).unwrap();
            assert!(!s.prepare_startup_check("2.0",3_600_999,cx));
            assert_eq!(cx.global::<AvailableUpdateState>().latest_version.as_deref(),Some("2.5.1"));
            assert!(s.prepare_startup_check("2.0",3_601_000,cx));
            s.open_settings(w,cx);
        });
        let settings=shell.read(cx).settings_window(cx).unwrap();
        let view=settings.update(cx,|root,_,cx|{
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<SettingsWindowView>().unwrap()
        }).unwrap();
        (settings,view)
    });
    let mut ui=VisualTestContext::from_window(settings,&app);
    let version=||view.read_with(&main,|v,_|v.state.update_download.version.clone());
    assert_eq!(version().as_deref(),Some("2.5.1"));
    ui.update(|_,cx|{
        shell.update(cx,|s,cx|s.dismiss_update_banner(cx));
    });
    ui.run_until_parked();
    assert_eq!(version(),None);
    ui.update(|_,cx|{
        view.update(cx,|v,cx|{
            v.apply_release_check("2.0",Some(r#"{"tag_name":"v2.5.1"}"#.into()),cx);
            assert_eq!(v.state.update_download.phase,UpdatePhase::Idle);
            assert!(v.state.update_status.is_some());
        });
    });
    ui.run_until_parked();
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(4999));
    assert!(view.read_with(&ui,|v,_|v.state.update_status.is_some()));
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1));
    ui.run_until_parked();
    assert!(view.read_with(&ui,|v,_|v.state.update_status.is_none()));
    ui.update(|_,cx|{
        shell.update(cx,|s,cx|{
            assert!(s.apply_startup_release_check("2.0",Some(r#"{"tag_name":"v2.6.0"}"#.into()),cx));
        });
    });
    ui.run_until_parked();
    assert_eq!(version().as_deref(),Some("2.6.0"));
}

#[::core::prelude::v1::test]
fn release_notice_failed_response_keeps_cache_and_respects_other_window_toggle(){
    let dir=tempfile::tempdir().unwrap();
    let (_app,shell,mut main)=window(dir.path());
    main.update(|_,cx|{
        let pending=ReleaseCheckEpoch::begin(cx);
        let manual=ReleaseCheckEpoch::begin(cx);
        assert!(!pending.current(cx) && manual.current(cx));
        shell.update(cx,|s,cx|{
            let root=s.settings_runtime.as_ref().unwrap().root_dir().to_owned();
            let mut panel=SettingsRuntime::open_in_dir(root.clone()).unwrap();
            let release=netcatty_domain::release_check::parse_github_release(r#"{"tag_name":"v2.0"}"#).unwrap();
            panel.record_release(&release,1000).unwrap();
            assert!(!s.apply_startup_release_check("1.0",Some("invalid".into()),cx));
            let unchanged=SettingsRuntime::open_in_dir(root).unwrap();
            assert_eq!(unchanged.cached_release(3_601_000),Some((release,false)));
            panel.update_settings(|cfg|{cfg.extras.insert("systemPrefs".into(),serde_json::json!({"autoUpdateEnabled":false}));}).unwrap();
            assert!(!s.prepare_startup_check("1.0",3_601_000,cx));
            assert!(!s.apply_startup_release_check("1.0",Some(r#"{"tag_name":"v3.0"}"#.into()),cx));
            assert!(cx.try_global::<AvailableUpdateState>().is_none_or(|u|u.latest_version.is_none()));
        });
    });
}

#[::core::prelude::v1::test]
fn release_check_settings_update_card_257_258_259_renders_across_all_phases() {
    use netcatty_domain::release_check::{UpdateAsset, UpdateDownload};

    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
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
    let mut ui = VisualTestContext::from_window(settings, &app);
    let render_with = |ui: &mut VisualTestContext, mutate: fn(&mut SettingsWindowView)| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.active_tab = SettingsTab::System;
                mutate(v);
                cx.notify();
            });
            w.render_frame(cx);
        });
    };

    // 1. Idle: live version shown, no status/progress, Check button shown.
    render_with(&mut ui, |v| {
        v.state.update_download = UpdateDownload::default();
        v.state.update_status = None;
        v.state.update_asset = None;
    });
    assert!(ui.debug_bounds("sys-update-version").is_some());
    assert!(ui.debug_bounds("sys-update-status").is_none());
    assert!(ui.debug_bounds("sys-update-progress").is_none());
    assert!(ui.debug_bounds("sys-check-update").is_some());
    assert!(ui.debug_bounds("sys-install-update").is_none());
    assert!(ui.debug_bounds("sys-download-update").is_none());
    assert!(ui.debug_bounds("sys-open-releases").is_none());

    // 2. Checking: disabled spinner button only, status hidden.
    render_with(&mut ui, |v| {
        v.state.update_download = UpdateDownload {
            phase: UpdatePhase::Checking,
            ..Default::default()
        };
    });
    assert!(ui.debug_bounds("sys-update-status").is_none());
    assert!(ui.debug_bounds("sys-check-update").is_some());

    // 3. UpToDate: status shown, no progress, Check button only.
    render_with(&mut ui, |v| {
        v.state.update_download = UpdateDownload::default();
        v.state.update_status = Some("You’re up to date.".into());
    });
    assert!(ui.debug_bounds("sys-update-status").is_some());
    assert!(ui.debug_bounds("sys-update-progress").is_none());
    assert!(ui.debug_bounds("sys-check-update").is_some());
    assert!(ui.debug_bounds("sys-open-releases").is_none());

    // 4. Available with asset (even when update_status is None): status + Check + Download + Releases.
    render_with(&mut ui, |v| {
        v.state.update_download = UpdateDownload {
            phase: UpdatePhase::Available,
            version: Some("2.0.0".into()),
            ..Default::default()
        };
        v.state.update_status = None;
        v.state.update_asset = Some(UpdateAsset {
            name: "Netcatty-2.0.0.tar.gz".into(),
            url: "https://github.com/binaricat/Netcatty/releases/download/v2.0.0/pkg".into(),
            size: 1024,
            sha256: "0".repeat(64),
        });
    });
    assert!(ui.debug_bounds("sys-update-status").is_some());
    assert!(ui.debug_bounds("sys-update-progress").is_none());
    assert!(ui.debug_bounds("sys-check-update").is_some());
    assert!(ui.debug_bounds("sys-download-update").is_some());
    assert!(ui.debug_bounds("sys-open-releases").is_some());
    assert!(ui.debug_bounds("sys-install-update").is_none());

    // 5. Downloading (even when update_status is None): status + progress bar, buttons hidden.
    render_with(&mut ui, |v| {
        v.state.update_download = UpdateDownload {
            phase: UpdatePhase::Downloading,
            percent: 55,
            version: Some("2.0.0".into()),
            ..Default::default()
        };
        v.state.update_status = None;
    });
    assert!(ui.debug_bounds("sys-update-status").is_some());
    assert!(ui.debug_bounds("sys-update-progress").is_some());
    assert!(ui.debug_bounds("sys-check-update").is_none());
    assert!(ui.debug_bounds("sys-install-update").is_none());
    assert!(ui.debug_bounds("sys-download-update").is_none());

    // 6. Ready (even when update_status is None): status + Install button, progress & check hidden.
    render_with(&mut ui, |v| {
        v.state.update_download = UpdateDownload {
            phase: UpdatePhase::Ready,
            percent: 100,
            version: Some("2.0.0".into()),
            ..Default::default()
        };
        v.state.update_status = None;
    });
    assert!(ui.debug_bounds("sys-update-status").is_some());
    assert!(ui.debug_bounds("sys-update-progress").is_none());
    assert!(ui.debug_bounds("sys-check-update").is_none());
    assert!(ui.debug_bounds("sys-install-update").is_some());

    // 7. Error with asset: status + Check + Download Now + Release Notes, Install hidden.
    render_with(&mut ui, |v| {
        v.state.update_download = UpdateDownload {
            phase: UpdatePhase::Error,
            error: Some("Download failed".into()),
            version: Some("2.0.0".into()),
            ..Default::default()
        };
        v.state.update_status = None;
    });
    assert!(ui.debug_bounds("sys-update-status").is_some());
    assert!(ui.debug_bounds("sys-update-progress").is_none());
    assert!(ui.debug_bounds("sys-check-update").is_some());
    assert!(ui.debug_bounds("sys-download-update").is_some());
    assert!(ui.debug_bounds("sys-open-releases").is_some());
    assert!(ui.debug_bounds("sys-install-update").is_none());

    app.quit();
}

