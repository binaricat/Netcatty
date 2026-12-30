use super::ui_test_support::{click, scroll_click};
use super::*;
use gpui_kit::test::TestWindowExt;

// Real package workers wake the UI from a different thread. GPUI's
// deterministic scheduler otherwise captures a backtrace on every wake.
fn window(root: &std::path::Path) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    window_in_locale(root, "en")
}

fn window_in_locale(
    root: &std::path::Path,
    locale: &'static str,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    // Use a per-profile locale, including on restart. The original source
    // translates its controls, so relying on the OS language breaks selectors.
    SettingsRuntime::open_in_dir(root.to_owned())
        .unwrap()
        .update_settings(|settings| settings.ui_language = locale.into())
        .unwrap();
    let app = super::ui_test_support::test_app();
    app.background_executor.allow_parking();
    super::ui_test_support::window_with_app(root, app)
}

// run_until_parked does not advance the test clock. Even after an input
// is gone its pending 300/500ms caret timers stay queued until time passes.
// Call this AFTER asserting immediate release, before measuring memory.
fn finish_input_cycle(ui: &mut VisualTestContext, cycle: usize) {
    // A test window does not have the platform frame loop. Deliver the queued
    // callbacks before sampling, including viewport updates for a closed view.
    // On macOS the idle timer also reads the preferred locale via Foundation.
    // Provide the same temporary object lifetime as a native event-loop turn.
    let mut tick = || {
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_secs(1));
        ui.run_until_parked();
        ui.update(|window, cx| window.simulate_next_frame(cx));
        ui.run_until_parked();
    };
    #[cfg(target_os = "macos")]
    objc2::rc::autoreleasepool(|_| tick());
    #[cfg(not(target_os = "macos"))]
    tick();
    if cycle % 10 == 0 {
        #[cfg(target_os = "macos")]
        crate::runtime::plugin_test_memory::report();
    }
}

#[track_caller]
fn wait_for(ui: &mut VisualTestContext, test: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if test(ui) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Plugin settings did not finish updating"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn click_sqlite_save_as(ui: &mut VisualTestContext) {
    const ITEM: &str = "plugin-button-Save SQLite As...";
    wait_for(ui, |ui| ui.debug_bounds(ITEM).is_some());
    // The connected workbench has more actions than fit in the popup.
    let menu = ui.debug_bounds("plugin-popover").unwrap();
    if !menu.contains(&ui.debug_bounds(ITEM).unwrap().center()) {
        ui.simulate_event(ScrollEvent {
            position: menu.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
            ..Default::default()
        });
        wait_for(ui, |ui| {
            ui.debug_bounds(ITEM)
                .is_some_and(|b| menu.contains(&b.center()))
        });
    }
    click(ui, ITEM);
}

#[::core::prelude::v1::test]
fn original_theme_package_installs_toggles_and_uninstalls_from_settings() {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("forest.ncpkg");
    std::fs::write(
        &package,
        include_bytes!("../../../crates/netcatty-transport/tests/fixtures/forest-theme-pack.ncpkg"),
    )
    .unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-plugins");
    click(&mut settings, "plugins-browse-btn");
    click(&mut settings, "plugins-import-pkg");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|_| None);
    settings.run_until_parked();
    click(&mut settings, "plugins-import-pkg");
    app.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.multiple && !options.directories);
        Some(vec![package.clone()])
    });
    let id = "com.netcatty.forest-themes";
    let toggle = "plugin-toggle-com.netcatty.forest-themes";
    let trash = "plugin-uninstall-com.netcatty.forest-themes";
    wait_for(&mut settings, |ui| ui.debug_bounds(toggle).is_some());
    let state = root
        .path()
        .join("plugins/packages-v1")
        .join(id)
        .join("state.json");
    let stored =
        || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&state).unwrap()).unwrap();
    assert_eq!(stored()["enabled"], false);
    click(&mut settings, toggle);
    wait_for(&mut settings, |ui| stored()["enabled"] == true && ui.debug_bounds("plugin-actions-com.netcatty.forest-themes-true").is_some());
    scroll_click(&mut settings, trash);
    click(&mut settings, "plugin-remove-cancel");
    assert!(state.is_file());
    scroll_click(&mut settings, trash);
    click(&mut settings, "plugin-remove-submit");
    wait_for(&mut settings, |ui| {
        !state.exists() && ui.debug_bounds(toggle).is_none()
    });
}

