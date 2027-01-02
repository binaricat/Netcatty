use super::*;

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, Corners, Hsla, point, px, rgb, size};

    use super::{
        SESSION_STATUS_DOT_RING_ALPHA, SESSION_STATUS_DOT_RING_PX,
        SESSION_STATUS_DOT_SIZE, TOP_TABS_MIN_DRAG_SPACER_PX, compute_top_tabs_overflow,
        host_tree_tab_gutter_width, host_tree_tab_gutter_width_for, is_code_file_extension,
        local_os_distro, reorder_tabs_in_place, session_status_dot_color, session_status_dot_hex,
        session_status_dot_layers, top_tabs_left_padding,
    };
    use crate::chrome::protocol_visuals::{AMBER_400, EMERALD_400, ROSE_500};
    use crate::model::{
        HOST_TREE_DEFAULT_WIDTH, SessionStatus, TOP_TABS_LEFT_PADDING, TOP_TABS_MAC_LEFT_PADDING,
        sample_tabs,
    };
    use crate::theme::NetcattyTokens;

    #[test]
    fn tab_navigation_reaches_unnumbered_targets() {
        let ids = ["a", "b", "c", "d", "e", "f", "g", "h", "h", "editor:last"];
        let targets = super::tab_navigation_targets(ids, false, true).collect::<Vec<_>>();
        assert_eq!(targets, ["vault", "sftp", "a", "b", "c", "d", "e", "f", "g", "h", "editor:last"]);
        assert_eq!(super::shortcut_tabs(ids, false, true), targets[..9]);
    }

    #[test]
    fn editor_top_tab_code_extensions_and_dynamic_gutter_match_official() {
        assert!(is_code_file_extension("nginx.conf"));
        assert!(is_code_file_extension("healthcheck.sh"));
        assert!(is_code_file_extension("Dockerfile"));
        assert!(!is_code_file_extension("README.txt"));
        assert_eq!(host_tree_tab_gutter_width_for(true, true, 76.0, 280.0, true), 116.0);
    }

    #[test]
    fn local_os_distro_maps_host_os_for_local_fallback_icon() {
        assert_eq!(local_os_distro("macos"), "macos");
        assert_eq!(local_os_distro("windows"), "windows");
        assert_eq!(local_os_distro("linux"), "linux");
        assert_eq!(local_os_distro("freebsd"), "linux");
    }

    #[test]
    fn macos_and_non_macos_top_tabs_padding_and_gutter_match_official() {
        // Official `TopTabs.tsx:1158`: 76px on macOS windowed, 12px on fullscreen/Linux/Windows
        assert_eq!(top_tabs_left_padding(true, false), TOP_TABS_MAC_LEFT_PADDING);
        assert_eq!(top_tabs_left_padding(true, false), 76.0);
        assert_eq!(top_tabs_left_padding(true, true), TOP_TABS_LEFT_PADDING);
        assert_eq!(top_tabs_left_padding(false, false), TOP_TABS_LEFT_PADDING);
        assert_eq!(top_tabs_left_padding(false, true), TOP_TABS_LEFT_PADDING);

        // Host tree alignment gutter keeps first session tab flush at x = 220px
        // macOS windowed: 220 - (76 + 30 + 30 + 28) = 56px
        assert_eq!(host_tree_tab_gutter_width(true, true, 76.0), 56.0);
        assert_eq!(76.0 + 30.0 + 30.0 + 28.0 + 56.0, HOST_TREE_DEFAULT_WIDTH);

        // Linux / Windows / macOS fullscreen: 220 - (12 + 30 + 30 + 28) = 120px
        assert_eq!(host_tree_tab_gutter_width(true, true, 12.0), 120.0);
        assert_eq!(12.0 + 30.0 + 30.0 + 28.0 + 120.0, HOST_TREE_DEFAULT_WIDTH);

        // Hidden on root tabs or when sidebar is closed
        assert_eq!(host_tree_tab_gutter_width(false, true, 76.0), 0.0);
        assert_eq!(host_tree_tab_gutter_width(true, false, 76.0), 0.0);
    }

    #[test]
    fn session_status_dot_is_8px_circle_with_official_colors_and_ring() {
        // Official `TopTabItems.tsx`: `h-2 w-2 rounded-full ring-2`
        assert_eq!(SESSION_STATUS_DOT_SIZE, 8.0);
        assert_eq!(SESSION_STATUS_DOT_RING_PX, 2.0);
        assert!((SESSION_STATUS_DOT_RING_ALPHA - 0.60).abs() < 1e-6);

        // Connected: bg-emerald-400, Connecting: bg-amber-400, Disconnected: bg-rose-500
        assert_eq!(session_status_dot_hex(SessionStatus::Connected), EMERALD_400);
        assert_eq!(session_status_dot_hex(SessionStatus::Connecting), AMBER_400);
        assert_eq!(session_status_dot_hex(SessionStatus::Disconnected), ROSE_500);
        assert_eq!(
            session_status_dot_color(SessionStatus::Connected),
            Hsla::from(rgb(0x34d399))
        );
        assert_eq!(
            session_status_dot_color(SessionStatus::Connecting),
            Hsla::from(rgb(0xfbbf24))
        );
        assert_eq!(
            session_status_dot_color(SessionStatus::Disconnected),
            Hsla::from(rgb(0xf43f5e))
        );

        // Check the actual painted circles at rest and at peak activity.
        for tokens in [NetcattyTokens::midnight(), NetcattyTokens::snow()] {
            for d in [px(8.0), px(8.8)] {
                let bounds = Bounds::new(point(px(17.), px(23.)), size(d, d));
                let bg = tokens.top_tabs_active_bg;
                let [ring, dot] = session_status_dot_layers(bounds, SessionStatus::Connected, bg);
                assert_eq!(dot.bounds, bounds);
                assert_eq!(dot.corner_radii, Corners::all(d * 0.5));
                assert_eq!(ring.bounds, bounds.dilate(px(2.)));
                assert_eq!(ring.corner_radii, Corners::all(d * 0.5 + px(2.)));
                assert_eq!(ring.background, bg.alpha(0.60).into());
            }
        }
    }

    #[test]
    fn top_tabs_overflow_preserves_drag_gap_and_triggers_overflow_menu() {
        assert_eq!(TOP_TABS_MIN_DRAG_SPACER_PX, 20.0);
        // At 1280px macOS windowed with host-tree open (gutter 56px), 2 tabs fit easily
        let few = compute_top_tabs_overflow(1280.0, 76.0, true, true, true, 56.0, false, 2, 0.0, 0.0);
        assert!(!few.has_overflow);
        assert!(!few.can_scroll_left);
        assert!(!few.can_scroll_right);

        // With 7 tabs at 1280px, tabs exceed available width -> overflow menu + right fade activate
        let many = compute_top_tabs_overflow(1280.0, 76.0, true, true, true, 56.0, false, 7, 0.0, 240.0);
        assert!(many.has_overflow);
        assert!(!many.can_scroll_left);
        assert!(many.can_scroll_right);

        // When scrolled mid-way, both left and right edge fades are active
        let mid = compute_top_tabs_overflow(1280.0, 76.0, true, true, true, 56.0, false, 7, -120.0, 240.0);
        assert!(mid.has_overflow);
        assert!(mid.can_scroll_left);
        assert!(mid.can_scroll_right);

        // When scrolled to far right edge, left fade is active and right fade clears
        let end = compute_top_tabs_overflow(1280.0, 76.0, true, true, true, 56.0, false, 7, -240.0, 240.0);
        assert!(end.has_overflow);
        assert!(end.can_scroll_left);
        assert!(!end.can_scroll_right);
    }

    #[test]
    fn tab_drag_reorder_moves_tab_cleanly() {
        let mut tabs: Vec<String> = ["a","editor:b","c"].into_iter().map(str::to_owned).collect();
        assert!(reorder_tabs_in_place(&mut tabs, "a","c", true));
        assert_eq!(tabs, ["editor:b","c","a"]);
        assert!(reorder_tabs_in_place(&mut tabs, "a","editor:b", false));
        assert_eq!(tabs, ["a","editor:b","c"]);
        assert!(!reorder_tabs_in_place(&mut tabs, "a","a", true));
    }

    #[cfg(feature = "ui-tests")]
    #[::core::prelude::v1::test]
    fn top_tab_icons_geometry_and_drag_indicator_render_with_official_tokens() {
        use std::cell::Cell;
        use std::rc::Rc;

        use gpui_kit::test::TestWindowExt;
        use gpui_kit::*;

        use super::{
            EditorTopTabItem, TabAvatar, TopTabsAction, render_top_tabs,
            scroll::ActiveTabScroll,
        };
        use crate::chrome::overlays::SyncPopoverSummary;
        use crate::chrome::sftp::global_center::Badge;
        use crate::chrome::shell_icon::ShellIcon;
        use crate::model::{HostProtocol, WorkTabItem, WorkTabKind};

        struct Harness {
            sidebar: bool,
            tabs: Vec<WorkTabItem>,
            editors: Vec<EditorTopTabItem>,
            order: Vec<String>,
            scroll: ScrollHandle,
            active_scroll: ActiveTabScroll,
            overflow: crate::chrome::overlays::TabOverflowMenu,
            sync_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
            transfer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
            drag_pending: Rc<Cell<bool>>,
            reorders: Vec<(String, String, bool)>,
            closed: Vec<String>,
        }

        impl Render for Harness {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let tokens = NetcattyTokens::midnight();
                render_top_tabs(
                    &tokens,
                    &self.tabs,
                    |tab, _| match tab.id.as_str() {
                        "serial-1" => TabAvatar {
                            endpoint: None,
                            protocol: Some(HostProtocol::Serial),
                            appearance: None,
                            shell: None,
                            agent: None,
                            pane_count: 1,
                            is_workspace: false,
                            has_activity: false,
                            inline_rename_field: None,
                        },
                        "local-1" => TabAvatar {
                            endpoint: None,
                            protocol: Some(HostProtocol::Local),
                            appearance: None,
                            shell: Some(ShellIcon::for_program("/bin/bash", &[])),
                            agent: None,
                            pane_count: 1,
                            is_workspace: false,
                            has_activity: false,
                            inline_rename_field: None,
                        },
                        _ => TabAvatar {
                            endpoint: tab.address.clone(),
                            protocol: Some(HostProtocol::Ssh),
                            appearance: None,
                            shell: None,
                            agent: None,
                            pane_count: 1,
                            is_workspace: false,
                            has_activity: false,
                            inline_rename_field: None,
                        },
                    },
                    &self.editors,
                    &self.order,
                    "serial-1",
                    true,
                    self.sidebar,
                    if self.sidebar { 1. } else { 0. },
                    0,
                    Badge { count: 0, attention: false },
                    &SyncPopoverSummary::default(),
                    self.sync_bounds.clone(),
                    self.transfer_bounds.clone(),
                    Default::default(),
                    &self.scroll,
                    &self.active_scroll,
                    &self.overflow,
                    None,
                    false,
                    &self.drag_pending,
                    |view, action, _, _| {
                        match &action {
                            TopTabsAction::CloseTab(id) => view.closed.push(format!("work:{id}")),
                            TopTabsAction::CloseEditorTab(id) => view.closed.push(format!("editor:{id}")),
                            TopTabsAction::SelectTab(_) | TopTabsAction::SelectEditorTab(_) => view.closed.push("selected".into()),
                            _ => {}
                        }
                        if let TopTabsAction::ReorderTab {
                            dragged_id,
                            target_id,
                            after,
                        } = action
                        {
                            view.reorders.push((dragged_id, target_id, after));
                        }
                    },
                    window,
                    cx,
                )
            }
        }

        let test = TestAppContext::single();
        let (handle, harness) = test.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init_appearance(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(1200.), px(200.)),
                    ))),
                    ..WindowOptions::default()
                },
                cx,
                |_, cx| {
                    let mut tabs = sample_tabs();
                    tabs.truncate(1);
                    tabs[0].id = "serial-1".into();
                    tabs[0].title = "ttyUSB0".into();
                    tabs[0].distro = None;
                    tabs.push(WorkTabItem {
                        id: "local-1".into(),
                        title: "bash".into(),
                        kind: WorkTabKind::Local,
                        status: SessionStatus::Connected,
                        host_id: None,
                        distro: None,
                        address: None,
                    });
                    tabs.push(WorkTabItem {
                        id: "remote-1".into(),
                        title: "Remote Unknown".into(),
                        kind: WorkTabKind::Ssh,
                        status: SessionStatus::Connected,
                        host_id: Some("h-unknown".into()),
                        distro: Some("unknown-os".into()),
                        address: Some("10.0.0.2:22".into()),
                    });
                    let editors = vec![EditorTopTabItem {
                        id: "ed-1".into(),
                        file_name: "nginx.conf".into(),
                        tooltip: "host:/etc/nginx/nginx.conf".into(),
                        path: "/etc/nginx/nginx.conf".into(),
                        detached: false,
                        dirty: false,
                    }];
                    let order = vec![
                        "serial-1".into(),
                        "local-1".into(),
                        "remote-1".into(),
                        "editor:ed-1".into(),
                    ];
                    cx.new(|cx| Harness {
                        sidebar: false,
                        overflow: crate::chrome::overlays::TabOverflowMenu::new(cx),
                        tabs,
                        editors,
                        order,
                        scroll: ScrollHandle::new(),
                        active_scroll: ActiveTabScroll::default(),
                        sync_bounds: Rc::new(Cell::new(None)),
                        transfer_bounds: Rc::new(Cell::new(None)),
                        drag_pending: Rc::new(Cell::new(false)),
                        reorders: Vec::new(),
                        closed: Vec::new(),
                    })
                },
            )
            .unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));

        let slot = |ui: &mut VisualTestContext| ui.debug_bounds("top-tabs-host-tree-toggle").unwrap().size.width;
        let relative_left = |ui: &mut VisualTestContext| {
            ui.debug_bounds("work-tab-serial-1").unwrap().left()
                - ui.debug_bounds("top-tab-scroll-viewport").unwrap().left()
        };
        let advance = |ui: &mut VisualTestContext| {
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(110));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };
        assert_eq!(relative_left(&mut ui), px(-12.));
        assert_eq!(ui.read(|cx| harness.read(cx).scroll.max_offset().x), px(0.));
        advance(&mut ui);
        assert_eq!(ui.read(|cx| harness.read(cx).scroll.max_offset().x), px(0.));
        assert!(ui.debug_bounds("top-tabs-add").is_some());
        assert!(slot(&mut ui) > px(18.) && slot(&mut ui) < px(25.));
        assert!(relative_left(&mut ui) > px(-6.) && relative_left(&mut ui) < px(0.));
        advance(&mut ui);
        assert_eq!(slot(&mut ui), px(28.));
        assert_eq!(relative_left(&mut ui), px(0.));

        assert!(ui.debug_bounds("tab-serial-icon-serial-1").is_some());
        assert!(ui.debug_bounds("tab-local-shell-svg-local-1").is_some());
        assert!(ui.debug_bounds("tab-remote-fallback-remote-1").is_some());
        assert_eq!(ui.debug_bounds("work-tab-close-serial-1").unwrap().size, size(px(20.), px(20.)));
        assert_eq!(ui.debug_bounds("editor-top-tab-close-ed-1").unwrap().size, size(px(20.), px(20.)));
        assert_eq!(ui.debug_bounds("top-tabs-add").unwrap().size, size(px(28.), px(28.)));

        for (id, visible) in [("work-tab-remote-1", true), ("work-tab-local-1", false)] {
            let center = ui.debug_bounds(id).unwrap().center();
            ui.simulate_mouse_move(center, None, Default::default());
            ui.run_until_parked();
            ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(1));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert_eq!(ui.debug_bounds("session-tab-endpoint-tooltip").is_some(), visible, "{id}");
        }

        for selector in ["work-tab-close-serial-1", "editor-top-tab-close-ed-1"] {
            let center = ui.debug_bounds(selector).unwrap().center();
            ui.simulate_click(center, Modifiers::default());
            ui.run_until_parked();
        }
        assert_eq!(ui.read(|cx| harness.read(cx).closed.clone()), ["work:serial-1", "editor:ed-1"]);

        let start = ui.debug_bounds("work-tab-serial-1").unwrap().center();
        let target = ui.debug_bounds("work-tab-remote-1").unwrap();
        let drop_pos = point(target.right() - px(6.), target.center().y);
        ui.simulate_event(MouseMoveEvent {
            position: start,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: start,
            click_count: 1,
            ..Default::default()
        });
        for pos in [
            start + point(px(8.), px(0.)),
            drop_pos - point(px(1.), px(0.)),
            drop_pos,
        ] {
            ui.simulate_event(MouseMoveEvent {
                pressed_button: Some(MouseButton::Left),
                position: pos,
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        assert!(ui.debug_bounds("tab-drop-indicator-after-remote-1").is_some());

        ui.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: drop_pos,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(
            ui.read(|cx| harness.read(cx).reorders.clone()),
            vec![("serial-1".to_string(), "remote-1".to_string(), true)]
        );
        ui.update(|w, cx| {
            harness.update(cx, |h, cx| {
                h.sidebar = true;
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("host-tree-tab-gutter").unwrap().right(),
            px(crate::model::HOST_TREE_DEFAULT_WIDTH));
    }
}

#[::core::prelude::v1::test]
fn titlebar_height_only_collapses_on_windows() {
    assert_eq!(RemoveDragArea(true).height(true), 28.);
    assert_eq!(RemoveDragArea(true).height(false), 36.);
    assert_eq!(RemoveDragArea(false).height(true), 36.);
    assert_eq!(RemoveDragArea(false).height(false), 36.);
}

#[::core::prelude::v1::test]
fn session_tab_endpoint_matches_electron_protocol_and_address_rules() {
    use netcatty_domain::models::settings::{SessionNetworkTarget, SessionSshTransport};
    use super::session_tab_endpoint;
    let mut target = SessionNetworkTarget {
        hostname: "lab.invalid".into(), username: "dev".into(), port: Some(22),
    };
    assert_eq!(session_tab_endpoint("ssh", None, &target).as_deref(), Some("dev@lab.invalid:22"));
    for protocol in ["local", "serial", "mosh", "et", "rdp", "vnc", "plugin:custom"] {
        assert_eq!(session_tab_endpoint(protocol, None, &target), None);
    }
    for mosh in [true, false] {
        let transport = SessionSshTransport {
            mosh_enabled: Some(mosh), et_enabled: Some(!mosh), ..Default::default()
        };
        assert_eq!(session_tab_endpoint("ssh", Some(&transport), &target), None);
    }
    target.username.clear();
    target.port = Some(0);
    assert_eq!(session_tab_endpoint("telnet", None, &target).as_deref(), Some("lab.invalid"));
    target.hostname.clear();
    assert_eq!(session_tab_endpoint("ssh", None, &target), None);
}

#[::core::prelude::v1::test]
fn session_tab_custom_host_icon_and_color_respect_priority_order() {
    use super::{TabAvatar, session_tab_uses_custom_host_icon};
    use crate::model::{HostProtocol, SessionStatus, WorkTabItem, WorkTabKind};
    use gpui_kit::assets::IconName;
    use netcatty_terminal::distro_avatar::HostAvatarOverride;

    let ssh_tab = WorkTabItem {
        id: "tab-ssh".into(),
        title: "Prod".into(),
        kind: WorkTabKind::Ssh,
        distro: None,
        host_id: Some("h1".into()),
        address: None,
        status: SessionStatus::Connected,
    };
    let make_avatar = |appearance: Option<HostAvatarOverride>| TabAvatar {
        endpoint: None,
        protocol: Some(HostProtocol::Ssh),
        appearance,
        shell: None,
        agent: None,
        pane_count: 1,
        is_workspace: false,
        has_activity: false,
        inline_rename_field: None,
    };

    // Custom icon triggers priority #4.
    assert!(session_tab_uses_custom_host_icon(
        &ssh_tab,
        &make_avatar(Some(HostAvatarOverride {
            custom_icon: Some(IconName::Server),
            custom_color_hex: None,
        }))
    ));
    // Custom color alone also triggers priority #4.
    assert!(session_tab_uses_custom_host_icon(
        &ssh_tab,
        &make_avatar(Some(HostAvatarOverride {
            custom_icon: None,
            custom_color_hex: Some(0x3b82f6),
        }))
    ));
    // No override -> false (falls back to distro/server icon).
    assert!(!session_tab_uses_custom_host_icon(&ssh_tab, &make_avatar(None)));

    // Log, Agent, Serial, and Local supersede custom host icon.
    let mut agent_avatar = make_avatar(Some(HostAvatarOverride {
        custom_icon: Some(IconName::Server),
        custom_color_hex: Some(0x3b82f6),
    }));
    agent_avatar.agent = Some(("claude", netcatty_terminal::session_title::Activity::Busy));
    assert!(!session_tab_uses_custom_host_icon(&ssh_tab, &agent_avatar));

    let log_tab = WorkTabItem { kind: WorkTabKind::Log, ..ssh_tab.clone() };
    assert!(!session_tab_uses_custom_host_icon(
        &log_tab,
        &make_avatar(Some(HostAvatarOverride {
            custom_icon: Some(IconName::Server),
            custom_color_hex: None,
        }))
    ));
}


#[::core::prelude::v1::test]
fn strip_motion_tracks_identity_and_replaces_the_entry_batch() {
    use std::time::{Duration, Instant};
    let mut motion = super::motion::StripMotion::default();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    let mut ids = vec!["terminal".into(), "editor:one".into()];
    let frame = motion.sample(now, &ids, true, 90., false);
    assert!(frame.running && frame.entry.abs() < 0.001);
    assert!(motion.entering("terminal") && motion.entering("editor:one"));
    ids.reverse();
    let mid = motion.sample(at(110), &ids, true, 90., false);
    assert!((mid.entry - 0.776).abs() < 0.005);
    assert!((mid.width - 28. * mid.entry).abs() < 0.01);
    assert!((mid.opacity - 0.802).abs() < 0.005);
    ids.push("workspace".into());
    motion.sample(at(150), &ids, true, 90., false);
    assert!(motion.entering("workspace") && !motion.entering("editor:one"));
    ids.pop();
    assert!(!motion.sample(at(240), &ids, true, 90., false).running);
    ids.push("workspace".into());
    assert!(motion.sample(at(250), &ids, true, 90., false).running);
    assert!(motion.entering("workspace"));
    assert!(!motion.sample(at(470), &ids, true, 90., false).running);
}

#[::core::prelude::v1::test]
fn strip_exit_reverses_without_replaying_entry_and_reduced_motion_finishes() {
    use std::time::{Duration, Instant};
    let mut motion = super::motion::StripMotion::default();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    let ids = ["terminal".into()];
    motion.sample(now, &ids, true, 56., false);
    let exit = motion.sample(at(250), &ids, false, 0., false);
    assert_eq!((exit.width, exit.gutter), (28., 56.));
    let halfway = motion.sample(at(360), &ids, false, 0., false);
    assert!(halfway.width > 0. && halfway.width < 28.);
    assert!((halfway.width * 2. - halfway.gutter).abs() < 0.01);
    let back = motion.sample(at(360), &ids, true, 56., false);
    assert!((back.width - halfway.width).abs() < 0.01);
    assert!(!motion.entering("terminal"));
    let instant = motion.sample(at(365), &ids, true, 120., true);
    assert!(!instant.running);
    assert_eq!((instant.width, instant.opacity, instant.gutter), (28., 1., 120.));
    let closed = motion.sample(at(380), &[], false, 0., false);
    assert!(!closed.running);
    assert_eq!((closed.width, closed.gutter), (0., 0.));
}
