//! Exercise a native hit on the unmodified source builds, through the full Vault.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::traits::PluginHostService;

const HANDLE: &str = "plugin-pointer-col-resize";

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES"]
fn original_database_drag() {
    exercise("database");
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES"]
fn original_monitor_drag() {
    exercise("monitor");
}

fn exercise(name: &str) {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let package = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap())
        .join(format!("{name}.ncpkg"));
    let entry = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
    ui.simulate_resize(gpui_kit::size(px(1250.), px(800.)));
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let view = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs.plugin_pages[0].clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    wait_for(&mut ui, |ui| {
        if let HostDrawnPageStatus::Error(e) = ui.read(|cx| views::render_state(&view, cx)) {
            panic!("{e}");
        }
        ui.debug_bounds(HANDLE)
            .is_some_and(|b| b.size.height > px(100.))
    });
    let viewport = ui.debug_bounds("plugin-vault-page").unwrap();
    let handle = ui.debug_bounds(HANDLE).unwrap();
    assert!(viewport.contains(&handle.center()));
    assert!(viewport.size.width < px(1250.) && viewport.size.width > px(500.));
    assert!(handle.size.width > px(0.) && handle.size.width <= px(5.));
    let offset = if handle.size.width == px(1.) {
        px(2.)
    } else {
        px(0.)
    };
    eprintln!("{name}: viewport {viewport:?}, handle {handle:?}");
    let m = Modifiers::default();
    for step in [40., -40., 40., -40.] {
        let center = ui.debug_bounds(HANDLE).unwrap().center();
        let start = point(center.x + offset, center.y);
        let end = point(start.x + px(step), start.y);
        let expected = center.x + px(step);
        ui.simulate_mouse_down(start, MouseButton::Left, m);
        ui.update(|w, _| assert!(w.captured_hitbox().is_some()));
        ui.simulate_mouse_move(end, MouseButton::Left, m);
        wait_for(&mut ui, |ui| {
            ui.debug_bounds(HANDLE)
                .is_some_and(|b| (b.center().x - expected).abs() < px(1.))
        });
        ui.simulate_mouse_up(end, MouseButton::Left, m);
        ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        ui.simulate_mouse_move(start, MouseButton::Left, m);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!((ui.debug_bounds(HANDLE).unwrap().center().x - expected).abs() < px(1.));
    }
    // Double-click should collapse and restore the SDK-composed sidebar.
    for collapse in [true, false] {
        let pos = ui.debug_bounds(HANDLE).unwrap().center();
        ui.simulate_event(MouseDownEvent {
            position: pos,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position: pos,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        let seen = std::cell::Cell::new(None);
        wait_for(&mut ui, |ui| {
            if let HostDrawnPageStatus::Error(e) = ui.read(|cx| views::render_state(&view, cx)) {
                panic!("{e}");
            }
            let ack = ui.read(|cx| views::semantic_state(&view, cx).map(|v| v.acknowledged()));
            if seen.replace(ack) != ack {
                eprintln!(
                    "{name} collapse={collapse}, ack={ack:?}, handle={:?}",
                    ui.debug_bounds(HANDLE)
                );
            }
            ui.debug_bounds(HANDLE).is_some_and(|b| {
                if collapse {
                    b.origin.x - handle.origin.x < px(-100.)
                } else {
                    (b.origin.x - handle.origin.x).abs() < px(1.)
                }
            })
        });
        if collapse {
            let nav = ui.debug_bounds("vault-sidebar-resize-handle").unwrap();
            let page = ui.debug_bounds("plugin-vault-page").unwrap();
            assert!(
                nav.right() <= page.left(),
                "Vault handle {nav:?} overlaps plugin page {page:?}"
            );
        }
    }
    let focus = limits_and_focus(&mut ui, name);
    let (mount, tree) = ui.read(|cx| {
        (
            views::mount(&view, cx),
            std::sync::Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
        )
    });
    let pos = ui.debug_bounds(HANDLE).unwrap().center();
    ui.simulate_mouse_down(pos, MouseButton::Left, m);
    ui.update(|w, _| assert!(w.captured_hitbox().is_some()));
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        mount.upgrade().is_none()
            && focus.upgrade().is_none()
            && tree.upgrade().is_none()
            && ui.update(|w, _| w.captured_hitbox().is_none())
    });
    ui.simulate_mouse_up(pos, MouseButton::Left, m);
    app.quit();
}