#[::core::prelude::v1::test]
fn plugin_marketplace_github_review_and_audit_logging_end_to_end() {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("forest.ncpkg");
    std::fs::write(
        &package,
        include_bytes!("../../../crates/netcatty-transport/tests/fixtures/forest-theme-pack.ncpkg"),
    )
    .unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));

    // 1. Open Plugins tab, enable local plugin audit logs, verify logs/ file output on revoke
    click(&mut settings, "settings-tab-plugins");
    click(&mut settings, "plugins-logs-configure");
    click(&mut settings, "plugins-debug-logs");
    settings.update(|w, cx| w.render_frame(cx));

    // Import forest theme pack so we have an installed plugin
    click(&mut settings, "plugins-browse-btn");
    click(&mut settings, "plugins-import-pkg");
    app.simulate_path_prompt_response(|_| Some(vec![package.clone()]));
    let id = "com.netcatty.forest-themes";
    let revoke_btn = "plugin-perm-revoke-com.netcatty.forest-themes";
    wait_for(&mut settings, |ui| ui.debug_bounds(revoke_btn).is_some());

    // 2. Click "Revoke all" -> writes persisted audit file + JSONL log file under plugins/logs/host-v1/
    scroll_click(&mut settings, revoke_btn);
    let audit_file = root.path().join("plugins/audit").join(format!("{id}.json"));
    let log_file = root.path().join("plugins/logs/host-v1/plugin-host.jsonl");
    wait_for(&mut settings, |_| audit_file.is_file() && log_file.is_file());
    let audit_raw = std::fs::read_to_string(&audit_file).unwrap();
    assert!(audit_raw.contains("\"event\": \"revoke\""));
    let log_raw = std::fs::read_to_string(&log_file).unwrap();
    assert!(log_raw.contains("revoke"));
    assert!(log_raw.contains(id));

    // 3. Switch to Official Marketplace -> card grid -> open detail -> back
    scroll_click(&mut settings, "plugins-subtabs-marketplace");
    let db_card = "plugins-market-card-com.binaricat.netcatty-database";
    wait_for(&mut settings, |ui| ui.debug_bounds(db_card).is_some());
    click(&mut settings, db_card);
    wait_for(&mut settings, |ui| ui.debug_bounds("plugins-market-back").is_some());
    click(&mut settings, "plugins-market-back");
    wait_for(&mut settings, |ui| ui.debug_bounds(db_card).is_some());

    // 4. Open GitHub Install dialog -> starts in Step 1 (Download & inspect), cancel cleanly
    click(&mut settings, "plugins-market-github");
    wait_for(&mut settings, |ui| ui.debug_bounds("plugin-github-confirm").is_some());
    assert!(settings.debug_bounds("plugin-github-trust").is_none());
    click(&mut settings, "plugin-github-cancel");
    wait_for(&mut settings, |ui| ui.debug_bounds("plugin-github-confirm").is_none());
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_DATABASE_NCPKG to the Database source package"]
fn database_sidebar_follows_the_active_plugin_page() {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
    use crate::runtime::plugin_host_views as views;
    use netcatty_transport::traits::PluginHostService;
    let package = std::env::var_os("NETCATTY_DATABASE_NCPKG").unwrap();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    runtime.block_on(async {
        let entry = host
            .install_ncpkg(std::path::Path::new(&package))
            .await
            .unwrap();
        host.set_enabled(&entry.id, true).await.unwrap();
    });
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let view = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs.plugin_pages[0].clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    wait_for(&mut ui, |ui| {
        ui.read(|cx| {
            views::active_sidebar_tools(cx)
                .and_then(|(_, tools)| tools.snapshot())
                .is_some_and(|s| s.tools.len() == 7)
        })
    });
    for round in 1..=100 {
        click(&mut ui, "top-tabs-ai");
        let weak = ui.read(|cx| views::assistant(&view, cx).unwrap().downgrade());
        assert!(ui.debug_bounds("ai-composer-shell").is_some());
        assert!(ui.debug_bounds("ai-chat-header").is_some());
        use crate::chrome::side_panel::ai_chat::plugin_mounts;
        let owner = ui.update(|w, _| w.window_handle().window_id());
        let fields = ui.read(plugin_mounts);
        assert_eq!(fields.len(), 1);
        assert!(ui.read(|cx| crate::ui_bridge::UiInputRegistry::contains(owner, &fields[0], cx)));
        if round % 10 == 0 {
            click(&mut ui, "plugin-tools");
            assert!(ui.debug_bounds("plugin-tools-list").is_some());
            click(&mut ui, "plugin-tools");
            assert!(ui.debug_bounds("plugin-tools-list").is_none());
            click(&mut ui, "ai-header-history");
            assert!(ui.debug_bounds("ai-composer-shell").is_none());
            click(&mut ui, "ai-header-new-chat");
            assert!(ui.debug_bounds("ai-composer-shell").is_some());
            click(&mut ui, "ai-header-close");
        } else {
            click(&mut ui, "top-tabs-ai");
        }
        ui.run_until_parked();
        assert!(weak.upgrade().is_none());
        assert!(ui.read(plugin_mounts).is_empty());
        assert!(!ui.read(|cx| crate::ui_bridge::UiInputRegistry::contains(owner, &fields[0], cx)));
        finish_input_cycle(&mut ui, round);
        assert!(ui.debug_bounds("ai-composer-shell").is_none());
        if round % 10 == 0 {
            eprintln!("closed {round}");
        }
    }
    click(&mut ui, "top-tabs-ai");
    ui.update(|_, cx| views::update_visibility(false, true, cx));
    assert!(ui.read(|cx| views::assistant(&view, cx).is_none()));
    wait_for(&mut ui, |_| {
        host.ai_broker().sidebar_snapshot().tools.is_empty()
    });
    drop(host);
    drop(runtime);
    close_plugin_window(app, shell, ui);
}

