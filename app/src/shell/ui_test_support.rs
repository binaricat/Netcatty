use super::*;
use gpui_kit::test::TestWindowExt;
pub(super) mod zmodem;

pub(super) const SELECT_ALL: &str = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };

pub(super) fn connection_action(ui: &mut VisualTestContext, key: &'static str) -> &'static str {
    let label = ui.read(netcatty_ui::i18n::Messages::current).text(key);
    // GPUI's debug_bounds requires a static selector, so build it once before polling.
    Box::leak(format!("connection-action-{label}").into_boxed_str())
}

pub(super) fn split_right(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    source: &Entity<netcatty_terminal::TerminalSessionEntity>,
) -> Entity<netcatty_terminal::TerminalSessionEntity> {
    ui.update(|_, cx| shell.update(cx, |s, cx| s.on_split_action(true, cx)));
    ui.read(|cx| {
        let s = shell.read(cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let ws = workspace.read(cx);
        assert_eq!(ws.focused_session_id, source.read(cx).session_id);
        assert_eq!(ws.panes.len(), 2);
        assert!(ws.panes.contains_key(&ws.focused_session_id));
        let id = ws.panes.keys().find(|id| **id != ws.focused_session_id).unwrap();
        s.workspace_controller.sessions.get_session(id).unwrap()
    })
}

pub(super) fn wait(
    ui: &mut VisualTestContext,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(17);
    loop {
        ui.cx.background_executor.advance_clock(Duration::from_millis(25));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if done(ui) {
            return;
        }
        assert!(Instant::now() < deadline, "{label}");
        std::thread::sleep(Duration::from_millis(12));
    }
}

// Headless windows render on demand and freeze their clock. Keep both
// moving between user actions so queued focus changes and expired dispatch
// records do not accumulate in long runs. Assert panel release separately.
pub(super) fn advance_between_actions(ui: &mut VisualTestContext) {
    ui.update(|w, cx| w.simulate_next_frame(cx));
    ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(1));
    ui.run_until_parked();
}

pub(super) fn click(ui: &mut VisualTestContext, id: &'static str) {
    let handle = ui.update(|window, _| window.window_handle());
    let point = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    ui.simulate_event(MouseMoveEvent {
        position: point,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: point,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: point,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    let _ = ui.cx.update_window(handle, |_, w, cx| w.render_frame(cx));
}
pub(super) fn menu(ui: &mut VisualTestContext, selector: &'static str) {
    ui.update(|w, cx| w.render_frame(cx));
    let p = ui.debug_bounds(selector).unwrap_or_else(|| panic!("missing right-click target {selector}")).center();
    ui.simulate_event(MouseDownEvent {
        position: p,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: p,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
}

/// A real PTY can wake the test executor on another thread during window shutdown.
/// Dispatch those callbacks in arrival order. GPUI 0.3.15's randomized test queue
/// otherwise takes its RNG and queue locks in opposite orders during a timed shutdown.
pub(super) fn window(
    root: &std::path::Path,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    window_with_app(root, test_app())
}

pub(super) fn test_app() -> TestAppContext {
    let mut config = test_scheduler::TestSchedulerConfig::with_seed(0);
    config.randomize_order = false;
    let scheduler = Arc::new(test_scheduler::TestScheduler::new(config));
    let dispatcher = gpui_kit::TestDispatcher::from_scheduler(scheduler);
    TestAppContext::build(dispatcher, None)
}

// Opt in per TestAppContext. Other UI tests deliberately exercise live services.
pub(super) struct OfflineHome(pub(super) std::path::PathBuf);
impl Global for OfflineHome {}

pub(super) fn offline_window(root: &std::path::Path) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    offline_window_with_vault(root, VaultRuntime::open_in_dir(root.to_owned(), true).unwrap())
}

pub(super) fn offline_window_with_vault(
    root: &std::path::Path,
    vault: VaultRuntime,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    let test = test_app();
    test.update(|cx| cx.set_global(OfflineHome(root.to_owned())));
    window_with_vault(root, test, vault)
}

#[::core::prelude::v1::test]
fn osc_settings_reopen_with_the_selected_notification_mode() {
    let root = tempfile::tempdir().unwrap();
    for (expected, option, saved) in [
        ("always", "term-osc-notifications-popover-option-1", "unfocused"),
        ("unfocused", "term-osc-notifications-popover-option-2", "off"),
        ("off", "term-osc-notifications-popover-option-0", "always"),
    ] {
        let (app, shell, mut main) = offline_window(root.path());
        let handle = main.update(|w, cx| {
            shell.update(cx, |s, cx| s.open_settings(w, cx));
            shell.read(cx).settings_window(cx).unwrap()
        });
        let mut settings = VisualTestContext::from_window(handle, &app);
        scroll_click(&mut settings, "settings-tab-terminal");
        scroll_click(&mut settings, "term-osc-notifications");
        settings.update(|w, cx| {
            let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
            let view = root.read(cx).view().clone().downcast::<crate::chrome::settings::SettingsWindowView>().unwrap();
            assert_eq!(view.read(cx).state.osc_notifications, expected);
        });
        click(&mut settings, option);
        let runtime = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        assert_eq!(runtime.settings().terminal_settings.osc_notifications, saved);
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn offline_vault_fixture_preflight() {
    use super::app_lock_system_auth::{SystemAuthProvider, UnsupportedSystemAuthProvider};
    let root = tempfile::tempdir().unwrap();
    let vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let other = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    assert!(!Arc::ptr_eq(vault.secrets(), other.secrets()));
    assert!(vault.payload().hosts.is_empty());
    assert!(!UnsupportedSystemAuthProvider.get_status().supported);
    let home = root.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let local = LiveSftpController::with_local_home(home.clone());
    let path = futures::executor::block_on(local.home_dir("local")).unwrap();
    assert_eq!(std::path::Path::new(&path), home);
    assert!(futures::executor::block_on(local.home_dir("unregistered")).is_err());
}

#[::core::prelude::v1::test]
fn offline_vault_nested_indent_and_editor_grid_breakpoints() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    for (id, group) in [("A", None), ("B", None), ("C", None), ("D", None),
        ("E", Some("Lab")), ("F", Some("Lab/West")), ("G", Some("Lab/West/Dev"))] {
        vault.upsert_host(netcatty_domain::models::Host {
            id: id.into(), label: id.into(), hostname: "127.0.0.1".into(),
            group: group.map(String::from), ..Default::default()
        }).unwrap();
    }
    drop(vault);
    let (app, shell, mut ui) = offline_window(root.path());
    for multi in [false, true] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
                s.vault_tree_expanded_paths = ["Lab", "Lab/West", "Lab/West/Dev"].map(String::from).into();
                s.vault_multi_select = multi;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        for (row, avatar, x) in [
            ("vault-tree-host-A", "vault-tree-avatar-A", 28.),
            ("vault-tree-host-E", "vault-tree-avatar-E", 44.),
            ("vault-tree-host-F", "vault-tree-avatar-F", 60.),
            ("vault-tree-host-G", "vault-tree-avatar-G", 76.),
        ] {
            let bounds = ui.debug_bounds(row).expect(row);
            let icon = ui.debug_bounds(avatar).expect(avatar);
            assert_eq!(icon.left() - bounds.left(), px(x), "{row} multi={multi}");
            assert_eq!(icon.size, size(px(24.), px(24.)));
        }
    }
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.vault_multi_select = false;
        s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Grid), w, cx);
    }));
    let check_grid = |ui: &mut VisualTestContext, width: f32, columns: usize| {
        ui.simulate_resize(size(px(width), px(1000.)));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let cards = ["vault-host-card-A", "vault-host-card-B", "vault-host-card-C", "vault-host-card-D"]
            .map(|id| ui.debug_bounds(id).expect(id));
        let top = cards.iter().map(|b| b.top()).min().unwrap();
        assert_eq!(cards.iter().filter(|b| b.top() == top).count(), columns, "{width}: {cards:?}");
    };
    // 208 sidebar + 48 insets, then 220 per card and 12 per gap.
    let thresholds = [(1172., 4), (1171., 3), (940., 3), (939., 2), (708., 2), (707., 1)];
    for (width, columns) in thresholds {
        check_grid(&mut ui, width, columns);
    }
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_edit_host_aside("A".into(), w, cx)));
    let mut wide_label = None;
    for (width, columns) in thresholds.map(|(w, n)| (w + 420., n)).into_iter().chain([(900., 1), (800., 1)]) {
        check_grid(&mut ui, width, columns);
        let row = ui.debug_bounds("host-port-row").unwrap();
        let label = ui.debug_bounds("host-port-label").unwrap();
        let input = ui.debug_bounds("host-port-input").unwrap();
        assert_eq!(*wide_label.get_or_insert(label.size), label.size, "{width}");
        assert!(input.size.width >= px(48.), "{width}: {input:?}");
        assert!(row.right() <= px(width) && row.left() >= px(0.) && row.bottom() <= px(1000.));
        assert!(label.right() < input.left() && input.right() <= row.right());
        for field in [label, input] {
            assert!(field.left() >= row.left() && field.top() >= row.top() && field.bottom() <= row.bottom());
            assert!(field.size.width > px(0.) && field.size.height > px(0.));
        }
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn offline_vault_start_paint_navigate_quit() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    for name in ["Alpha", "Beta"] {
        vault.upsert_host(netcatty_domain::models::Host {
            id: name.into(), label: name.into(), hostname: "127.0.0.1".into(),
            ..Default::default()
        }).unwrap();
    }
    drop(vault);
    let test = test_app();
    test.update(|cx| cx.set_global(OfflineHome(home.clone())));
    let (app, shell, mut ui) = window_with_app(root.path(), test);
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        let s = shell.read(cx);
        assert_eq!(s.settings_runtime.as_ref().unwrap().root_dir(), root.path());
        assert_eq!(s.vault_runtime.as_ref().unwrap().root_dir(), root.path());
        assert!(s.sidepanel_controller.is_none());
        assert!(!s.system_auth_provider.get_status().supported);
        assert!(!s.forward_autostart_pending && s.pending_deep_links.is_empty());
        let local = TokioRuntime::handle(cx).block_on(s.sftp_controller.home_dir("local")).unwrap();
        assert_eq!(std::path::Path::new(&local), home);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        shell.update(cx, |s, cx| s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Grid), w, cx));
        w.render_frame(cx);
        assert!(!w.painted_quads().is_empty());
    });
    assert!(ui.debug_bounds("vault-host-card-Alpha").is_some());
    click(&mut ui, "vault-nav-notes");
    ui.read(|cx| assert_eq!(shell.read(cx).vault_nav_section, VaultNavSection::Notes));
    assert!(ui.debug_bounds("vault-host-card-Alpha").is_none());
    click(&mut ui, "vault-nav-hosts");
    assert!(ui.debug_bounds("vault-host-card-Beta").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_edit_host_aside("Alpha", w, cx);
            s.aside_label_input.update(cx, |input, cx| input.set_value("Edited Alpha", w, cx));
        });
        w.render_frame(cx);
    });
    click(&mut ui, "host-aside-save-footer");
    app.quit();
    let reopened = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let hosts = &reopened.payload().hosts;
    assert_eq!(hosts.len(), 2);
    assert_eq!(hosts.iter().find(|h| h.id == "Alpha").unwrap().label, "Edited Alpha");
    assert_eq!(hosts.iter().find(|h| h.id == "Beta").unwrap().label, "Beta");
    assert!(!root.path().join("plugins").exists());
}

