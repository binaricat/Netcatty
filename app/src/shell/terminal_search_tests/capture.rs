//! Reproduce the Electron mock session using restored local panes without
//! launching a shell or reading any user profile.
use super::*;
use crate::runtime::workspace_runtime::RestoredWorkspace;
use gpui_kit::{HeadlessAppContext, InputEvent};

const OUTPUT:&[u8] = b"\x1b[1;32mlab\x1b[0m:\x1b[34m~/demo\x1b[0m $ cat status.log\r\n[09:00] api     \x1b[32mready\x1b[0m\r\n[09:01] worker  \x1b[33mretry\x1b[0m\r\n[09:02] worker  \x1b[32mready\x1b[0m\r\n\x1b[1;32mlab\x1b[0m:\x1b[34m~/demo\x1b[0m $ ";

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_TERMINAL_CAPTURE on macOS"]
fn terminal_parity_capture() {
    capture(Scene::Terminal);
    capture(Scene::Split);
    capture(Scene::TerminalWithTool);
    capture(Scene::HostTree);
    capture(Scene::NetworkDevice);
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_CHAT_CAPTURE on macOS"]
fn chat_parity_capture() {
    capture(Scene::Chat);
    capture(Scene::Catalog);
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_TERMINAL_CAPTURE on macOS"]
fn mixed_desktop_parity_capture() {
    capture(Scene::Mixed);
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_TERMINAL_CAPTURE on macOS"]
fn osc7_setup_parity_capture() {
    capture(Scene::Osc7Setup);
}

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    TerminalWithTool,
    HostTree,
    Osc7Setup,
    NetworkDevice,
    Mixed,
    Terminal,
    Split,
    Chat,
    Catalog,
}

fn capture(scene: Scene) {
    let chat = matches!(scene, Scene::Chat | Scene::Catalog);
    let split = scene == Scene::Split;
    let directory = if chat { "NETCATTY_CHAT_CAPTURE" } else { "NETCATTY_TERMINAL_CAPTURE" };
    let out = std::path::PathBuf::from(std::env::var_os(directory).unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, pane, shell) = app.update(|cx| {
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
        let mut settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        settings
            .update_settings(|s| {
                s.ui_language = "en".into();
                if scene == Scene::Catalog {
                    s.ai.providers = vec![serde_json::json!({
                        "id": "local-fixture",
                        "providerId": "custom",
                        "name": "Lab",
                        "enabled": true,
                        "baseURL": "http://127.0.0.1:1/v1",
                        "defaultModel": "gpt-4o-mini"
                    })];
                    s.ai.active_provider_id = Some("local-fixture".into());
                    s.ai.active_model_id = Some("gpt-4o-mini".into());
                }
            })
            .unwrap();
        let vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
        let (main, shell) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1250.), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| {
                cx.new(|cx| {
                    NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx)
                })
            },
        )
        .unwrap();

        let pane = main
            .update(cx, |_, w, cx| mount_fixture(&shell, split, w, cx))
            .unwrap();
        if matches!(scene, Scene::NetworkDevice | Scene::Osc7Setup) {
            let distro = if scene == Scene::Osc7Setup { "linux" } else { "cisco" };
            let host:netcatty_domain::models::Host=serde_json::from_value(serde_json::json!({
                "id":"lab","hostname":"router.invalid","label":"Lab","protocol":"ssh",
                "username":"lab","distro":distro
            })).unwrap();
            shell.update(cx,|s,cx|{
                s.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
                let tab=s.tabs.iter_mut().find(|tab|tab.id=="tab-local-lab").unwrap();
                tab.kind=WorkTabKind::Ssh;
                tab.host_id=Some("lab".into());
                tab.distro=Some(distro.into());
                tab.address=Some("lab@router.invalid".into());
                cx.notify();
            });
            pane.read(cx).session.clone().update(cx,|s,cx|{
                s.address="lab@router.invalid".into();
                s.protocol="ssh".into();
                s.is_ephemeral=false;
                s.ephemeral_host=false;
                s.host_id=Some("lab".into());
                NetcattyShell::apply_terminal_device_profile(s,Some(&host));
                cx.notify();
            });
        }
        if scene == Scene::HostTree {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                for (label, protocol) in [("Build server", "ssh"), ("Desktop", "rdp"), ("Console", "vnc")] {
                    let host = serde_json::from_value(serde_json::json!({
                        "id":protocol,"hostname":"lab.invalid","label":label,"protocol":protocol,
                        "username":"lab","distro":"ubuntu","group":"Lab",
                        "rdpConfig":{"enabled":true},"vncConfig":{"enabled":true},
                        "tags":["alpha","beta","gamma","delta","epsilon","omega","zeta"]
                    })).unwrap();
                    vault.upsert_host(host).unwrap();
                }
                vault.upsert_host(serde_json::from_value(serde_json::json!({
                    "id":"lab","hostname":"localhost","label":"Local demo","protocol":"local","tags":[]
                })).unwrap()).unwrap();
                pane.read(cx).session.clone().update(cx, |session, cx| {
                    session.host_id = Some("lab".into());
                    cx.notify();
                });
                s.refresh_named_rows();
                s.vault_tree_expanded_paths.insert("Lab".to_owned());
                s.sidebar_open = true;
                cx.notify();
            });
        }
        if scene == Scene::Mixed {
            shell.update(cx,|s,cx|{
                let host:netcatty_domain::models::Host=serde_json::from_value(serde_json::json!({
                    "id":"desktop","hostname":"win.invalid","label":"Windows","protocol":"rdp",
                    "port":3389,"username":"guest","tags":[]
                })).unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"Lab");
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                let tab=s.active_tab_id.clone();
                s.workspace_tab_ids.insert(tab.clone());
                s.workspace_controller.promote_to_workspace(&tab,cx);
                s.append_workspace_targets(&tab,false,&["desktop".into()],cx).unwrap();
                let ws=s.workspace_controller.get_workspace(&tab).unwrap();
                ws.update(cx,|ws,cx|{
                    ws.custom_name=Some("Lab".into());
                    ws.set_focused("sess-tab-local-lab".into(),cx);
                });
            });
        }
        if chat {
            shell.update(cx, |s, cx| {
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
        }
        cx.set_global(netcatty_terminal::input::MousePreferences {
            copy_on_select: true,
            ..Default::default()
        });
        (main.into(), pane, shell)
    });
    let frames = |app: &mut HeadlessAppContext| {
        for _ in 0..5 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
    };
    if scene == Scene::HostTree {
        frames(&mut app);
        app.advance_clock(std::time::Duration::from_millis(250));
        frames(&mut app);
        for (name, y) in [("root", 305.), ("group", 90.), ("host", 118.)] {
            pointer_at(&mut app, handle, MouseButton::Right, point(px(76.), px(y)));
            frames(&mut app);
            app.capture_screenshot(handle).unwrap().save(out.join(format!("g-tree-{name}.png"))).unwrap();
            app.update_window(handle, |_, w, cx| w.press("escape", cx)).unwrap();
            frames(&mut app);
        }
        for (name, x) in [("tree", 0.), ("tree-search", 46.), ("tree-tags", 74.)] {
            if x > 0. {
                pointer_at(&mut app, handle, MouseButton::Left, point(px(x), px(58.)));
                frames(&mut app);
            }
            if x > 0. {
                app.update_window(handle, |_, w, cx| {
                    let tree = crate::ui_bridge::WindowState::<crate::chrome::host_tree::HostTreeUiState>::get(
                        w.window_handle().window_id(), cx).unwrap();
                    assert_eq!(tree.search_open, name == "tree-search");
                    assert_eq!(tree.tag_filter_open, name == "tree-tags");
                }).unwrap();
            }
            if name == "tree-search" {
                app.update_window(handle, |_, w, cx| {
                    UiInputRegistry::set_value(crate::chrome::host_tree::HOST_TREE_SEARCH_INPUT_KEY, "Build", w, cx);
                    w.refresh();
                }).unwrap();
                frames(&mut app);
            }
            app.capture_screenshot(handle).unwrap().save(out.join(format!("g-{name}.png"))).unwrap();
        }
        return;
    }
    if scene == Scene::TerminalWithTool {
        // Use the same local session label as the desktop split fixture.
        app.update(|cx| pane.read(cx).session.clone().update(cx, |s, cx| {
            s.label = "Local demo".into();
            cx.notify();
        }));
        app.update(|cx| shell.update(cx, |s, cx| {
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            // This capture uses fixed pointer coordinates for the left-hand rail.
            s.side_panel_state.dock = crate::chrome::side_panel::SidePanelDock::Left;
            s.side_panel_state.open_tool(SidePanelTool::History);
            let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
            ws.update(cx, |v, cx| v.set_focused(v.focused_session_id.clone(), cx));
            cx.notify();
        }));
        frames(&mut app);
        for (name, zoomed) in [("tool", false), ("tool-zoom", true), ("tool-restored", false)] {
            if name != "tool" {
                app.update_window(handle, |_, w, cx| shell.update(cx, |s, cx| {
                    s.toggle_pane_magnify_from_switcher(w, cx);
                })).unwrap();
                frames(&mut app);
            }
            if zoomed {
                app.advance_clock(std::time::Duration::from_millis(220));
                frames(&mut app);
            }
            app.update(|cx| assert_eq!(shell.read(cx).quick_switcher_pane_magnify(cx).unwrap().0, zoomed));
            app.capture_screenshot(handle).unwrap().save(out.join(format!("g-{name}.png"))).unwrap();
        }
        for (name, x) in [("rail-more", 218.), ("rail-dock", 367.)] {
            pointer_at(&mut app, handle, MouseButton::Left, point(px(x), px(54.)));
            frames(&mut app);
            app.update(|cx| assert!(shell.read(cx).side_panel_state.toolbar_popover.is_some()));
            app.capture_screenshot(handle).unwrap().save(out.join(format!("g-{name}.png"))).unwrap();
            pointer_at(&mut app, handle, MouseButton::Left, point(px(x), px(54.)));
            frames(&mut app);
        }
        // The switcher above zooms the last interacted terminal. Exercise the
        // toolbar separately and require an actual side-panel overlay.
        pointer_at(&mut app, handle, MouseButton::Left, point(px(251.), px(54.)));
        frames(&mut app);
        app.advance_clock(std::time::Duration::from_millis(220));
        frames(&mut app);
        app.update(|cx| assert!(shell.read(cx).side_panel_state.magnified_pane_for_active_tab().is_some()));
        app.capture_screenshot(handle).unwrap().save(out.join("g-rail-zoom.png")).unwrap();
        pointer_at(&mut app, handle, MouseButton::Left, point(px(1218.), px(64.)));
        frames(&mut app);
        app.update(|cx| assert!(shell.read(cx).side_panel_state.magnified_pane_for_active_tab().is_none()));
        app.update(|cx| shell.update(cx, |s, cx| {
            s.side_panel_state.apply(SidePanelAction::ToggleToolbarPopover(
                crate::chrome::side_panel::SidePanelToolbarPopover::SplitHorizontal,
            ));
            cx.notify();
        }));
        frames(&mut app);
        app.capture_screenshot(handle).unwrap().save(out.join("g-pane-menu.png")).unwrap();
        app.update(|cx| shell.update(cx, |s, cx| {
            s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::Scripts,
            });
            assert_eq!(s.side_panel_state.active_pane_count(), 2);
            cx.notify();
        }));
        frames(&mut app);
        app.capture_screenshot(handle).unwrap().save(out.join("g-pane-split.png")).unwrap();
        return;
    }
    if scene == Scene::Osc7Setup {
        // Open More actions → Configure directory tracking on the synthetic
        // connected SSH session. Do not click Run setup.
        frames(&mut app);
        for (x, y) in [(1230., 50.), (1156., 113.)] {
            pointer_at(&mut app, handle, MouseButton::Left, point(px(x), px(y)));
            frames(&mut app);
        }
        app.update(|cx| {
            let session = pane.read(cx).session.read(cx);
            assert!(session.osc7_setup_open && !session.osc7_setup_running);
        });
        app.capture_screenshot(handle).unwrap().save(out.join("g-osc7-setup.png")).unwrap();
        return;
    }
    if scene==Scene::NetworkDevice {
        frames(&mut app);
        app.update(|cx| assert_eq!(pane.read(cx).session.read(cx).network_tip_visible,Some(true)));
        app.capture_screenshot(handle).unwrap().save(out.join("g-network-device.png")).unwrap();
        return;
    }
    if scene==Scene::Mixed {
        frames(&mut app);
        app.capture_screenshot(handle).unwrap().save(out.join("g-mixed.png")).unwrap();
        return;
    }
    if chat {
        frames(&mut app);
        let save = |app: &mut HeadlessAppContext, name: &str| {
            app.capture_screenshot(handle).unwrap().save(out.join(format!("g-{name}.png"))).unwrap();
        };
        if scene == Scene::Catalog {
            pointer_at(&mut app, handle, MouseButton::Left, point(px(70.), px(857.)));
            frames(&mut app);
            save(&mut app, "catalog");
            return;
        }
        save(&mut app, "empty");
        for (name, x, y) in [
            ("permissions", 160., 857.),
            ("models", 70., 857.),
            ("agents", 32., 86.),
            ("history", 372., 86.),
        ] {
            pointer_at(&mut app, handle, MouseButton::Left, point(px(x), px(y)));
            frames(&mut app);
            save(&mut app, name);
            app.update_window(handle, |_, w, cx| w.press("escape", cx)).unwrap();
            frames(&mut app);
        }
        return;
    }
    for name in if split {
        vec!["split", "split-menu", "workspace-menu", "focus", "focus-menu"]
    } else {
        vec![
            "main",
            "toolbar",
            "toolbar-search",
            "toolbar-moved",
            "toolbar-reset",
            "menu",
            "search",
            "search-next",
            "search-grid",
            "search-missing",
            "select-all",
        ]
    } {
        if matches!(name, "workspace-menu" | "focus") {
            app.update_window(handle, |_, w, cx| w.press("escape", cx)).unwrap();
            frames(&mut app);
        }
        match name {
            "workspace-menu" => pointer_at(&mut app, handle, MouseButton::Right, point(px(238.), px(20.))),
            "focus-menu" => pointer_at(&mut app, handle, MouseButton::Right, point(px(90.), px(146.))),
            "focus" => app.update(|cx| {
                let shell = shell.read(cx);
                let workspace = shell.workspace_controller.get_workspace(&shell.active_tab_id).unwrap();
                workspace.update(cx, |ws, cx| ws.toggle_view_mode(cx));
                assert_eq!(workspace.read(cx).view_mode, netcatty_terminal::WorkspaceViewMode::Focus);
            }),
            "toolbar" => pointer_at(
                &mut app,
                handle,
                MouseButton::Right,
                point(px(1158.), px(50.)),
            ),
            "toolbar-search" => {
                app.update_window(handle, |_, w, cx| {
                    w.dispatch_event(
                        MouseMoveEvent {
                            position: point(px(1008.), px(240.)),
                            ..Default::default()
                        }
                        .to_platform_input(),
                        cx,
                    )
                })
                .unwrap();
            }
            "toolbar-moved" => pointer_at(
                &mut app,
                handle,
                MouseButton::Left,
                point(px(781.), px(350.)),
            ),
            "toolbar-reset" => {
                app.update_window(handle, |_, w, cx| w.press("escape", cx))
                    .unwrap();
                frames(&mut app);
                pointer_at(
                    &mut app,
                    handle,
                    MouseButton::Right,
                    point(px(1158.), px(50.)),
                );
                frames(&mut app);
                pointer_at(
                    &mut app,
                    handle,
                    MouseButton::Left,
                    point(px(1008.), px(409.)),
                );
            }
            "menu" | "split-menu" => pointer(&mut app, handle, MouseButton::Right),
            "search" => {
                pointer(&mut app, handle, MouseButton::Left);
                app.update(|cx| pane.update(cx, |v, cx| v.request_search_focus(cx)));
                frames(&mut app);
                app.update_window(handle, |_, w, cx| w.input("worker", cx))
                    .unwrap();
            }
            "search-next" => {
                app.update_window(handle, |_, w, cx| w.press("f3", cx))
                    .unwrap();
            }
            "search-grid" => pointer(&mut app, handle, MouseButton::Left),
            "search-missing" => {
                pointer_at(
                    &mut app,
                    handle,
                    MouseButton::Left,
                    point(px(158.), px(77.)),
                );
                frames(&mut app);
                app.update_window(handle, |_, w, cx| w.input("-missing", cx))
                    .unwrap();
            }
            "select-all" => {
                app.update_window(handle, |_, w, cx| {
                    assert!(cx
                        .read_from_clipboard()
                        .and_then(|item| item.text())
                        .is_none());
                    w.press("escape", cx)
                })
                .unwrap();
                frames(&mut app);
                pointer(&mut app, handle, MouseButton::Right);
                frames(&mut app);
                pointer_at(
                    &mut app,
                    handle,
                    MouseButton::Left,
                    point(px(374.), px(385.)),
                );
                app.run_until_parked();
                app.advance_clock(std::time::Duration::from_millis(80));
            }
            _ => {}
        }
        frames(&mut app);
        app.update(|cx| {
            let view = pane.read(cx);
            assert_eq!(
                view.active_context_menu().is_some(),
                matches!(
                    name,
                    "menu" | "split-menu" | "toolbar" | "toolbar-search" | "toolbar-moved"
                ),
                "menu state at {name}"
            );
            if matches!(name, "workspace-menu" | "focus-menu") {
                assert!(shell.read(cx).tab_context_menu.is_some(), "missing {name}");
            }
            if matches!(name, "toolbar-moved" | "toolbar-reset") {
                let order = view.toolbar_layout.to_wire();
                assert_eq!(
                    order["order"][5],
                    if name == "toolbar-moved" {
                        "search"
                    } else {
                        "compose"
                    }
                );
            }
            let session = view.session.read(cx);
            if matches!(name, "search" | "search-next" | "search-grid") {
                assert_eq!(session.search.match_count(), 2);
                assert_eq!(session.search.active_index, usize::from(name != "search"));
                assert_eq!(
                    session.copy_selection().as_deref(),
                    (name != "search-grid").then_some("worker")
                );
            }
            if name == "select-all" {
                let selected = session
                    .copy_selection()
                    .expect("Select All should select the grid");
                assert!(!session.search.open);
                assert!(selected.contains("cat status.log") && selected.contains("worker"));
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some(selected)
                );
            }
            if name == "search-missing" {
                assert_eq!(session.search.query, "worker-missing");
                assert_eq!(session.search.match_count(), 0);
                assert!(session.copy_selection().is_none());
            }
        });
        let image = app.capture_screenshot(handle).unwrap();
        image.save(out.join(format!("g-{name}.png"))).unwrap();
    }
    // Let the synthetic sessions and recording watchers release their handles
    // while the headless scheduler is still accepting work.
    drop(pane);
    drop(shell);
    app.update_window(handle, |_, w, _| w.remove_window()).unwrap();
    app.run_until_parked();
}
fn pointer(app: &mut HeadlessAppContext, handle: AnyWindowHandle, button: MouseButton) {
    pointer_at(app, handle, button, point(px(308.), px(237.)));
}

