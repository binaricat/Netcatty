#[path = "sqlite.rs"]
mod sqlite;
const MONITOR: &str = "com.binaricat.netcatty-monitor";
const DATABASE: &str = "com.binaricat.netcatty-database";
use crate::{
    chrome::vault::sidebar::VaultNavSidebarPrefs, runtime::plugin_host_views as views,
    shell::NetcattyShell, tokio_bridge::TokioRuntime, ui_bridge::UiInputRegistry,
};
use gpui_kit::{
    test::{TestQueryExt, TestWindowExt},
    *,
};
use netcatty_transport::traits::PluginHostService;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

async fn wait<T>(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    label: &str,
    mut ready: impl FnMut(&mut Window, &mut App) -> Option<T>,
) -> T {
    let start = Instant::now();
    loop {
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
        if let Some(value) = cx
            .update_window(window, |_, w, cx| {
                w.render_frame(cx);
                ready(w, cx)
            })
            .unwrap()
        {
            return value;
        }
        if start.elapsed() >= Duration::from_secs(12) {
            cx.update_window(window, |_, w, _| {
                for e in w.elements().iter().filter(|e| e.visible()).take(100) {
                    eprintln!("{:?} {:?}", e.path().last(), e.label());
                }
            })
            .unwrap();
            panic!("timeout: {label}");
        }
    }
}

async fn click(cx: &mut AsyncApp, window: AnyWindowHandle, id: &'static str) {
    eprintln!("click {id}");
    wait(cx, window, id, |w, cx| {
        w.try_find(id).filter(|el| el.visible())?;
        w.click(id, cx);
        Some(())
    })
    .await
}

async fn check_count(cx: &mut AsyncApp, window: AnyWindowHandle, count: usize) {
    let label = format!("selection {count}");
    wait(cx, window, &label, |w, cx| {
        let expected = netcatty_ui::i18n::Messages::current(cx).format(
            "selectHost.continueWithCount",
            &[("count", &count.to_string())],
        );
        let button = w.try_find("plugin-approve")?;
        (button.label() == Some(expected.as_str())
            && button.disabled().unwrap_or(false) == (count == 0 || count > 50))
            .then_some(())
    })
    .await;
    eprintln!("PASS {label}");
}

async fn exercise(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    shell: Entity<NetcattyShell>,
    path: PathBuf,
) {
    let view = wait(cx, window, "vault page", |w, cx| {
        let page = cx
            .global::<VaultNavSidebarPrefs>()
            .plugin_pages
            .first()?
            .clone();
        shell.update(cx, |s, cx| s.seed_picker_window(w, cx));
        cx.global_mut::<VaultNavSidebarPrefs>()
            .selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        Some(page.plugin_view_id)
    })
    .await;
    for approve in [false, true] {
        wait(cx, window, "Add Hosts", |w, cx| {
            let button = [
                "+ Add Hosts",
                "+ 添加主机",
                "+ Select Vault Hosts",
                "+ 选择 Vault 主机",
            ]
            .iter()
            .find_map(|name| w.try_find_by_label(name))?;
            w.click(button.path().last()?.clone(), cx);
            Some(())
        })
        .await;
        let (key, weak) = wait(cx, window, "picker", |w, cx| {
            let key = shell.read(cx).active_picker_key(cx)?;
            let input = UiInputRegistry::input(window.window_id(), &key, cx)?;
            w.try_find("snippet-target-host-mock-0")?;
            assert!(w.try_find("snippet-target-host-mock-3").is_none());
            assert!(w.try_find("snippet-target-host-mock-4").is_none());
            assert!(input.read(cx).value().is_empty());
            Some((key, input.downgrade()))
        })
        .await;
        check_count(cx, window, 0).await;
        if !approve {
            click(cx, window, "snippet-target-select-group-Large").await;
            check_count(cx, window, 50).await;
            click(cx, window, "snippet-target-host-mock-0").await;
            check_count(cx, window, 51).await;
            click(cx, window, "plugin-approve").await;
            check_count(cx, window, 51).await;
            click(cx, window, "snippet-target-host-mock-0").await;
            check_count(cx, window, 50).await;
            click(cx, window, "snippet-target-select-group-Large").await;
            check_count(cx, window, 0).await;
            click(cx, window, "snippet-target-tags").await;
            click(cx, window, "snippet-target-tag-east").await;
            click(cx, window, "snippet-target-tags").await;
            wait(cx, window, "east filter", |w, _| {
                w.try_find("snippet-target-host-mock-0")
                    .is_none()
                    .then_some(())
            })
            .await;
        }
        click(cx, window, "snippet-target-host-mock-2").await;
        cx.update_window(window, |_, w, cx| {
            UiInputRegistry::focus(&key, w, cx);
            w.input("host1.invalid", cx);
        })
        .unwrap();
        wait(cx, window, "only search hit", |w, _| {
            w.try_find("snippet-target-host-mock-1")?;
            w.try_find("snippet-target-host-mock-2")
                .is_none()
                .then_some(())
        })
        .await;
        check_count(cx, window, 1).await;
        click(cx, window, "snippet-target-host-mock-1").await;
        check_count(cx, window, 2).await;
        click(
            cx,
            window,
            if approve {
                "plugin-approve"
            } else {
                "plugin-cancel"
            },
        )
        .await;
        wait(cx, window, "input released", |_, cx| {
            (shell.read(cx).active_picker_key(cx).is_none() && weak.upgrade().is_none())
                .then_some(())
        })
        .await;
        if !approve {
            let raw = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(!raw.contains(".invalid") && !raw.contains("Private note"));
            eprintln!("PASS cancel and release");
        }
    }
    wait(cx, window, "exactly two selected hosts", |_, _| {
        let raw = std::fs::read_to_string(&path).ok()?;
        assert!(
            !raw.contains("Private note")
                && !raw.contains("Only private")
                && !raw.contains("host0.invalid")
        );
        let data: serde_json::Value = serde_json::from_str(&raw).ok()?;
        let hosts: serde_json::Value =
            serde_json::from_str(data["monitor:hosts"].as_str()?).unwrap();
        let hosts = hosts.as_object()?;
        if hosts.len() != 2 {
            return None;
        }
        let panels: serde_json::Value =
            serde_json::from_str(data["monitor:panels"].as_str()?).unwrap();
        let ids = panels[0]["hostIds"].as_array()?;
        if ids.len() != 2 {
            return None;
        }
        assert_ne!(ids[0], ids[1]);
        assert!(ids
            .iter()
            .all(|id| hosts.contains_key(id.as_str().unwrap())));
        for name in ["host1.invalid", "host2.invalid"] {
            assert!(hosts
                .iter()
                .any(|(id, h)| id.starts_with("hb_") && h["hostname"] == name));
        }
        Some(())
    })
    .await;
    let (owner, tree) = cx.update(|cx| {
        let refs = (
            views::mount(&view, cx),
            std::sync::Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
        );
        let service = views::command_service(cx).unwrap();
        TokioRuntime::handle(cx)
            .block_on(service.set_enabled("com.binaricat.netcatty-monitor", false))
            .unwrap();
        views::sync_vault_pages(cx);
        refs
    });
    wait(cx, window, "worker view released", |_, _| {
        (owner.upgrade().is_none() && tree.upgrade().is_none()).then_some(())
    })
    .await;
    println!("PASS Monitor native host selection and release");
}

