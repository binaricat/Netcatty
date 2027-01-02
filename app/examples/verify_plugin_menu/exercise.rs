//! Trigger only this process's own AppKit menu. The fixture has no network,
//! filesystem, terminal or credential permissions.
use crate::{
    fixture, memory, runtime::plugin_host_views as views, shell, tokio_bridge::TokioRuntime,
};
use gpui_kit::*;
use netcatty_transport::traits::PluginHostService;
use objc2::rc::{Retained, Weak};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::MainThreadMarker;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn menu() -> Option<Retained<NSMenu>> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let bar = app.mainMenu()?;
    (0..bar.numberOfItems())
        .filter_map(|i| bar.itemAtIndex(i)?.submenu())
        .filter(|sub| sub.numberOfItems() > 0)
        .find(|sub| {
            sub.itemAtIndex(0)
                .is_some_and(|item| item.title().to_string().starts_with("Inspect"))
        })
}

async fn wait<T>(cx: &AsyncApp, label: &str, ready: impl Fn(&mut App) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
        if let Some(result) = cx.update(&ready) {
            return result;
        }
        assert!(Instant::now() < end, "timeout: {label}");
    }
}

async fn exercise(cx: &AsyncApp) {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    let first = wait(cx, "application menu", |_| menu()).await;
    let main = app.mainMenu().unwrap();
    let sentinel = NSMenuItem::new(mtm);
    sentinel.setTitle(&first.title());
    let sentinel_menu = NSMenu::new(mtm);
    sentinel_menu.setTitle(&first.title());
    sentinel.setSubmenu(Some(&sentinel_menu));
    main.addItem(&sentinel);
    drop(first);
    let count = main.numberOfItems();
    for n in 1..=fixture::cycles() {
        let old = {
            let submenu = menu().unwrap();
            assert_eq!(submenu.numberOfItems(), 3);
            let first = submenu.itemAtIndex(0).unwrap();
            assert!(first.isEnabled());
            assert_eq!(first.state(), 1);
            assert!(first.image().is_some(), "theme image");
            assert!(submenu.itemAtIndex(1).unwrap().isSeparatorItem());
            assert!(!submenu.itemAtIndex(2).unwrap().isEnabled());
            assert!(
                submenu.itemAtIndex(2).unwrap().image().is_some(),
                "package image"
            );
            assert_eq!(main.numberOfItems(), count);
            assert!(main.indexOfItem(&sentinel) >= 0);
            submenu.performActionForItemAtIndex(0);
            Weak::from_retained(&submenu)
        };
        let (key, owner, tree) = wait(cx, "native action -> installed command -> panel", |cx| {
            let key = views::overlay::active_key(cx)?;
            let tree = views::semantic_state(key, cx)?;
            assert_eq!(tree.node("marker")?.text, "run");
            Some((
                key.to_owned(),
                views::mount(key, cx),
                std::sync::Arc::downgrade(&tree),
            ))
        })
        .await;
        cx.update(|cx| {
            views::overlay::close(&key, cx);
            shell::refresh_plugin_application_menu(cx);
        });
        wait(cx, "old menu, panel and tree released", |_| {
            (old.load().is_none() && owner.upgrade().is_none() && tree.upgrade().is_none())
                .then_some(())
        })
        .await;
        if n % 10 == 0 {
            eprintln!("AppKit cycle {n}");
            memory::report();
        }
    }
    if fixture::cycles() >= 100 {
        // Record the same window beyond the 10-second activation deadline.
        // An accumulation of pending timers would drop only after this wait.
        cx.background_executor()
            .timer(Duration::from_secs(11))
            .await;
        eprintln!("AppKit after idle");
        memory::report();
    }
    cx.update(|cx| {
        let host = views::command_service(cx).unwrap();
        TokioRuntime::handle(cx)
            .block_on(host.set_enabled("org.example.apps", false))
            .unwrap();
        views::sync_vault_pages(cx);
    });
    wait(cx, "disabled plugin removed", |_| {
        menu().is_none().then_some(())
    })
    .await;
    assert_eq!(main.numberOfItems(), count - 1);
    assert!(main.indexOfItem(&sentinel) >= 0);
    main.removeItem(&sentinel);
    println!(
        "PASS: {} AppKit dispatches, native items and panels released, existing menu preserved",
        fixture::cycles()
    );
}

pub(super) fn run() {
    std::panic::set_hook(Box::new(|error| {
        eprintln!("{error}");
        std::process::exit(1);
    }));
    let root = PathBuf::from(
        std::env::var_os("NETCATTY_UI_TEST_PROFILE").expect("run application-menu.sh"),
    );
    assert!(root.is_absolute() && root.read_dir().unwrap().next().is_none());
    let package = root.join("apps.ncpkg");
    fixture::package(&package);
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
            // A packaged app can start with an AppKit-created, empty application submenu.
            let mtm = MainThreadMarker::new().unwrap();
            let app = NSApplication::sharedApplication(mtm);
            let bar = NSMenu::new(mtm);
            let root = NSMenuItem::new(mtm);
            let application = NSMenu::new(mtm);
            root.setSubmenu(Some(&application));
            bar.addItem(&root);
            app.setMainMenu(Some(&bar));
            let _ = gpui_kit::open_window(
                WindowOptions {
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| shell::NetcattyShell::new(appearance, window, cx)),
            )
            .unwrap();
            shell::refresh_plugin_application_menu(cx);
            assert_eq!(application.numberOfItems(), 2);
            for (index, key) in [(0, "h"), (1, "q")] {
                let item = application.itemAtIndex(index).unwrap();
                assert_eq!(item.keyEquivalent().to_string(), key);
            }
            let host = views::command_service(cx).unwrap();
            let rt = TokioRuntime::handle(cx);
            let plugin = rt.block_on(host.install_ncpkg(&package)).unwrap();
            rt.block_on(host.set_enabled(&plugin.id, true)).unwrap();
            views::sync_vault_pages(cx);
            cx.spawn(async move |cx| {
                exercise(cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