pub(super) fn window_with_app(
    root: &std::path::Path,
    test: TestAppContext,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    window_with_vault(root, test, VaultRuntime::open_in_dir(root.to_owned(), true).unwrap())
}

pub(super) fn window_with_vault(
    root: &std::path::Path,
    test: TestAppContext,
    vault: VaultRuntime,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    let (handle, shell) = test.update(|cx| {
        gpui_kit::init(cx);
        use crate::chrome::remote_desktop_pane::known_certs::{FixtureCertificateStore, KnownRemoteDesktopCertStore};
        cx.set_global(FixtureCertificateStore(parking_lot::RwLock::new(
            KnownRemoteDesktopCertStore::for_profile(root),
        )));
        cx.set_global(crate::chrome::side_panel::ai_chat::codex_model::FixtureHome(root.join("isolated-codex-config")));
        cx.set_global(crate::chrome::side_panel::ai_chat::agent_discovery::FixtureDirectory(root.join("isolated-agent-bin")));
        netcatty_ui::init_markdown_editor(cx);
        UiInputRegistry::init(cx);
        ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        let appearance = crate::theme::init_appearance(cx);
        let settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1100.), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| {
                cx.new(|cx| {
                    NetcattyShell::with_storage(appearance, Some(vault), Some(settings), window, cx)
                })
            },
        )
        .unwrap()
    });
    let ui = VisualTestContext::from_window(handle, &test);
    (test, shell, ui)
}

