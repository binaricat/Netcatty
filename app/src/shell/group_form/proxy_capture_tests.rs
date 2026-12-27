//! Independent proxy comparison, with no user profile or external endpoint.
use super::*;
use gpui_kit::{test::TestWindowExt, HeadlessAppContext};
use netcatty_domain::models::Host;

#[::core::prelude::v1::test]
#[ignore = "isolated Metal capture, set NETCATTY_GROUP_PROXY_CAPTURE"]
fn group_proxy_metal_capture() {
    let out = std::path::PathBuf::from(std::env::var_os("NETCATTY_GROUP_PROXY_CAPTURE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let language = "en";
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, shell) = app.update(|cx| {
        cx.set_global(crate::chrome::vault::aside::SerialPortFixture(Vec::new()));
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
            .update_settings(|s| { s.ui_language = language.into();  })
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

        shell.update(cx, |s, cx| {
            s.appearance
                .update(cx, |store, cx| store.set_ui_language(language, cx));
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = [
                ("a", "Atlas", "atlas.invalid"),
                ("b", "Boreal", "boreal.invalid"),
                ("c", "Canary", "canary.invalid"),
            ]
            .into_iter()
            .map(|(id, label, hostname)| Host {
                id: id.into(),
                label: label.into(),
                hostname: hostname.into(),
                username: "root".into(),
                port: Some(22),
                ..Default::default()
            })
            .collect();

            data.hosts[0].group=Some("Lab".into());
            data.identities=serde_json::from_value(serde_json::json!([{"id":"i","label":"Lab Operator","username":"demo","authMethod":"password","password":"synthetic","created":1700000000000_i64}])).unwrap();
            data.proxy_profiles=serde_json::from_value(serde_json::json!([{"id":"p","label":"Lab Proxy","config":{"type":"socks5","host":"proxy.invalid","port":1080},"createdAt":1700000000000_i64}])).unwrap();
            data.group_configs=serde_json::from_value(serde_json::json!([{"path":"Lab","hostChain":{"hostIds":["b"]},"startupCommand":"cd /srv/atlas\npwd","startupCommandRunMode":"lineDelay"}])).unwrap();
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode=VaultViewMode::Grid;
            cx.notify();
        });
        (main.into(),shell)
    });
    app.update_window(handle, |_, w, cx| {
        shell.update(cx, |s, cx| s.open_group_form("Lab", w, cx))
    })
    .unwrap();
    for (page, target) in [
        ("empty", ""),
        ("custom", "group-aside-open-proxy"),
        ("profiles", "host-proxy-source"),
        ("profile", "host-proxy-source-list-option-2"),
        ("", "host-proxy-source"),
        ("", "host-proxy-source-list-option-1"),
        ("credentials", "host-proxy-credentials"),
        ("identity", "host-proxy-credentials-list-option-1"),
        ("ready", "host"),
        ("summary", "save"),
    ] {
        match target {
            "" => {}
            "host" => app
                .update_window(handle, |_, w, cx| {
                    assert_eq!(
                        UiInputRegistry::value(
                            w.window_handle().window_id(),
                            KEY_SUB_PROXY_PORT,
                            cx
                        ),
                        "8080"
                    );
                    UiInputRegistry::set_value(KEY_SUB_PROXY_HOST, "relay.invalid", w, cx);
                    w.refresh();
                })
                .unwrap(),
            "save" => pointer(&mut app, handle, 1155., 67.),
            "group-aside-open-proxy" => pointer(&mut app, handle, 930., 222.),
            "host-proxy-source" => pointer(&mut app, handle, 1050., 178.),
            "host-proxy-credentials" => pointer(&mut app, handle, 1050., 474.),
            _ => {
                let end = target.ends_with("option-2") || target.contains("credentials");
                app.update_window(handle, |_, w, cx| {
                    if end {
                        w.press("end", cx);
                    } else {
                        w.press("up", cx);
                    }
                    w.render_frame(cx);
                    w.press("enter", cx);
                })
                .unwrap();
            }
        }
        for i in 0..6 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                if matches!(page, "empty" | "summary") && i == 2 {
                    shell
                        .read(cx)
                        .host_editor_scroll
                        .set_offset(point(px(0.), px(-10000.)));
                    w.refresh();
                }
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        if page == "summary" {
            app.update_window(handle, |_, _, cx| {
                assert_eq!(shell.read(cx).aside_sub_panel, None)
            })
            .unwrap();
        }
        if !page.is_empty() {
            let image = app.capture_screenshot(handle).unwrap();
            image.save(out.join(format!("g-{page}.png"))).unwrap();
        }
    }
}
fn pointer(app: &mut HeadlessAppContext, handle: AnyWindowHandle, x: f32, y: f32) {
    use gpui_kit::InputEvent as _;
    let position = point(px(x), px(y));
    let button = MouseButton::Left;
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
