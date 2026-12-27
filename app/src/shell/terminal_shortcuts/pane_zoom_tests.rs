use gpui_kit::test::TestWindowExt;
use super::*;
use crate::shell::ui_test_support::{click, offline_window, wait};

#[::core::prelude::v1::test]
fn terminal_and_tool_share_zoom_shortcut_and_restore_the_original_dock() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    app.background_executor.allow_parking();
    let (ws, id) = ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            assert!(s.quick_switcher_pane_magnify(cx).is_none());
            s.side_panel_state.open_tool(SidePanelTool::History);
            let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
            let id = ws.read(cx).focused_session_id.clone();
            ws.update(cx, |v, cx| v.set_focused(id.clone(), cx));
            cx.notify();
            (ws, id)
        })
    });
    let zoom: &'static str = Box::leak(format!("terminal-pane-zoom-{id}").into_boxed_str());
    wait(&mut ui, "standalone pane with history tool", |ui| ui.debug_bounds(zoom).is_some());
    let original = ui.debug_bounds("terminal-workspace-row").unwrap();
    let stage = ui.debug_bounds("terminal-workspace").unwrap();
    assert!(original.size.width < stage.size.width);
    ui.update(|w, cx| {
        ws.read(cx).panes[&id].read(cx).focus_handle.clone().focus(w, cx);
    });
    ui.simulate_keystrokes("alt-m");
    wait(&mut ui, "zoom covers the dock", |ui| {
        ui.debug_bounds("pane-magnification-surface").is_some()
            && ui.debug_bounds("terminal-workspace-row") == Some(stage)
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.quick_switcher_pane_magnify(cx).unwrap().0);
            s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
        });
        w.render_frame(cx);
        shell.read(cx).quick_switcher_input.clone().update(cx, |input, cx| {
            input.set_value("zoom", w, cx);
        });
    });
    wait(&mut ui, "restore action in search results", |ui| ui.debug_bounds("qs-pane-magnify").is_some());
    click(&mut ui, "qs-pane-magnify");
    wait(&mut ui, "palette restored the dock", |ui| {
        ui.debug_bounds("pane-magnification-surface").is_none()
            && ui.debug_bounds("terminal-workspace-row") == Some(original)
    });
    click(&mut ui, zoom);
    wait(&mut ui, "zoom from the terminal toolbar", |ui| {
        ui.debug_bounds("terminal-workspace-row") == Some(stage)
    });
    ui.simulate_keystrokes("alt-m");
    wait(&mut ui, "restored", |ui| ui.debug_bounds("terminal-workspace-row") == Some(original));
    click(&mut ui, "sp-toolbar-magnify");
    assert!(ui.debug_bounds("sp-magnified-card").is_some());
    ui.simulate_keystrokes("alt-m");
    wait(&mut ui, "shortcut restores the tool", |ui| ui.debug_bounds("sp-magnified-card").is_none());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        assert_eq!(s.side_panel_state.focused_tool(), Some(SidePanelTool::History));
        s.on_split_action(true, cx);
        ws.update(cx, |v, cx| v.toggle_view_mode(cx));
        assert!(s.quick_switcher_pane_magnify(cx).is_none());
        s.workspace_controller.close_all(cx);
    }));
    app.quit();
}
