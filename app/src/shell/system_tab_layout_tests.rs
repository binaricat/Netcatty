use super::*;
use crate::chrome::side_panel::{
    state::{SystemManagerTab as Tab, SystemSessionState},
    system_manager::{render_system_manager_panel, tab_layout::KEY},
};
use crate::shell::ui_test_support::{menu, offline_window};
use serde_json::{json, Value};

// Use the shell dispatch/persistence paths with a synthetic connected projection.
// No terminal, probe, polling task or live remote is required.
struct Fixture(Entity<NetcattyShell>);
impl Render for Fixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens =
            crate::theme::AppearanceStore::new(crate::theme::ResolvedThemeMode::Dark).tokens();
        let mut state = self.0.read(cx).side_panel_state.system.clone();
        state.session_state = SystemSessionState::Connected;
        let shell = self.0.clone();
        let panel = render_system_manager_panel(
            &tokens,
            &state,
            280.,
            std::rc::Rc::new(move |action, w, cx| {
                shell.update(cx, |s, cx| s.handle_side_panel_action(action, w, cx));
                w.refresh();
            }),
            window,
            cx,
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex().flex_col().w(px(280.)).h_full().child(panel))
    }
}

fn fixture(root: &std::path::Path) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    let (mut app, shell, _main) = offline_window(root);
    app.update(|cx| {
        shell.update(cx, |s, _| {
            s.side_panel_state.system.capabilities = Some(
                netcatty_transport::system_manager::ExtendedSystemCapabilities {
                    target_os: "linux".into(),
                    has_ss: true,
                    has_systemctl: true,
                    ..Default::default()
                },
            );
        })
    });
    let (handle, _) = app.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(920.), px(720.)),
                ))),
                ..Default::default()
            },
            cx,
            |_, cx| cx.new(|_| Fixture(shell.clone())),
        )
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    frame(&mut ui);
    (app, shell, ui)
}

#[::core::prelude::v1::test]
fn narrow_system_tab_menu_closes_on_second_click() {
    let profile = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(profile.path().to_owned())
        .unwrap()
        .update_local_ui(KEY, |v: &mut Value| {
            *v = json!({"order":[],"placement":{"ports":"collapse"}})
        })
        .unwrap();
    let (_app, shell, mut ui) = fixture(profile.path());
    click(&mut ui, "sp-sys-tab-overflow");
    assert!(ui.read(|cx| shell.read(cx).side_panel_state.system.tab_overflow_open));
    click(&mut ui, "sp-sys-tab-overflow");
    assert!(!ui.read(|cx| shell.read(cx).side_panel_state.system.tab_overflow_open));
}

#[::core::prelude::v1::test]
fn right_click_persists_and_restores_tabs() {
    let profile = tempfile::tempdir().unwrap();
    const BAR: &str = "sp-sys-tabs-bar";
    const PORTS: &str = "sp-sys-tab-ports";
    const MORE: &str = "sp-sys-tab-overflow";
    {
        let (_app, shell, mut ui) = fixture(profile.path());
        assert!(ui.debug_bounds(MORE).is_none());
        assert_eq!(width(&mut ui, PORTS), 24.);
        menu(&mut ui, BAR);
        assert!(ui.debug_bounds("toolbar-custom-gpu").is_none());
        click(&mut ui, "toolbar-custom-ports");
        click(&mut ui, "toolbar-ports-earlier");
        assert!(
            ui.debug_bounds(PORTS).unwrap().left()
                < ui.debug_bounds("sp-sys-tab-processes").unwrap().left()
        );
        menu(&mut ui, PORTS);
        click(&mut ui, "toolbar-custom-ports");
        click(&mut ui, "toolbar-ports-collapse");
        assert!(ui.debug_bounds(PORTS).is_none());
        click(&mut ui, MORE);
        click(&mut ui, "sp-sys-tab-ovf-ports");
        assert_eq!(
            ui.read(|cx| shell.read(cx).side_panel_state.system.active_tab),
            Tab::Ports
        );
        menu(&mut ui, BAR);
        click(&mut ui, "toolbar-custom-ports");
        click(&mut ui, "toolbar-ports-hide");
        assert!(ui.debug_bounds(MORE).is_none());
        assert_eq!(
            ui.read(|cx| shell.read(cx).side_panel_state.system.active_tab),
            Tab::Overview
        );
    }
    let (_app, shell, mut ui) = fixture(profile.path());
    assert!(ui.debug_bounds(PORTS).is_none());
    assert_eq!(
        ui.read(|cx| shell.read(cx).side_panel_state.system.tab_layout["order"][1].clone()),
        json!("ports")
    );
    menu(&mut ui, BAR);
    click(&mut ui, "toolbar-custom-ports");
    click(&mut ui, "toolbar-ports-show");
    assert!(ui.debug_bounds(PORTS).is_some());
    menu(&mut ui, BAR);
    click(&mut ui, "toolbar-custom-reset");
    assert!(
        ui.debug_bounds(PORTS).unwrap().left()
            > ui.debug_bounds("sp-sys-tab-processes").unwrap().left()
    );
}

#[::core::prelude::v1::test]
fn workspace_system_header_follows_the_focused_session_on_every_tab() {
    use crate::shell::ui_test_support::split_right;
    use netcatty_domain::models::settings::SessionNetworkTarget;

    const HEADER: &str = "terminal-system-host-header";
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(profile.path());
    let left = ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.start_local_tab(None, cx);
        s.sync_system_session_guard(cx);
        assert!(s.side_panel_state.system.workspace_host.is_none());
        let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
        s.workspace_controller.sessions.get_session(&sid).unwrap()
    }));
    frame(&mut ui);
    assert!(ui.debug_bounds(HEADER).is_none());

    let right = split_right(&mut ui, &shell, &left);
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.side_panel_state.system.active_tab = Tab::Processes;
        s.sync_system_session_guard(cx);
        let local = s.side_panel_state.system.workspace_host.as_ref().unwrap();
        assert!(local.tooltip().ends_with(" · local@localhost:22"));
        let sid = right.update(cx, |session, _| {
            session.label = "Lab".into();
            session.network_target = Some(SessionNetworkTarget {
                hostname: "2001:db8::3".into(),
                username: "dev".into(),
                port: Some(2200),
            });
            session.session_id.clone()
        });
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        workspace.update(cx, |ws, cx| ws.set_focused(sid, cx));
    }));
    for tab in [Tab::Processes, Tab::Ports, Tab::Services, Tab::Docker, Tab::Tmux, Tab::Gpu, Tab::Overview] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.system.active_tab = tab;
                s.sync_system_session_guard(cx);
                let host = s.side_panel_state.system.workspace_host.as_ref().unwrap();
                assert_eq!(host.tooltip(), "Lab · dev@[2001:db8::3]:2200");
            });
            w.refresh();
        });
        frame(&mut ui);
        let header = ui.debug_bounds(HEADER).unwrap();
        let tabs = ui.debug_bounds("sp-sys-tabs-bar").unwrap();
        assert_eq!(header.size.height, px(33.));
        assert_eq!(header.bottom(), tabs.top());
    }
    app.quit();
}
