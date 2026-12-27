//! Exercise the original disconnected workbench through the host's hit testing.
//! Use a disposable profile, and never invoke imports or open a connection.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::traits::PluginHostService;
use std::sync::Arc;

const TOOLS: &str = "plugin-button-Workbench Tools";
const MENU: &str = "plugin-popover";
const ITEMS: [&str; 4] = [
    "plugin-button-Query History",
    "plugin-button-Snippets",
    "plugin-button-Import Connections",
    "plugin-button-Export Connections",
];

#[track_caller]
fn expect_menu(ui: &mut VisualTestContext, view: &str, open: bool) {
    wait_for(ui, |ui| {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
                panic!("{e}");
            }
        });
        // An outside press removes the host popup before the source
        // acknowledges dismissal. Wait for the trigger to agree as well.
        ui.debug_bounds(TOOLS).is_some()
            && ui.debug_bounds(MENU).is_some() == open
            && ui.update(|window, _| {
                use gpui_kit::test::TestQueryExt;
                window.find_by_label("Tools").expanded() == Some(open)
            })
    });
    ui.update(|window, _| {
        use gpui_kit::test::TestQueryExt;
        let items = window.find_all_by_role(gpui_kit::Role::MenuItem);
        assert_eq!(items.len(), if open { ITEMS.len() } else { 0 });
        assert_eq!(
            window.find_all_by_role(gpui_kit::Role::Menu).len(),
            usize::from(open)
        );
        if open {
            for item in ITEMS {
                let name = item.strip_prefix("plugin-button-").unwrap();
                assert!(items.iter().any(|row| row.label() == Some(name)), "{item}");
            }
        }
    });
    if !open {
        for item in ITEMS {
            assert!(ui.debug_bounds(item).is_none(), "stale {item}");
        }
        return;
    }

    // Electron's PluginViewPopover clamps to the plugin and window boundaries.
    let page = ui.debug_bounds("plugin-vault-page").unwrap();
    let anchor = ui.debug_bounds(TOOLS).unwrap();
    let panel = ui.debug_bounds(MENU).unwrap();
    let window = ui.update(|w, _| w.viewport_size());
    let right = (page.right() - px(4.)).min(window.width - px(8.));
    let expected_left = anchor
        .left()
        .min(right - px(220.))
        .max(page.left() + px(4.));
    assert!(
        page.contains(&anchor.center()),
        "{anchor:?} outside {page:?}"
    );
    assert_eq!(panel.size.width, px(220.));
    assert_eq!(panel.size.height, px(135.));
    assert!(panel.bottom() <= page.bottom());
    assert!(
        (panel.left() - expected_left).as_f32().abs() <= 1.,
        "{panel:?} vs {anchor:?}"
    );
    assert!(
        (panel.top() - anchor.bottom() - px(4.)).as_f32().abs() <= 1.,
        "{panel:?} vs {anchor:?}"
    );

    // The reference has 4px authored padding, one border pixel and
    // a 1px separator with 4px margins between rows two and three.
    for (item, offset) in ITEMS.into_iter().zip([5., 34., 72., 101.]) {
        let bounds = ui
            .debug_bounds(item)
            .unwrap_or_else(|| panic!("missing {item}"));
        assert_eq!(bounds.left(), panel.left() + px(5.), "{item}");
        assert_eq!(bounds.top(), panel.top() + px(offset), "{item}");
        assert_eq!(bounds.size.width, px(210.), "{item}");
        assert_eq!(bounds.size.height, px(29.), "{item}");
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_database_tools_dismiss_resize_and_release() {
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
        .join("database.ncpkg");
    let entry = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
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
    expect_menu(&mut ui, &view, false);
    let mount = ui.read(|cx| views::mount(&view, cx));

    for width in [1100., 760.] {
        ui.simulate_resize(gpui_kit::size(px(width), px(760.)));
        expect_menu(&mut ui, &view, false);
        for action in ["toggle", "outside", "escape"] {
            click(&mut ui, TOOLS);
            expect_menu(&mut ui, &view, true);
            let tree = ui.read(|cx| Arc::downgrade(&views::semantic_state(&view, cx).unwrap()));
            let trigger = ui.update(|w, cx| w.focused(cx).expect("tools focus").downgrade());
            match action {
                "toggle" => {
                    // The anchor owns its click. Dismissing on pointer-down
                    // would let the original onClick immediately reopen it.
                    let at = ui.debug_bounds(TOOLS).unwrap().center();
                    ui.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
                    expect_menu(&mut ui, &view, true);
                    ui.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
                }
                "outside" => {
                    let page = ui.debug_bounds("plugin-vault-page").unwrap();
                    let at = point(page.center().x, page.top() + px(16.));
                    assert!(!ui.debug_bounds(TOOLS).unwrap().contains(&at));
                    assert!(!ui.debug_bounds(MENU).unwrap().contains(&at));
                    ui.simulate_mouse_move(at, None, Modifiers::default());
                    ui.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
                    expect_menu(&mut ui, &view, false);
                    ui.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
                }
                _ => {
                    // Escape from inside the menu must return to the original button.
                    ui.simulate_keystrokes("tab");
                    let item = ui.update(|w, cx| w.focused(cx).expect("item focus").downgrade());
                    assert_ne!(item, trigger);
                    ui.simulate_keystrokes("escape");
                    wait_for(&mut ui, |_| item.upgrade().is_none());
                    ui.update(|w, _| assert!(trigger.upgrade().unwrap().is_focused(w)));
                }
            }
            expect_menu(&mut ui, &view, false);
            wait_for(&mut ui, |_| tree.upgrade().is_none());
        }
        check_history(&mut ui, &view);
    }

    // Keep the popup open across a live resize and disable the plugin with
    // its popup still mounted. No anchor, popup subtree or worker may remain.
    click(&mut ui, TOOLS);
    expect_menu(&mut ui, &view, true);
    let narrow = ui.debug_bounds(MENU).unwrap();
    ui.simulate_resize(gpui_kit::size(px(1100.), px(760.)));
    wait_for(&mut ui, |ui| {
        ui.debug_bounds(MENU)
            .is_some_and(|b| b.left() > narrow.left())
    });
    expect_menu(&mut ui, &view, true);
    let tree = ui.read(|cx| Arc::downgrade(&views::semantic_state(&view, cx).unwrap()));
    let trigger = ui.update(|w, cx| w.focused(cx).expect("tools focus").downgrade());
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        mount.upgrade().is_none()
            && tree.upgrade().is_none()
            && trigger.upgrade().is_none()
            && ui.debug_bounds(MENU).is_none()
            && ui.debug_bounds(TOOLS).is_none()
    });
    app.quit();
}

