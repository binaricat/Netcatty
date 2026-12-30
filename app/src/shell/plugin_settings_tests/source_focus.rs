//! Switch away from a live source package while its own React controls are
//! hovered or pressed. Verify that the parked worker receives the cleanup.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;

mod palette;
mod notice;
mod select;

const HANDLE: &str = "plugin-pointer-col-resize";

fn indicator(view: &SemanticView, id: &str) -> Option<f64> {
    let node = view.node(id)?;
    if node.props["layout"]["cursor"] == "col-resize"
        && node.events.iter().any(|s| s == "mouseenter")
    {
        return view.node(node.children.first()?)?.props["layout"]["width"].as_f64();
    }
    node.children
        .iter()
        .find_map(|child| indicator(view, child))
}

#[track_caller]
fn wait_indicator(ui: &mut VisualTestContext, view: &str, expected: f64) {
    wait_for(ui, |ui| {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
                panic!("{e}")
            }
            views::semantic_state(view, cx).is_some_and(|v| {
                v.roots().iter().find_map(|id| indicator(&v, id)) == Some(expected)
            })
        })
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_page_resets_hover_and_capture_before_reopening() {
    exercise("database", Check::Hover(0.));
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"]
fn original_monitor_hover_uses_expanded_hit_area() {
    // Both the hover and pointer press are outside the 1px visual separator.
    exercise("monitor", Check::Hover(2.));
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_connection_drawer_restores_trigger() {
    exercise(
        "database",
        Check::Dialog("plugin-button-New Connection", "plugin-button-Close", false),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"]
fn original_panel_modal_restores_trigger() {
    exercise(
        "monitor",
        Check::Dialog("plugin-button-New Panel", "plugin-button-Cancel", true),
    );
}

enum Check {
    Palette(fn(&mut VisualTestContext, &str, &Entity<NetcattyShell>)),
    Hover(f32),
    Dialog(&'static str, &'static str, bool),
}

fn exercise(name: &str, check: Check) {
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
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let page = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        cx.global::<VaultNavSidebarPrefs>().plugin_pages[0].clone()
    });
    let select = |ui: &mut VisualTestContext, show: bool| {
        ui.update(|_, cx| {
            cx.global_mut::<VaultNavSidebarPrefs>()
                .selected_plugin_nav_id = show.then(|| page.nav_id.clone());
            cx.refresh_windows();
        });
        wait_for(ui, |ui| ui.debug_bounds(HANDLE).is_some() == show);
    };
    let view = &page.plugin_view_id;
    if matches!(&check, Check::Palette(_)) {
        // Use the same focus path as a user entering from the Vault sidebar.
        wait_for(&mut ui, |ui| ui.debug_bounds(palette::NAV).is_some());
        click(&mut ui, palette::NAV);
        wait_for(&mut ui, |ui| ui.debug_bounds(HANDLE).is_some());
    } else {
        select(&mut ui, true);
    }
    wait_indicator(&mut ui, view, 1.);
    let mount = ui.read(|cx| views::mount(view, cx));
    if name == "monitor" {
        for key in ["mod+k", "mod+s"] {
            assert!(!ui.update(|w, cx| views::send_workbench_shortcut(key, true, w, cx)));
        }
    }
    match check {
        Check::Palette(run) => run(&mut ui, view, &shell),
        Check::Dialog(open, close, modal) => {
            let mut peer = crate::shell::plugin_placement_tests::open_vault_peer(
                &app, &shell, root.path(),
            );
            assert!(peer.debug_bounds("vault-nav-hosts").is_some());
            assert!(peer.debug_bounds(HANDLE).is_none());
            assert!(peer.debug_bounds(open).is_none());
            for key in ["mod+k", "mod+s"] {
                assert!(!peer.update(|w, cx| views::send_workbench_shortcut(key, true, w, cx)));
            }
            click(&mut peer, "vault-nav-hosts");
            peer.run_until_parked();
            peer.update(|w, _| w.remove_window());
            ui.update(|w, _| w.activate_window());
            ui.run_until_parked();
            assert!(ui.read(|cx| mount.ptr_eq(&views::mount(view, cx))));
            check_dialog(&mut ui, open, close, modal);
            if name == "database" {
                check_command_palette(&mut ui, view);
            }
        }
        Check::Hover(offset) => {
            let away = point(px(100.), px(105.));
            let m = Modifiers::default();
            for (i, pressed) in [false, true, false, true].into_iter().enumerate() {
                let handle = ui.debug_bounds(HANDLE).unwrap();
                let pos = handle.center() + point(px(offset), px(0.));
                if offset != 0. {
                    assert!(!handle.contains(&pos));
                }
                ui.simulate_mouse_move(pos, None, m);
                wait_indicator(&mut ui, view, 2.);
                if i == 0 {
                    ui.deactivate_window();
                    wait_indicator(&mut ui, view, 1.);
                    ui.update(|w, _| w.activate_window());
                    ui.run_until_parked();
                    // GPUI re-reads the platform pointer on activation. The test window
                    // returns (0,0), so the stale highlight must stay gone until re-entry.
                    let handle = ui.debug_bounds(HANDLE).unwrap();
                    ui.update(|w, _| assert!(!handle.contains(&w.mouse_position())));
                    wait_indicator(&mut ui, view, 1.);
                    ui.simulate_mouse_move(pos, None, m);
                    wait_indicator(&mut ui, view, 2.);
                }
                if pressed {
                    ui.simulate_mouse_down(pos, MouseButton::Left, m);
                    ui.update(|w, _| assert!(w.captured_hitbox().is_some()));
                }
                select(&mut ui, false);
                // Capture belongs to the window and must be released immediately.
                // A parked worker applies leave/cancel but only publishes its
                // updated tree on resume. The last delivered frame stays frozen.
                wait_indicator(&mut ui, view, 2.);
                ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
                ui.simulate_mouse_move(away, None, m);
                if pressed {
                    ui.simulate_mouse_up(away, MouseButton::Left, m);
                }
                select(&mut ui, true);
                wait_indicator(&mut ui, view, 1.);
                assert!(ui.read(|cx| mount.ptr_eq(&views::mount(view, cx))));
            }
        }
    }
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| mount.upgrade().is_none());
    app.quit();
}

fn activate(ui: &mut VisualTestContext) {
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    ui.run_until_parked();
}

fn check_dialog(ui: &mut VisualTestContext, open: &'static str, close: &'static str, modal: bool) {
    wait_for(ui, |ui| ui.debug_bounds(open).is_some());
    let pos = ui.debug_bounds(open).unwrap().center();
    ui.simulate_mouse_move(pos, None, Modifiers::default());
    ui.simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
    let trigger = ui.update(|w, cx| {
        w.focused(cx)
            .expect("pointer must focus trigger")
            .downgrade()
    });
    ui.simulate_mouse_up(pos, MouseButton::Left, Modifiers::default());

    for round in 0..3 {
        if round > 0 {
            // Re-open entirely via the keyboard without re-focusing the button.
            activate(ui);
        }
        wait_for(ui, |ui| ui.debug_bounds(close).is_some());
        let first = ui.update(|w, cx| w.focused(cx).expect("dialog has focus").downgrade());
        assert_ne!(first, trigger, "focus remained on trigger for {open}");
        if round == 1 {
            if modal {
                // Name, Description, Cancel. Save is disabled for an empty name.
                ui.simulate_keystrokes("tab tab tab");
                ui.update(|w, _| assert!(first.upgrade().unwrap().is_focused(w)));
                ui.simulate_keystrokes("shift-tab");
            }
            // The connection drawer has Close as its first focusable control.
            activate(ui);
        } else {
            click(ui, close);
        }
        wait_for(ui, |ui| ui.debug_bounds(close).is_none());
        wait_for(ui, |_| first.upgrade().is_none());
        ui.update(|w, _| {
            assert!(
                trigger.upgrade().unwrap().is_focused(w),
                "trigger lost after closing {open} on round {round}"
            )
        });
    }
}

// The original commands can replace the palette with a different dialog in
// one render. Closing it must go back to the toolbar, not the removed input.
fn check_command_palette(ui: &mut VisualTestContext, view: &str) {
    use gpui_kit::{component::input::InputState, Focusable};
    use std::{cell::RefCell, rc::Rc};
    const TRIGGER: &str = "plugin-button-Command Palette (Cmd/Ctrl+K)";
    const CLOSE: &str = "plugin-button-Close";
    let query = |ui: &mut VisualTestContext| palette::query(ui, view);

    let inputs = Rc::new(RefCell::new(Vec::new()));
    let _watch = ui.update(|_, cx| {
        let inputs = inputs.clone();
        cx.observe_new::<InputState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
    });
    let pos = ui.debug_bounds(TRIGGER).expect("palette trigger").center();
    ui.simulate_mouse_move(pos, None, Modifiers::default());
    ui.simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
    let trigger = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
    ui.simulate_mouse_up(pos, MouseButton::Left, Modifiers::default());
    for action in ["backdrop", "replace", "escape"] {
        eprintln!("checking palette {action}");
        if action != "backdrop" {
            activate(ui);
        }
        wait_for(ui, |ui| query(ui).is_some());
        let input = ui.update(|w, cx| {
            inputs
                .borrow()
                .iter()
                .rev()
                .filter_map(|i| i.upgrade())
                .find(|e| Focusable::focus_handle(e.read(cx), cx).is_focused(w))
                .expect("palette search autofocus")
        });
        if action == "backdrop" {
            let page = ui.debug_bounds("plugin-vault-page").unwrap();
            ui.simulate_click(
                point(page.left() + px(16.), page.bottom() - px(16.)),
                Modifiers::default(),
            );
        } else if action == "escape" {
            ui.simulate_keystrokes("escape");
        } else {
            // Click inside the palette first. The backdrop handler must
            // recognize this is a descendant rather than dismissing it.
            let bounds = ui.read(|cx| input.read(cx).input_bounds());
            ui.simulate_click(bounds.center(), Modifiers::default());
            ui.update(|w, cx| assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w)));
            // Only the New Connection action matches. No connection is saved.
            ui.update(|w, cx| {
                input.update(cx, |s, cx| {
                    use gpui_kit::EntityInputHandler;
                    s.replace_text_in_range(None, "New Connection", w, cx);
                })
            });
            wait_for(ui, |ui| query(ui).as_deref() == Some("New Connection"));
            activate(ui);
            wait_for(ui, |ui| {
                query(ui).is_none() && ui.debug_bounds(CLOSE).is_some()
            });
            click(ui, CLOSE);
        }
        let field = input.downgrade();
        drop(input);
        wait_for(ui, |ui| {
            query(ui).is_none() && ui.debug_bounds(CLOSE).is_none() && field.upgrade().is_none()
        });
        ui.update(|w, cx| {
            assert_eq!(
                w.focused(cx).map(|f| f.downgrade()),
                Some(trigger.clone()),
                "palette lost focus after {action}"
            )
        });
    }
}