fn pointer_at(
    app: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    button: MouseButton,
    position: Point<Pixels>,
) {
    let events = [
        MouseMoveEvent {
            position,
            ..Default::default()
        }
        .to_platform_input(),
        MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
    ];
    for event in events {
        app.update_window(handle, |_, w, cx| w.dispatch_event(event, cx))
            .unwrap();
        app.run_until_parked();
    }
}

fn mount_fixture(
    shell: &Entity<NetcattyShell>,
    split: bool,
    w: &mut Window,
    cx: &mut App,
) -> Entity<netcatty_terminal::TerminalView> {
    shell.update(cx, |s, cx| {
        s.appearance
            .update(cx, |store, cx| store.set_ui_language("en", cx));
        let tab = WorkTabItem {
            id: "tab-local-lab".into(),
            title: "Lab".into(),
            kind: WorkTabKind::Local,
            address: Some("localhost".into()),
            status: SessionStatus::Connected,
            distro: None,
            host_id: None,
        };
        let mut layout = RestoredWorkspace::from_single_tab(
            &serde_json::from_value(serde_json::json!({
               "tabId":tab.id,"title":"Lab","protocol":"local","address":"localhost"
            }))
            .unwrap(),
        );
        let sid = layout.focused_session_id.clone();
        if split {
            layout.explicit_workspace = true;
            let mut second = layout.panes[&sid].clone();
            second.tab_id = "sess-other".into();
            layout
                .root
                .split_session(&sid, &second.tab_id, TermSplitDirection::Horizontal, false);
            layout.panes.insert(second.tab_id.clone(), second);
            s.workspace_tab_ids.insert(tab.id.clone());
        }
        let specs = layout
            .panes
            .keys()
            .map(|id| {
                (
                    id.clone(),
                    TerminalLaunchSpec::Local(LocalPtyConfig::default()),
                )
            })
            .collect();
        let ws = s
            .workspace_controller
            .open_workspace_layout(
                &tab.id,
                &layout,
                specs,
                None,
                s.current_terminal_theme(cx),
                cx,
            )
            .unwrap();
        for id in layout.panes.keys() {
            let session = s.workspace_controller.sessions.get_session(id).unwrap();
            s.apply_host_appearance(&session, None, cx);
            session.update(cx, |session, cx| {
                assert!(session.restore_disconnected);
                session.restore_disconnected = false;
                session.set_status(netcatty_terminal::SessionStatus::Connected, cx);
                session.engine.feed_bytes(OUTPUT);
            });
            s.bind_terminal_tab(&tab, id, cx);
        }
        let id = tab.id.clone();
        s.tabs.push(tab);
        s.observe_terminal_workspace(&id, &ws, cx);
        s.select_tab(id, w, cx);
        ws.read(cx).panes[&sid].clone()
    })
}