fn check_history(ui: &mut VisualTestContext, view: &str) {
    const CLOSE: &str = "plugin-button-Close";
    const HISTORY: &str = "plugin-button-History (0)";
    for _ in 0..3 {
        click(ui, TOOLS);
        expect_menu(ui, view, true);
        let menu = ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
        let trigger = ui.update(|w, cx| w.focused(cx).expect("tools focus").downgrade());
        let at = ui.debug_bounds(ITEMS[0]).unwrap().center();
        ui.simulate_mouse_move(at, None, Modifiers::default());
        ui.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        let item = ui.update(|w, cx| w.focused(cx).expect("menu item focus").downgrade());
        assert_ne!(item, trigger);
        ui.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        expect_menu(ui, view, false);
        wait_for(ui, |ui| {
            menu.upgrade().is_none()
                && item.upgrade().is_none()
                && ui.debug_bounds(CLOSE).is_some()
                && ui.debug_bounds(HISTORY).is_some()
        });
        let drawer = ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
        let focus = ui.update(|w, cx| w.focused(cx).expect("history focus").downgrade());
        assert_ne!(focus, trigger);
        click(ui, CLOSE);
        wait_for(ui, |ui| {
            drawer.upgrade().is_none()
                && focus.upgrade().is_none()
                && ui.debug_bounds(CLOSE).is_none()
                && ui.debug_bounds(HISTORY).is_none()
        });
        expect_menu(ui, view, false);
        ui.update(|w, _| {
            assert!(
                trigger.upgrade().unwrap().is_focused(w),
                "closing the history drawer must restore Tools when its item was unmounted"
            )
        });
    }
}