pub(super) fn scroll_click(ui: &mut VisualTestContext, id: &'static str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let bounds = ui.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
        let height = ui.update(|w, _| w.viewport_size().height);
        let center = bounds.center();
        let dialog = ui.debug_bounds("ai-provider-editor-body");
        let pane = dialog.or_else(|| ui.debug_bounds("settings-scroll-pane"))
            .filter(|p| center.x >= p.left() && center.x <= p.right());
        let (top, bottom) = pane.map_or((px(45.),height-px(80.)),|p| {
            if dialog.is_some() { (p.top(), p.bottom()) } else { (p.top()+px(12.),p.bottom()-px(32.)) }
        });
        if (top..bottom).contains(&center.y) {
            click(ui, id);
            return;
        }
        assert!(std::time::Instant::now() < deadline,
            "Could not scroll {id} into the settings window: target={bounds:?}, pane={pane:?}, visible={top:?}..{bottom:?}");
        let middle = (top+bottom)*0.5;
        // The settings pane has 24px of horizontal padding. Its gutter always scrolls the
        // parent, even if a code editor or a font list happens to be under the target's x.
        let x = pane.map_or(center.x, |p| p.left()+px(8.));
        let delta = (middle-center.y).clamp(px(-650.),px(650.));
        ui.simulate_event(ScrollEvent {
            position: point(x,middle), delta: ScrollDelta::Pixels(point(px(0.),delta)), ..Default::default()
        });
    }
}