#[::core::prelude::v1::test]
fn terminal_canvas_actions_rename_only_source_and_detach_the_live_session() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let pane = ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    let session = ui.read(|cx| pane.read(cx).session.clone());
    let open = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| w.render_frame(cx));
        let pos = point(px(190.), px(183.));
        ui.simulate_mouse_down(pos, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(pos, MouseButton::Right, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
    };
    open(&mut ui);
    assert!(ui
        .debug_bounds("terminal-context-Split Horizontal")
        .is_some());
    assert!(ui.debug_bounds("terminal-context-Split Vertical").is_some());
    click(&mut ui, "terminal-context-Rename");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("session-name-input").is_some());
    ui.simulate_input("Worker");
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(session.read(cx).custom_name.as_deref(), Some("Worker"));
        let s = shell.read(cx);
        assert_eq!(
            s.tabs
                .iter()
                .find(|t| t.id == "tab-local-lab")
                .unwrap()
                .title,
            "Lab"
        );
        let other = s
            .workspace_controller
            .sessions
            .get_session("sess-other")
            .unwrap();
        assert!(other.read(cx).custom_name.is_none());
    });
    click(&mut ui, "terminal-pane-broadcast-sess-tab-local-lab");
    assert_eq!(
        ui.read(|cx| session.read(cx).broadcast.as_ref().unwrap().scope()),
        netcatty_terminal::BroadcastScope::Workspace
    );
    click(&mut ui, "terminal-pane-broadcast-sess-tab-local-lab");
    open(&mut ui);
    assert!(ui
        .debug_bounds("terminal-context-Detach from workspace")
        .is_some());
    ui.simulate_keystrokes("escape");
    click(&mut ui, "terminal-pane-detach-sess-tab-local-lab");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        assert_eq!(s.workspace_controller.pane_count("tab-local-lab", cx), 1);
        let workspace = s
            .workspace_controller
            .workspace_for_session(&session.read(cx).session_id, cx)
            .unwrap();
        assert_ne!(workspace, "tab-local-lab");
        assert_eq!(
            s.workspace_controller
                .sessions
                .get_session(&session.read(cx).session_id)
                .unwrap(),
            session
        );
    });
    app.quit();
}

#[path = "workspace_menu.rs"]
mod workspace_menu;

#[path = "moved_popup.rs"]
mod moved_popup;

#[path = "drop_reconnect.rs"]
mod drop_reconnect;

#[path = "shortcut_recording.rs"]
mod shortcut_recording;

#[path = "network_tip.rs"]
mod network_tip;