// The Electron primitive measures the first pane from the split's leading
// edge, reserves 64px for the other pane and rounds only after comparing
// the raw drag distance to half the minimum.
fn limits_and_focus(ui: &mut VisualTestContext, name: &str) -> gpui_kit::WeakFocusHandle {
    let (initial, min, max, sidebar, main) = match name {
        "monitor" => (
            224.,
            180.,
            340.,
            "plugin-button-New Panel",
            "plugin-button-Table",
        ),
        _ => (
            268.,
            200.,
            460.,
            "plugin-button-Import / Export Connections",
            "plugin-button-Workbench Tools",
        ),
    };
    let width = |ui: &mut VisualTestContext| {
        let page = ui.debug_bounds("plugin-vault-page").unwrap();
        ui.debug_bounds(HANDLE).unwrap().left() - page.left()
    };
    assert_eq!(width(ui), px(initial));
    let modifiers = Modifiers::default();
    let drag = |ui: &mut VisualTestContext, distance: f32, expected: f32| {
        let start = ui.debug_bounds(HANDLE).unwrap().center();
        let end = start + point(px(distance), px(0.));
        ui.simulate_mouse_move(start, None, modifiers);
        ui.simulate_mouse_down(start, MouseButton::Left, modifiers);
        ui.update(|w, _| assert!(w.captured_hitbox().is_some()));
        ui.simulate_mouse_move(end, MouseButton::Left, modifiers);
        ui.simulate_mouse_up(end, MouseButton::Left, modifiers);
        ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        wait_for(ui, |ui| width(ui) == px(expected));
    };

    drag(ui, 1500., max);
    drag(ui, min * 0.5 - max, min);
    drag(ui, 100., min + 100.);
    // Press a left-side control, then release away without activating it.
    // Hiding this pane must drop its focus and skip it in the tab order.
    let focus = |ui: &mut VisualTestContext, button: &'static str| {
        let at = ui.debug_bounds(button).unwrap().center();
        ui.simulate_mouse_move(at, None, modifiers);
        ui.simulate_mouse_down(at, MouseButton::Left, modifiers);
        let weak = ui.update(|w, cx| w.focused(cx).expect("button focus").downgrade());
        let away = ui.debug_bounds(HANDLE).unwrap().center();
        ui.simulate_mouse_up(away, MouseButton::Left, modifiers);
        weak
    };
    let left = focus(ui, sidebar);
    ui.update(|w, _| assert!(left.upgrade().unwrap().is_focused(w)));
    drag(ui, min * 0.5 - 1. - (min + 100.), 0.);
    ui.update(|w, _| {
        assert!(
            !left.upgrade().is_some_and(|f| f.is_focused(w)),
            "collapsed sidebar retained keyboard focus"
        )
    });
    wait_for(ui, |_| left.upgrade().is_none());
    let right = focus(ui, main);
    let mut wrapped = false;
    for _ in 0..64 {
        ui.simulate_keystrokes("tab");
        let current = ui.update(|w, cx| w.focused(cx).expect("visible panel focus").downgrade());
        assert_ne!(current, left, "Tab moved to collapsed sidebar");
        if current == right {
            wrapped = true;
            break;
        }
    }
    assert!(wrapped, "Tab did not return to the first visible control");
    // Dragging from zero starts at the minimum, not the previous size.
    drag(ui, 20., min + 20.);
    ui.update(|w, _| {
        assert!(
            right.upgrade().unwrap().is_focused(w),
            "dragging open stole focus"
        )
    });
    let start = ui.debug_bounds(HANDLE).unwrap().center();
    ui.simulate_mouse_down(start, MouseButton::Left, modifiers);
    ui.simulate_mouse_move(start + point(px(10.), px(0.)), MouseButton::Left, modifiers);
    wait_for(ui, |ui| width(ui) == px(min + 30.));
    ui.simulate_keystrokes("escape");
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
    ui.simulate_mouse_move(start, MouseButton::Left, modifiers);
    ui.simulate_mouse_up(start, MouseButton::Left, modifiers);
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(width(ui), px(min + 30.));
    assert!(ui.update(|w, _| right.upgrade().unwrap().is_focused(w)));
    // Deliberately choose a viewport where the container, not maxSize,
    // limits the result. The Vault navigation must not count as usable space.
    ui.simulate_resize(gpui_kit::size(px(580.), px(800.)));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let limit = ui
        .debug_bounds("plugin-vault-page")
        .unwrap()
        .size
        .width
        .as_f32()
        - 64.;
    assert!(
        min + 30. < limit && limit < max,
        "unexpected narrow viewport {limit}"
    );
    drag(ui, 1000., limit);
    ui.simulate_resize(gpui_kit::size(px(1250.), px(800.)));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    drag(ui, initial - limit, initial);
    ui.update(|w, _| assert!(right.upgrade().unwrap().is_focused(w)));
    right
}
