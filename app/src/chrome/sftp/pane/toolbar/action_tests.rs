use super::*;
use gpui_kit::test::TestWindowExt;

struct Actions {
    state: SftpWorkspaceState,
    copies: usize,
    refreshes: usize,
}

impl Render for Actions {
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
                SftpAction::CopyCurrentPath(_) => view.copies += 1,
                SftpAction::RefreshPane(_) => view.refreshes += 1,
                _ => {}
            },
            cx,
        )
    }
}

#[::core::prelude::v1::test]
fn sftp_refresh_animation_and_empty_copy_follow_the_displayed_tab() {
    let app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Actions {
                state: SftpWorkspaceState::seeded_for_test(),
                copies: 0,
                refreshes: 0,
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    for (loading, reconnecting, connecting, session, spinning) in [
        (false, false, false, false, false),
        (true, false, true, false, true),
        (true, false, true, true, false),
        (true, false, false, true, true),
        (true, true, false, false, false),
    ] {
        ui.update(|w, cx| {
            panel.update(cx, |view, cx| {
                let tab = view.state.left.active_tab_mut().unwrap();
                tab.loading = loading;
                tab.reconnecting = reconnecting;
                tab.connect_request = connecting.then(uuid::Uuid::new_v4);
                tab.source_session_id = session.then(|| "live".into());
                tab.current_path = if loading {
                    "/tmp".into()
                } else {
                    String::new()
                };
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("sftp-bookmarks-left").unwrap().size, size(px(20.), px(20.)));
        let spinner = ui.debug_bounds("sftp-refresh-spinning");
        assert_eq!(
            spinner.map(|b| b.size),
            spinning.then(|| size(px(14.), px(14.)))
        );
        for id in ["sftp-copy-path-left", "sftp-refresh-left"] {
            let button = ui.debug_bounds(id).unwrap();
            assert_eq!(button.size, size(px(24.), px(24.)));
            ui.simulate_click(button.center(), Modifiers::default());
            ui.run_until_parked();
        }
    }
    ui.read(|cx| {
        assert_eq!(panel.read(cx).copies, 4);
        assert_eq!(panel.read(cx).refreshes, 5);
    });
}

#[::core::prelude::v1::test]
fn sftp_inline_actions_show_current_mode_and_describe_the_next_mode() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    for active in [false, true] {
        let tab = state.left.active_tab_mut().unwrap();
        tab.view_mode = if active {
            SftpViewMode::Tree
        } else {
            SftpViewMode::List
        };
        tab.density = if active {
            SftpListDensity::Compact
        } else {
            SftpListDensity::Comfortable
        };
        tab.show_hidden = active;
        let pane = &state.left;
        let items = controls::controls(&state, pane, pane.active_tab().unwrap(), false).inline;
        let find = |key: &str| items.iter().find(|item| item.key == key).unwrap();
        let mode = find("viewMode");
        let density = find("listDensity");
        let hidden = find("showHidden");
        assert!(matches!(
            (mode.icon, active),
            (IconName::List, false) | (IconName::ListTree, true)
        ));
        assert_eq!(
            mode.label,
            if active {
                "sftp.viewMode.switchToList"
            } else {
                "sftp.viewMode.switchToTree"
            }
        );
        assert!(matches!(density.icon, IconName::Rows3));
        assert_eq!(density.active, active);
        assert_eq!(
            density.label,
            if active {
                "sftp.listDensity.switchToComfortable"
            } else {
                "sftp.listDensity.switchToCompact"
            }
        );
        assert!(matches!(
            (hidden.icon, active),
            (IconName::Eye, false) | (IconName::EyeOff, true)
        ));
        assert_eq!(hidden.active, active);
    }
}
