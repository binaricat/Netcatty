//! Synthetic desktop shell. No network or saved credentials.
use super::*;
use gpui_kit::test::TestWindowExt;

struct Fixture {
    tokens: NetcattyTokens,
    name: &'static str,
    width: f32,
}

impl Render for Fixture {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connecting = self.name.starts_with("connecting");
        let tab = WorkTabItem {
            id: self.name.into(),
            title: "win11-prod".into(),
            kind: crate::model::WorkTabKind::Rdp,
            distro: Some("windows".into()),
            host_id: Some("lab".into()),
            address: Some("lab.invalid".into()),
            status: if connecting {
                SessionStatus::Connecting
            } else {
                SessionStatus::Disconnected
            },
        };
        ensure_session_ui(&tab.id, HostProtocol::Rdp, "operator", None, cx);
        mutate_session_ui(&tab.id, cx, |s| {
            s.endpoint = Some(("lab.invalid".into(), 3389));
            s.stage_message = "Connecting to RDP server...".into();
            s.connection_intent = if connecting {
                ConnectionIntent::Active
            } else {
                ConnectionIntent::Idle
            };
        });
        div().flex().size_full().child(render_remote_desktop_pane(
            w.window_handle().window_id(),
            &self.tokens,
            &tab,
            None,
            self.width,
            None,
            DesktopPaneHost::Main { focus_auth: true },
            |_, _, _, _| {},
            cx,
        ))
    }
}

#[::core::prelude::v1::test]
#[ignore = "isolated test profile, macOS Metal and NETCATTY_DESKTOP_CAPTURE"]
fn remote_connection_capture() {
    let out = PathBuf::from(std::env::var_os("NETCATTY_DESKTOP_CAPTURE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let tokens = app.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        UiInputRegistry::init(cx);
        cx.set_reduce_motion(true);
        let theme = crate::theme::init_appearance(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("zh-CN"));
        theme.read(cx).tokens()
    });
    for (name, width) in [
        ("connecting", 960.),
        ("disconnected", 960.),
        ("disconnected-narrow", 390.),
    ] {
        let handle = app.update(|cx| {
            let (h, _) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(width), px(610.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|_| Fixture {
                        tokens: tokens.clone(),
                        name,
                        width,
                    })
                },
            )
            .unwrap();
            h.into()
        });
        for _ in 0..5 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        app.capture_screenshot(handle)
            .unwrap()
            .save(out.join(format!("g-{name}.png")))
            .unwrap();
    }
}
