//! Isolated mock vault with an offline host editor. No connection or script execution.
use super::*;
use crate::shell::ui_test_support;
use gpui_kit::{HeadlessAppContext, test::TestWindowExt};

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_QUEUE_CAPTURE and the macOS Metal renderer"]
fn host_script_queue_capture() {
    let output = "NETCATTY_QUEUE_CAPTURE";
    let out = std::path::PathBuf::from(std::env::var_os(output).unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, shell) = app.update(|cx| {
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
            .update_settings(|s| s.ui_language = "en".into())
            .unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();

        let mut payload = vault.payload().clone();
        payload.hosts = serde_json::from_value(serde_json::json!([
            {"id": "a", "label": "Atlas", "hostname": "atlas.invalid", "username": "root", "port": 22, "protocol": "ssh", "tags": [], "group": "Lab", "connectScriptIds": ["one", "two"]},
            {"id": "b", "label": "Boreal", "hostname": "boreal.invalid", "username": "root", "port": 22, "protocol": "ssh", "tags": []},
            {"id": "c", "label": "Canary", "hostname": "canary.invalid", "username": "root", "port": 22, "protocol": "ssh", "tags": []}
        ])).unwrap();
        payload.snippets = serde_json::from_value(serde_json::json!([
            {"id": "all", "label": "Session audit", "command": "return 1", "kind": "script", "trigger": "onConnect", "language": "javascript", "targetsAllHosts": true},
            {"id": "lab", "label": "Lab defaults", "command": "return 1", "kind": "script", "trigger": "onConnect", "language": "javascript", "targetGroups": ["Lab"]},
            {"id": "one", "label": "Check services", "command": "return 1", "kind": "script", "trigger": "onConnect", "language": "javascript", "targets": ["a"]},
            {"id": "two", "label": "Show disk usage", "command": "return 1", "kind": "script", "trigger": "onConnect", "language": "javascript", "targets": ["a"]},
            {"id": "manual", "label": "Read uptime", "command": "return 1", "kind": "script", "trigger": "manual", "language": "javascript"}
        ])).unwrap();
        vault.replace_payload(payload).unwrap();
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
                .update(cx, |store, cx| store.set_ui_language("en", cx));

            s.set_active_tab_id(VAULT_TAB_ID.into());

            cx.notify();
        });
        (main.into(), shell)
    });
    let scroll = std::env::var("NETCATTY_QUEUE_SCROLL")
        .ok()
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(1048.);
    for name in ["queue", "queue-added"] {
        for frame in 0..6 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                if frame == 0 {
                    if name == "queue" {
                        shell.update(cx, |s, cx| {
                            s.open_edit_host_aside("a", w, cx);
                            cx.notify();
                        });
                    } else {
                        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                            s.edited_queue = Some(vec!["one".into(), "two".into(), "manual".into()])
                        });
                        w.refresh();
                    }
                }
                if frame == 2 {
                    shell
                        .read(cx)
                        .host_editor_scroll
                        .set_offset(point(px(0.), px(-scroll)));
                    w.refresh();
                }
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