pub(super) fn drag(
    ui: &mut VisualTestContext,
    source: &'static str,
    dest: &'static str,
    edge: Option<bool>,
) {
    let start = ui
        .debug_bounds(source)
        .unwrap_or_else(|| panic!("{source}"))
        .center();
    let bounds = ui.debug_bounds(dest).unwrap_or_else(|| panic!("{dest}"));
    let end = point(
        bounds.center().x,
        edge.map_or(bounds.center().y, |after| {
            if after {
                bounds.bottom() - px(3.)
            } else {
                bounds.top() + px(3.)
            }
        }),
    );
    drag_points(ui, start, end);
}

pub(super) fn drag_points(
    ui: &mut VisualTestContext,
    start: gpui_kit::Point<gpui_kit::Pixels>,
    end: gpui_kit::Point<gpui_kit::Pixels>,
) {
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    for pos in [
        start + point(px(7.), px(1.)),
        end - point(px(1.), px(1.)),
        end,
    ] {
        ui.simulate_event(MouseMoveEvent {
            position: pos,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.simulate_event(MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn offline_vault_search_height_and_navigation_at_two_widths() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    app.background_executor.allow_parking();
    for width in [1300., 820.] {
        ui.simulate_resize(size(px(width), px(760.)));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        for (target, section) in [
            ("vault-nav-hosts", VaultNavSection::Hosts),
            ("vault-nav-keys", VaultNavSection::Keychain),
            ("vault-nav-proxies", VaultNavSection::Proxies),
            ("vault-nav-port", VaultNavSection::PortForwarding),
            ("vault-nav-snippets", VaultNavSection::Scripts),
            ("vault-nav-knownhosts", VaultNavSection::KnownHosts),
            ("vault-nav-logs", VaultNavSection::Logs),
            ("vault-nav-notes", VaultNavSection::Notes),
        ] {
            click(&mut ui, target);
            ui.run_until_parked();
            ui.read(|cx| {
                let state = shell.read(cx);
                assert_eq!(state.vault_nav_section, section);
                assert!(!state.sftp_local_loaded);
            });
            if matches!(section, VaultNavSection::Logs | VaultNavSection::Notes) {
                continue;
            }
            let search = ui.debug_bounds("vault-toolbar-search").expect(target);
            assert_eq!(search.size.height, px(40.), "{target}");
            assert!(search.size.width >= px(100.) && search.right() <= px(width), "{target} {search:?}");
            if section == VaultNavSection::Hosts {
                click(&mut ui, "vault-toolbar-search");
                ui.update(|w, cx| w.input("user@example.invalid", cx));
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                assert!(ui.debug_bounds("vault-search-quick-connect-zap").is_some());
                click(&mut ui, "vault-search-clear");
                ui.read(|cx| assert!(shell.read(cx).vault_search_input.read(cx).value().is_empty()));
            }
        }
    }
    app.quit();
}