fn close_plugin_window(
    app: TestAppContext,
    shell: Entity<NetcattyShell>,
    mut ui: VisualTestContext,
) {
    // The shell idle loop observes a weak window from a timer. Simulate
    // closing that window before ending the test clock, as on app shutdown.
    ui.update(|w, _| w.remove_window());
    let weak = shell.downgrade();
    drop(ui);
    drop(shell);
    app.update(|_| {});
    app.background_executor
        .advance_clock(std::time::Duration::from_secs(1));
    app.run_until_parked();
    assert!(weak.upgrade().is_none());
    app.quit();
    // Dropping the app can enqueue cancellation of foreground tasks. Keep
    // the test dispatcher alive until those cancellations have run.
    let dispatcher = app.dispatcher.clone();
    drop(app);
    dispatcher.run_until_parked();
}

#[::core::prelude::v1::test]
#[ignore = "build examples/plugins/palette-shelf and set NETCATTY_PALETTE_NCPKG"]
fn plugin_composed_list_scrolls_and_releases_previous_rows() {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
    use crate::runtime::plugin_host_views as views;
    use netcatty_domain::plugin_semantic::SemanticView;
    use netcatty_transport::traits::PluginHostService;
    fn has_text(v: &SemanticView, id: &str, value: &str) -> bool {
        let node = v.node(id).unwrap();
        node.text == value || node.children.iter().any(|id| has_text(v, id, value))
    }
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let package = std::env::var_os("NETCATTY_PALETTE_NCPKG").unwrap();
    let id = runtime.block_on(async {
        let entry = host
            .install_ncpkg(std::path::Path::new(&package))
            .await
            .unwrap();
        host.set_enabled(&entry.id, true).await.unwrap();
        entry.id
    });
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let view = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs.plugin_pages[0].clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    let shown = |ui: &mut VisualTestContext, value: &str| {
        ui.read(|cx| {
            views::semantic_state(&view, cx)
                .is_some_and(|v| v.roots().iter().any(|i| has_text(&v, i, value)))
        })
    };
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-button-Pick 2").is_some()
    });
    assert!(!shown(&mut ui, "Pick 101"));
    click(&mut ui, "plugin-button-Pick 2");
    wait_for(&mut ui, |ui| shown(ui, "Selected 2"));
    for round in 0..100 {
        let before =
            ui.read(|cx| std::sync::Arc::downgrade(&views::semantic_state(&view, cx).unwrap()));
        let position = ui.debug_bounds("plugin-scroll").unwrap().center();
        let (delta, label) = if round % 2 == 0 {
            (-4000., "Pick 101")
        } else {
            (4000., "Pick 1")
        };
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        wait_for(&mut ui, |ui| shown(ui, label));
        assert!(shown(&mut ui, "Selected 2"));
        assert!(before.upgrade().is_none());
        if (round + 1) % 10 == 0 {
            eprintln!("scrolled {}", round + 1);
        }
    }
    let (mount, tree) = ui.read(|cx| {
        (
            views::mount(&view, cx),
            std::sync::Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
        )
    });
    runtime.block_on(host.set_enabled(&id, false)).unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none()
    });
    app.quit();
}

// Scoped to the disposable GPUI app that installs this fixture.
pub(super) struct MonitorLookupAttempts(pub(super) std::cell::Cell<usize>);
impl gpui_kit::Global for MonitorLookupAttempts {}

mod quit;
mod react_source;
mod source_connection;
mod source_live;
mod source_drag;
mod source_focus;
mod source_monitor;
mod source_upgrade;
mod source_notebook;
mod source_popover;
mod source_rows;
mod source_sample;
mod viewport;
mod interaction;
mod visibility;

mod preferences;

#[::core::prelude::v1::test]
fn plugin_request_receiver_ends_with_shell_or_app() {
    for held_until_quit in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        // Keep the same senders that a worker and the process-wide dispatcher
        // can retain after this plugin window goes away.
        let bridge = ui.read(|cx| shell.read(cx).side_panel_state.ai.read_tools.clone().unwrap());
        assert_eq!(bridge.listener_status(), (false, false));
        let (sender, receiver) = tokio::sync::mpsc::channel(1);
        ui.update(|w, cx| {
            shell.update(cx, |_, cx| NetcattyShell::listen_for_plugin_requests(receiver, w, cx));
        });
        ui.run_until_parked();
        assert!(!sender.is_closed());
        if held_until_quit {
            app.quit();
            assert!(sender.is_closed(), "receiver survived app shutdown");
            assert_eq!(bridge.listener_status(), (true, true), "app shutdown");
            drop(shell);
        } else {
            ui.update(|w, _| w.remove_window());
            drop(ui);
            drop(shell);
            app.update(|_| {});
            app.run_until_parked();
            assert!(sender.is_closed(), "receiver survived shell release");
            assert_eq!(bridge.listener_status(), (true, true), "shell release");
            app.quit();
        }
    }
}
mod official_v2;
