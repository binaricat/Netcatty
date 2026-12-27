use super::*;
use crate::{
    shell::ui_test_support::{click, test_app, wait, window_with_app},
    tokio_bridge::TokioRuntime,
};
use netcatty_transport::traits::PluginHostService;
#[path = "fixture.rs"]
mod fixture;

const BUTTON: &str = "plugin-application-menu";
const RUN: &str = "plugin-application-command-0";
const DISABLED: &str = "plugin-application-command-1";

#[::core::prelude::v1::test]
fn installed_application_menu_dispatches_and_revokes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("application.ncpkg");
    fixture::package(&path);
    let app = test_app();
    app.background_executor.allow_parking();
    let (app, shell, mut ui) = window_with_app(root.path(), app);
    let (host, runtime) = ui.read(|cx| {
        let dir = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(dir), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx)
    });
    wait(&mut ui, "application menu", |u| {
        u.debug_bounds(BUTTON).is_some()
    });
    let stale = ui.read(|cx| {
        let rows = &cx.global::<ApplicationMenu>().rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Inspect");
        assert_eq!(rows[0].shortcut, "Ctrl+L");
        assert_eq!(rows[0].checked, Some(true));
        assert!(starts_group(rows, 1));
        assert!(!rows[1].enabled);
        rows[0].clone()
    });
    click(&mut ui, BUTTON);
    assert!(ui.debug_bounds(RUN).is_some());
    click(&mut ui, DISABLED);
    assert!(ui.debug_bounds("plugin-overlay-panel").is_none());
    if ui.debug_bounds(RUN).is_some() {
        click(&mut ui, BUTTON);
    }
    assert!(ui.debug_bounds(RUN).is_none());
    ui.update(|window, cx| {
        views::update_visibility(false, true, cx);
        assert!(cx.global::<ApplicationMenu>().rows.is_empty());
        dispatch(stale.clone(), false, window, cx);
        assert!(views::overlay::active_key(cx).is_none());
        views::update_visibility(true, false, cx);
    });
    wait(&mut ui, "menu restored after unlock", |u| {
        u.debug_bounds(BUTTON).is_some()
    });
    let mut cycle = || {
        for expected in ["run", "alt"] {
            click(&mut ui, BUTTON);
            if expected == "alt" {
                let position = ui.debug_bounds(RUN).unwrap().center();
                let modifiers = Modifiers {
                    alt: true,
                    ..Default::default()
                };
                ui.simulate_event(MouseMoveEvent {
                    position,
                    modifiers,
                    ..Default::default()
                });
                ui.simulate_event(MouseDownEvent {
                    position,
                    modifiers,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                });
                ui.simulate_event(MouseUpEvent {
                    position,
                    modifiers,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                });
                ui.simulate_event(MouseMoveEvent {
                    position,
                    ..Default::default()
                });
            } else {
                click(&mut ui, RUN);
            }
            wait(&mut ui, "application command foreground panel", |u| {
                u.read(|cx| {
                    views::overlay::active_key(cx)
                        .and_then(|key| views::semantic_state(key, cx))
                        .and_then(|tree| tree.node("marker").map(|n| n.text.clone()))
                        .is_some_and(|marker| {
                            assert_eq!(marker, expected);
                            true
                        })
                })
            });
            let (mount, tree) = ui.read(|cx| {
                let key = views::overlay::active_key(cx).unwrap();
                (
                    views::mount(key, cx),
                    std::sync::Arc::downgrade(&views::semantic_state(key, cx).unwrap()),
                )
            });
            click(&mut ui, "plugin-overlay-close");
            // The test dispatcher draws on demand. Advance the frame too so
            // one-shot geometry callbacks run as they would on the desktop.
            crate::shell::ui_test_support::advance_between_actions(&mut ui);
            wait(&mut ui, "released panel", |_| {
                mount.upgrade().is_none() && tree.upgrade().is_none()
            });
        }
    };
    for n in 1..=fixture::cycles() {
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| cycle());
        #[cfg(not(target_os = "macos"))]
        cycle();
        if n % 10 == 0 {
            eprintln!("application menu cycle {n}");
            #[cfg(target_os = "macos")]
            crate::runtime::plugin_test_memory::report();
        }
    }
    click(&mut ui, BUTTON);
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "revoked application menu", |u| {
        u.debug_bounds(BUTTON).is_none() && u.debug_bounds(RUN).is_none()
    });
    ui.update(|window, cx| dispatch(stale, false, window, cx));
    assert!(ui.read(|cx| cx.global::<ApplicationMenu>().rows.is_empty()));
    assert!(ui.debug_bounds("plugin-overlay-panel").is_none());
    app.quit();
}
