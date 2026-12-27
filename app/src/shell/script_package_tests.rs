use super::ui_test_support::{click, offline_window};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn script_package_dialog_keeps_invalid_names_and_recenters_on_resize() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "fixture".into(),
                title: "Fixture".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("fixture".into());
            s.side_panel_state.open_tool(SidePanelTool::Scripts);
            cx.notify();
        });
        window.render_frame(cx);
    });
    let frame = |ui: &mut VisualTestContext| {
        ui.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
    };
    let save = "sp-scripts-creator-save";
    for (name, error) in [
        ("  ", Some("snippets.renameDialog.error.empty")),
        ("Ops//Build", Some("snippets.renameDialog.error.invalidChars")),
        (" Ops/Build/ ", None),
        ("ops/build", Some("snippets.renameDialog.error.duplicate")),
    ] {
        click(&mut ui, "sp-scripts-btn-new-pkg");
        frame(&mut ui);
        ui.simulate_input(name);
        frame(&mut ui);
        ui.update(|window, cx| {
            let owner = window.window_handle().window_id();
            assert_eq!(UiInputRegistry::value(owner, "sp.scripts.new_name", cx), name);
            assert!(shell.read(cx).side_panel_state.scripts.package_error.is_none());
        });
        let before = ui.debug_bounds(save).unwrap();
        click(&mut ui, save);
        frame(&mut ui);
        ui.update(|window, cx| {
            let scripts = &shell.read(cx).side_panel_state.scripts;
            assert_eq!(scripts.package_error, error, "{name}");
            assert_eq!(scripts.new_item_mode.is_some(), error.is_some());
            let owner = window.window_handle().window_id();
            assert_eq!(UiInputRegistry::value(owner, "sp.scripts.new_name", cx),
                if error.is_some() { name } else { "" });
        });
        if error.is_some() {
            let after = ui.debug_bounds(save).unwrap();
            assert_eq!(after.right(), before.right());
            if name == "Ops//Build" {
                let viewport = ui.update(|w, _| w.viewport_size());
                ui.simulate_resize(size(viewport.width, viewport.height - px(160.)));
                frame(&mut ui);
                let moved = ui.debug_bounds(save).unwrap();
                assert_eq!(moved.top(), after.top() - px(80.));
                assert_eq!(moved.right(), after.right());
            }
            click(&mut ui, "sp-scripts-creator-cancel");
            frame(&mut ui);
        }
        assert!(ui.debug_bounds(save).is_none());
    }
    ui.update(|_, cx| {
        let scripts = &shell.read(cx).side_panel_state.scripts;
        assert_eq!(scripts.packages, ["Ops/Build"]);
        assert!(scripts.expanded_packages.contains("Ops/Build"));
    });
}