pub(super) fn run() {
    std::panic::set_hook(Box::new(|err| {
        eprintln!("{err}");
        std::process::exit(1)
    }));
    let profile = PathBuf::from(std::env::var_os("NETCATTY_UI_TEST_PROFILE").unwrap());
    let phase = std::env::var("NETCATTY_NATIVE_SQLITE").unwrap_or_default();
    let database = match phase.as_str() {
        "" => false,
        "save" | "restore" => true,
        _ => panic!("unknown SQLite phase"),
    };
    let restoring = phase == "restore";
    assert!(profile.is_absolute());
    if restoring {
        let previous = std::fs::read_to_string(profile.join("sqlite-saved")).unwrap();
        assert_ne!(previous, std::process::id().to_string());
    } else {
        assert!(profile.read_dir().unwrap().next().is_none());
    }
    let package = PathBuf::from(std::env::var_os("NETCATTY_PICKER_PACKAGE").unwrap());
    gpui_kit::application()
        .with_assets(crate::assets::AppAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
            crate::ui_bridge::UiInputRegistry::init(cx);
            crate::ui_bridge::ResizeLayoutGlobal::init(cx);
            TokioRuntime::init(cx);
            crate::assets::register_startup_fonts(cx);
            let appearance = crate::theme::init_appearance(cx);
            let (window, shell) = gpui_kit::open_window(
                WindowOptions {
                    show: false,
                    focus: false,
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(1440.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |w, cx| cx.new(|cx| NetcattyShell::new(appearance, w, cx)),
            )
            .unwrap();
            let service = views::command_service(cx).unwrap();
            assert!(service.plugins_root().starts_with(&profile));
            let rt = TokioRuntime::handle(cx);
            let id = if database { DATABASE } else { MONITOR };
            if !restoring {
                let entry = rt.block_on(service.install_ncpkg(&package)).unwrap();
                assert_eq!(entry.id, id);
                assert_eq!(entry.version, if database { "0.3.6" } else { "0.2.6" });
                rt.block_on(service.set_enabled(id, true)).unwrap();
                if !database {
                    for (name, mode) in [
                        ("storage", "allow"),
                        ("vault.hostExec", "deny"),
                        ("ui.interact", "allow"),
                        ("vault.metadata", "allow"),
                    ] {
                        let policy = service.permission_snapshot(id, &entry.version).unwrap();
                        service
                            .set_permission_mode(id, name, mode, &policy.policy_revision)
                            .unwrap();
                    }
                }
            }
            let path = service
                .plugins_root()
                .join("data")
                .join(id)
                .join("storage.json");
            views::sync_vault_pages(cx);
            cx.spawn(async move |cx| {
                if database {
                    sqlite::exercise(cx, window, shell, path, restoring).await;
                    if !restoring {
                        std::fs::write(
                            profile.join("sqlite-saved"),
                            std::process::id().to_string(),
                        )
                        .unwrap();
                    }
                } else {
                    exercise(cx, window, shell, path).await;
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
