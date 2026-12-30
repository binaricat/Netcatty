use super::*;
use gpui_kit::test::TestWindowExt;

struct Panel {
    state: SftpWorkspaceState,
    targets: Vec<String>,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().child(render_breadcrumb_bar(
            &NetcattyTokens::snow(),
            &self.state,
            SftpPaneSide::Left,
            self.state.left.active_tab().unwrap(),
            |view: &mut Self, action, _, _| {
                if let SftpAction::NavigateTo { path, .. } = action {
                    view.targets.push(path);
                }
            },
            cx,
        ))
    }
}

#[::core::prelude::v1::test]
fn sftp_breadcrumb_root_button_dispatches_only_outside_the_root() {
    let app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
    });
    let (handle, panel) = app.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Panel {
                state: SftpWorkspaceState::seeded_for_test(),
                targets: Vec::new(),
            })
        }).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    for (path, target) in [
        ("/var/www/apps", Some("/")),
        ("//", Some("/")),
        ("/", None),
        (r"C:\work", Some(r"C:\")),
        (r"C:\", None),
        ("c:", None),
        ("C:/", None),
        (r"\\server\share\", None),
        (r"\\server\share\docs", Some(r"\\server\share")),
        (r"\\server\share", None),
    ] {
        ui.update(|w, cx| {
            panel.update(cx, |view, cx| {
                view.targets.clear();
                view.state.left.active_tab_mut().unwrap().current_path = path.into();
                cx.notify();
            });
            w.render_frame(cx);
        });
        let root = ui.debug_bounds("sftp-bc-root-left").unwrap();
        ui.simulate_click(root.center(), Modifiers::default());
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(panel.read(cx).targets, target.into_iter().collect::<Vec<_>>(), "{path}"));
    }
}

struct Navigation {
    state: SftpWorkspaceState,
    visits: Vec<String>,
}

impl Render for Navigation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = &self.state.left;
        render_pane_toolbar(
            &NetcattyTokens::snow(),
            &self.state,
            pane,
            pane.active_tab().unwrap(),
            false,
            None,
            |view: &mut Self, action, _, _| match action {
                SftpAction::NavigateBack(_) => view.visits.push("back".into()),
                SftpAction::NavigateForward(_) => view.visits.push("forward".into()),
                SftpAction::NavigateHome(_) => view.visits.push("home".into()),
                SftpAction::NavigateTo { path, .. } => view.visits.push(path),
                _ => {}
            },
            cx,
        )
    }
}

#[::core::prelude::v1::test]
fn sftp_path_history_geometry_keyboard_order_and_disabled_controls() {
    let app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| {
                let mut state = SftpWorkspaceState::seeded_for_test();
                let tab = state.left.active_tab_mut().unwrap();
                tab.current_path = "/var/log".into();
                tab.history = vec!["/".into(), "/var/log".into(), "/etc".into()];
                tab.history_index = 1;
                Navigation { state, visits: Vec::new() }
            })
        }).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    let back = ui.debug_bounds("sftp-back-left").unwrap();
    let fwd = ui.debug_bounds("sftp-fwd-left").unwrap();
    let path = ui.debug_bounds("sftp-breadcrumb-left").unwrap();
    assert_eq!(back.size, size(px(20.), px(20.)));
    assert_eq!(fwd.size, back.size);
    assert_eq!(fwd.left() - back.right(), px(2.));
    assert_eq!(path.left() - fwd.right(), px(4.));
    assert_eq!(path.size.height, px(20.));
    for key in ["enter", "space", "enter", "space", "enter"] {
        ui.update(|w, cx| {
            w.focus_next(cx);
            w.render_frame(cx);
        });
        let keystroke = Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
        ui.run_until_parked();
    }
    ui.read(|cx| assert_eq!(panel.read(cx).visits, ["back", "forward", "home", "/", "/var"]));
    ui.update(|w, cx| {
        panel.update(cx, |view, cx| {
            view.visits.clear();
            view.state.left.active_tab_mut().unwrap().connection_status =
                crate::chrome::sftp::state::ConnectionStatus::Connecting;
            cx.notify();
        });
        w.render_frame(cx);
    });
    for target in [back, fwd] {
        ui.simulate_click(target.center(), Modifiers::default());
        ui.run_until_parked();
    }
    ui.read(|cx| assert!(panel.read(cx).visits.is_empty()));
}

#[::core::prelude::v1::test]
fn sftp_breadcrumb_drive_picker_is_local_only_and_unc_requires_context() {
    let app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        cx.set_global(drive_picker::TestDrives((1 << 2) | (1 << 25)));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Panel {
                state: SftpWorkspaceState::seeded_for_test(),
                targets: Vec::new(),
            })
        }).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    for (local, home, path, expected) in [
        (false, r"C:\Users", r"C:\work", r"C:\"),
        (true, r"C:\Users", "//server/share/work", r"\\server\share"),
        (true, "/home", "//server/share/work", "//server"),
        (true, r"C:\Users", r"C:\work", r"Z:\"),
    ] {
        ui.update(|w, cx| {
            panel.update(cx, |view, cx| {
                view.targets.clear();
                let tab = view.state.left.active_tab_mut().unwrap();
                tab.is_local = local;
                tab.home_path = home.into();
                tab.current_path = path.into();
                cx.notify();
            });
            w.render_frame(cx);
        });
        let chip = ui.debug_bounds("sftp-bc-left-0").unwrap();
        ui.simulate_click(chip.center(), Modifiers::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if expected == r"Z:\" {
            assert!(ui.debug_bounds("sftp-drive-left-C").is_some());
            assert!(ui.debug_bounds("sftp-drive-left-D").is_none());
            let item = ui.debug_bounds("sftp-drive-left-Z").unwrap();
            ui.simulate_click(item.center(), Modifiers::default());
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        assert!(ui.debug_bounds("sftp-drive-left-Z").is_none());
        ui.read(|cx| assert_eq!(panel.read(cx).targets, [expected], "{path}"));
    }
}

#[::core::prelude::v1::test]
fn sftp_breadcrumb_budget_preserves_root_hidden_labels_and_full_navigation_targets() {
    for (path, visible, omitted) in [
        (
            "/var/www/apps/netcatty/releases/current/public",
            ["var", "releases", "current", "public"],
            "www > apps > netcatty",
        ),
        (
            r"C:\Users\alice\projects\netcatty\src\components",
            ["C:", "netcatty", "src", "components"],
            "Users > alice > projects",
        ),
        (
            r"\\wsl.localhost\Ubuntu-22.04\home\alice\projects\netcatty\src",
            [r"\\wsl.localhost\Ubuntu-22.04", "projects", "netcatty", "src"],
            "home > alice",
        ),
    ] {
        let breadcrumb = BreadcrumbPath::new(path, "");
        let parts: Vec<_> = breadcrumb.segments().collect();
        let split = split_breadcrumb_parts(&parts, SFTP_BREADCRUMB_MAX_VISIBLE_PARTS);
        assert_eq!(split.leading.unwrap().1, visible[0]);
        let names: Vec<_> = split.trailing.iter().map(|(_, label, _)| label.as_str()).collect();
        assert_eq!(names, &visible[1..]);
        assert_eq!(split.hidden.iter().map(|(label, _)| *label).collect::<Vec<_>>().join(" > "), omitted);
        for (idx, _, target) in &split.trailing {
            assert_eq!(target.as_str(), parts[*idx].1);
        }
        assert_eq!(split.trailing.last().unwrap().2, path);
        for budget in [0., 1., 1.9, -3., f64::NAN, f64::INFINITY] {
            let only = split_breadcrumb_parts(&parts, budget);
            assert_eq!(only.leading.unwrap().1, visible[0]);
            assert!(only.trailing.is_empty());
            assert_eq!(only.hidden, &parts[1..]);
        }
    }
    assert!(split_breadcrumb_parts(&[], 0.).hidden.is_empty());
}

#[::core::prelude::v1::test]
fn sftp_breadcrumb_drive_menu_dismisses_and_reloads_without_navigating() {
    let app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        cx.set_global(drive_picker::TestDrives(1 << 2));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| {
                let mut state = SftpWorkspaceState::seeded_for_test();
                let tab = state.left.active_tab_mut().unwrap();
                tab.current_path = r"C:\Users\alice".into();
                tab.is_local = true;
                Panel { state, targets: Vec::new() }
            })
        }).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    let trigger = ui.debug_bounds("sftp-bc-left-0").unwrap().center();
    for outside in [false, true] {
        ui.simulate_click(trigger, Modifiers::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sftp-drive-left-C").is_some());
        assert_eq!(ui.debug_bounds("sftp-drive-left-Z").is_some(), outside);
        if outside {
            ui.simulate_click(point(px(5.), px(240.)), Modifiers::default());
        } else {
            ui.simulate_keystrokes("escape");
        }
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sftp-drive-left-C").is_none());
        ui.read(|cx| assert!(panel.read(cx).targets.is_empty()));
        ui.update(|_, cx| cx.set_global(drive_picker::TestDrives((1 << 2) | (1 << 25))));
    }
}
