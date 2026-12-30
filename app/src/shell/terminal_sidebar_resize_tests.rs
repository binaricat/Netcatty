use super::terminal_emulation_tests::wait;
use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

const EDGE: &str = "shell-side-panel-resize-right";
const PANEL: &str = "terminal-side-panel-root";
const TREE: &str = "terminal-host-tree-sidebar";

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn width(ui: &mut VisualTestContext, id: &'static str) -> f32 {
    ui.debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .size
        .width
        .as_f32()
}

fn open_tools(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.dock = crate::chrome::side_panel::state::SidePanelDock::Right;
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
        })
    });
    wait(ui, "local terminal toolbar", |ui| {
        ui.debug_bounds("terminal-toolbar-Sftp").is_some()
    });
    click(ui, "terminal-toolbar-Sftp");
    wait(ui, "tool panel opens", |ui| {
        ui.debug_bounds(PANEL).is_some()
    });
}

fn drag_edge(
    ui: &mut VisualTestContext,
    id: &'static str,
    offset: f32,
    dx: f32,
    check: impl FnOnce(&mut VisualTestContext),
) {
    let area = ui.debug_bounds(id).unwrap();
    let start = point(area.left() + px(offset), area.center().y);
    let end = start + point(px(dx), px(0.));
    ui.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    for position in [start + point(px(dx * 0.5), px(0.)), end] {
        ui.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        frame(ui);
    }
    check(ui);
    ui.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    frame(ui);
    assert!(ui.update(|w, cx| ResizeLayoutGlobal::snapshot(w.window_handle().window_id(), cx).active_drag.is_none()));
}

#[::core::prelude::v1::test]
fn terminal_sidebar_drag_resizes_live_solo_and_split_and_restores_both_edges() {
    use crate::chrome::side_panel::state::SIDE_PANEL_WIDTH_KEY;
    let profile = tempfile::tempdir().unwrap();
    let disk = |key| {
        SettingsRuntime::open_in_dir(profile.path().into())
            .unwrap()
            .local_ui::<f32>(key)
    };
    let (_app, shell, mut ui) = window(profile.path());
    open_tools(&mut ui, &shell);
    assert_eq!(width(&mut ui, PANEL), 420.);
    let panel = ui.debug_bounds(PANEL).unwrap();
    let edge = ui.debug_bounds(EDGE).unwrap();
    assert_eq!(
        (edge.left(), edge.size.width),
        (panel.left() - px(3.), px(8.))
    );
    ui.update(|w, cx| {
        w.render_frame(cx);
        let scale = w.scale_factor();
        let x = panel.left().as_f32();
        let height = panel.size.height.as_f32();
        // GPUI paints a straight border by clipping a full-size colored quad to a strip.
        let mut strips = Vec::new();
        for q in w.painted_quads() {
            let visible = q.bounds.intersect(&q.content_mask.bounds);
            let left = visible.origin.x.0 / scale;
            let width = visible.size.width.0 / scale;
            if (left - x).abs() < 8.
                && (visible.size.height.0 / scale - height).abs() < 0.1
                && width > 0.
                && width <= 2.
            {
                strips.push((left, width));
            }
        }
        assert_eq!(strips, vec![(x, 1.)], "exactly one full-height divider");
    });
    drag_edge(&mut ui, EDGE, 1., -70., |ui| {
        assert_eq!(width(ui, PANEL), 490.);
        assert_eq!(
            disk(SIDE_PANEL_WIDTH_KEY),
            None,
            "drag preview must not write preferences"
        );
    });
    assert_eq!(disk(SIDE_PANEL_WIDTH_KEY), Some(490.));
    click(&mut ui, "top-tabs-host-tree-toggle");
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(250));
    frame(&mut ui);
    wait(&mut ui, "host tree expanded", |ui| {
        ui.debug_bounds(TREE).is_some()
    });
    drag_edge(&mut ui, "terminal-host-tree-resize-gutter", 3., 64., |ui| {
        assert_eq!(width(ui, TREE), 284.);
        assert_eq!(width(ui, PANEL), 490.);
    });
    assert_eq!(disk(host_tree::HOST_TREE_WIDTH_KEY), Some(284.));
    ui.update(|_, cx| super::bind_global_keybindings(cx));
    click(&mut ui, "terminal-file-drop-target");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-d"
    } else {
        "ctrl-shift-d"
    });
    wait(&mut ui, "split terminal", |ui| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.workspace_controller.pane_count(&s.active_tab_id, cx) == 2
        })
    });
    if ui.debug_bounds(PANEL).is_none() {
        click(&mut ui, "terminal-toolbar-Sftp");
    }
    // 1100px window minus 284px tree and at least 320px for the terminal.
    drag_edge(&mut ui, EDGE, 7., -280., |ui| {
        assert_eq!(width(ui, PANEL), 496.)
    });
    drag_edge(&mut ui, EDGE, 1., 330., |ui| {
        assert_eq!(width(ui, PANEL), 280.)
    });
    assert_eq!(disk(SIDE_PANEL_WIDTH_KEY), Some(280.));
    let (_app, next, mut reopened) = window(profile.path());
    open_tools(&mut reopened, &next);
    assert_eq!(width(&mut reopened, PANEL), 280.);
    assert_eq!(width(&mut reopened, TREE), 284.);
}

#[::core::prelude::v1::test]
fn left_panel_toolbar_joins_the_host_tree_before_and_after_resize() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    open_tools(&mut ui, &shell);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.dock = crate::chrome::side_panel::state::SidePanelDock::Left;
            cx.notify();
        })
    });
    click(&mut ui, "top-tabs-host-tree-toggle");
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(250));
    frame(&mut ui);

    let check_join = |ui: &mut VisualTestContext| {
        let tree = ui.debug_bounds(TREE).unwrap();
        let tools = ui.debug_bounds("terminal-side-panel-toolbar").unwrap();
        assert_eq!(tree.right(), tools.left());
        assert_eq!(
            tree.top() + px(crate::model::HOST_TREE_TOOLBAR_HEIGHT),
            tools.bottom()
        );
        ui.update(|w, cx| {
            w.render_frame(cx);
            let scale = w.scale_factor();
            let mut lines = Vec::new();
            for quad in w.painted_quads() {
                let visible = quad.bounds.intersect(&quad.content_mask.bounds);
                if visible.size.height.0 == scale
                    && visible.bottom().0 == tools.bottom().as_f32() * scale
                    && visible.size.width.0 > 100. * scale
                {
                    lines.push((visible.left().0 / scale, visible.right().0 / scale));
                }
            }
            let edge = tree.right().as_f32();
            assert!(
                lines
                    .iter()
                    .any(|&(x, end)| x == tree.left().as_f32() && end == edge),
                "host toolbar must reach the divider at {edge}, painted lines {lines:?}"
            );
            assert!(
                lines.iter().any(|&(x, _)| x == edge),
                "tools must start at {edge}, painted lines {lines:?}"
            );
        });
    };
    check_join(&mut ui);
    drag_edge(&mut ui, "terminal-host-tree-resize-gutter", 3., 44., |_| {});
    assert_eq!(width(&mut ui, TREE), 264.);
    check_join(&mut ui);
}

#[::core::prelude::v1::test]
fn sftp_action_row_customization_survives_resize_and_reopen() {
    use super::ui_test_support::menu;
    use crate::chrome::sftp::sidebar_toolbar::KEY;
    use crate::chrome::sftp::state::SftpSortField;
    let profile = tempfile::tempdir().unwrap();
    let start = || {
        let (app, shell, mut ui) = window(profile.path());
        open_tools(&mut ui, &shell);
        wait(&mut ui, "sidebar file actions", |ui| {
            ui.debug_bounds("sp-sftp-action-bar").is_some()
        });
        (app, shell, ui)
    };
    let (app, shell, mut ui) = start();
    let row = ui.debug_bounds("sp-sftp-action-bar").unwrap();
    let mut last = None;
    for id in [
        "sp-sftp-copy-path",
        "sp-sftp-view",
        "sp-sftp-density",
        "sp-sftp-filter",
        "sp-sftp-folder",
        "sp-sftp-file",
        "sp-sftp-hidden",
        "sp-sftp-refresh",
        "sp-sftp-more",
    ] {
        let button = ui.debug_bounds(id).unwrap();
        assert!(
            row.contains(&button.center()),
            "{id} must be in the file action row"
        );
        if let Some(right) = last {
            if id != "sp-sftp-more" {
                assert_eq!(button.left() - right, px(2.), "uniform gap before {id}");
            }
        }
        last = Some(button.right());
    }
    assert!(ui.debug_bounds("sp-sftp-sort-size").is_none());
    click(&mut ui, "sp-sftp-more");
    assert!(ui.debug_bounds("sp-sftp-sort-size").is_some());
    let more = ui.debug_bounds("sp-sftp-more").unwrap();
    let menu_bounds = ui.debug_bounds("sp-sftp-toolbar-menu").unwrap();
    assert!(menu_bounds.top() >= more.bottom() && menu_bounds.right() <= more.right() + px(1.),
        "menu {menu_bounds:?} overlaps button {more:?}");
    click(&mut ui, "sp-sftp-more");
    assert!(ui.debug_bounds("sp-sftp-sort-size").is_none(), "sp-sftp-more should close on second click");
    click(&mut ui, "sp-sftp-more");
    click(&mut ui, "sp-sftp-sort-size");
    ui.read(|cx| {
        assert_eq!(
            shell
                .read(cx)
                .sftp_state
                .sidebar
                .active_tab()
                .unwrap()
                .sort_field,
            SftpSortField::Size
        )
    });
    click(&mut ui, "sp-sftp-more");
    click(&mut ui, "sp-sftp-customize");
    click(&mut ui, "toolbar-custom-newFile");
    let hide = ui.debug_bounds("toolbar-newFile-hide").unwrap();
    let viewport = ui.update(|w, _| w.viewport_size());
    assert!(
        hide.right() <= viewport.width && hide.bottom() <= viewport.height,
        "{hide:?} outside {viewport:?}"
    );
    click(&mut ui, "toolbar-newFile-hide");
    assert!(ui.debug_bounds("sp-sftp-file").is_none());
    menu(&mut ui, "sp-sftp-action-bar");
    click(&mut ui, "toolbar-custom-upload");
    click(&mut ui, "toolbar-upload-collapse");
    assert!(ui.debug_bounds("sp-sftp-upload").is_none());
    menu(&mut ui, "sp-sftp-action-bar");
    click(&mut ui, "toolbar-custom-filter");
    click(&mut ui, "toolbar-filter-earlier");
    assert!(ui.debug_bounds("sp-sftp-toolbar-customize").is_none());
    let stored = SettingsRuntime::open_in_dir(profile.path().into())
        .unwrap()
        .local_ui::<serde_json::Value>(KEY)
        .unwrap();
    assert_eq!(stored["placement"]["newFile"], "hide");
    assert_eq!(stored["placement"]["upload"], "collapse");
    assert_eq!(stored["order"][6], "filter");
    drag_edge(&mut ui, EDGE, 2., 140., |_| {});
    assert_eq!(width(&mut ui, PANEL), 280.);
    click(&mut ui, "sp-sftp-more");
    assert!(ui.debug_bounds("sp-sftp-upload").is_some());
    assert!(ui.debug_bounds("sp-sftp-file").is_none());
    click(&mut ui, "sp-sftp-sort-name");
    app.quit();

    let (_next, _, mut ui) = start();
    assert!(ui.debug_bounds("sp-sftp-file").is_none());
    assert!(ui.debug_bounds("sp-sftp-upload").is_none());
    menu(&mut ui, "sp-sftp-action-bar");
    click(&mut ui, "toolbar-custom-reset");
    assert!(ui.debug_bounds("sp-sftp-bookmarks").is_some());
    click(&mut ui, "sp-sftp-more");
    assert!(ui.debug_bounds("sp-sftp-file").is_some());
    assert!(ui.debug_bounds("sp-sftp-upload").is_some());
}

fn offline_toolbar(root: &std::path::Path, tool: SidePanelTool)
    -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext)
{
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root);
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.tabs.push(WorkTabItem {
            id: "sample".into(),
            title: "Lab".into(),
            kind: WorkTabKind::Ssh,
            distro: None,
            host_id: None,
            address: None,
            status: SessionStatus::Connected,
        });
        s.set_active_tab_id("sample".into());
        s.side_panel_state.dock = crate::chrome::side_panel::state::SidePanelDock::Left;
        s.side_panel_state.panel_width = 420.;
        s.side_panel_state.open_tool(tool);
        cx.notify();
    }));
    frame(&mut ui);
    (app, shell, ui)
}

#[::core::prelude::v1::test]
fn panel_toolbar_keeps_seven_tools_and_actions_in_the_default_width() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_toolbar(root.path(), SidePanelTool::AiCatty);
    const BAR: &str = "terminal-side-panel-toolbar";
    const MORE: &str = "sp-toolbar-overflow";
    const AI: &str = "sp-toolbar-tool-ai";
    let bar = ui.debug_bounds(BAR).unwrap();
    for (id, expected) in [
        ("sp-toolbar-tool-sftp", 18.), ("sp-toolbar-tool-browser", 46.),
        ("sp-toolbar-tool-scripts", 75.), ("sp-toolbar-tool-history", 104.),
        ("sp-toolbar-tool-theme", 132.), ("sp-toolbar-tool-system", 161.),
        (AI, 190.), (MORE, 218.), ("sp-toolbar-magnify", 250.),
        ("sp-toolbar-split-horizontal", 279.), ("sp-toolbar-split-vertical", 308.),
        ("sp-toolbar-save-default", 337.), ("sp-toolbar-dock-select", 367.),
        ("sp-toolbar-close", 399.),
    ] {
        let x = (ui.debug_bounds(id).unwrap_or_else(||panic!("missing {id}")).center().x-bar.left()).as_f32();
        assert!((x-expected).abs() < 2., "{id} center {x}, expected {expected}");
    }
    click(&mut ui, MORE);
    assert!(ui.debug_bounds("sp-overflow-item-notes").is_some());
    click(&mut ui, MORE);
    for (width, count) in [(280.,2), (320.,4), (420.,7), (424.,8)] {
        ui.update(|_,cx|shell.update(cx,|s,cx|{s.side_panel_state.panel_width=width;cx.notify();}));
        frame(&mut ui);
        let tools=["sp-toolbar-tool-sftp","sp-toolbar-tool-browser","sp-toolbar-tool-scripts",
            "sp-toolbar-tool-history","sp-toolbar-tool-theme","sp-toolbar-tool-system","sp-toolbar-tool-notes",AI];
        let shown=tools.into_iter().filter(|id|ui.debug_bounds(*id).is_some()).count();
        assert_eq!(shown,count,"{width}px");
        assert!(ui.debug_bounds(AI).is_some());
        assert_eq!(ui.debug_bounds(MORE).is_some(), count<8);
        let close=ui.debug_bounds("sp-toolbar-close").unwrap();
        assert!(close.right()<=ui.debug_bounds(BAR).unwrap().right());
    }
}

#[::core::prelude::v1::test]
fn panel_toolbar_menu_uses_straight_rules_and_persists_drag_and_placement() {
    use super::ui_test_support::{drag, menu};
    use crate::chrome::side_panel::state::TAB_LAYOUT_KEY;
    let root = tempfile::tempdir().unwrap();
    let start = || offline_toolbar(root.path(), SidePanelTool::Sftp);
    const BAR: &str = "terminal-side-panel-toolbar";
    const SFTP: &str = "sp-toolbar-tool-sftp";
    const BROWSER: &str = "sp-toolbar-tool-browser";
    let (app, shell, mut ui) = start();
    drag(&mut ui, SFTP, BROWSER, None);
    frame(&mut ui);
    assert!(ui.debug_bounds(BROWSER).unwrap().left() < ui.debug_bounds(SFTP).unwrap().left());
    menu(&mut ui, BAR);
    let reset = ui.debug_bounds("toolbar-custom-reset").unwrap();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let scale = w.scale_factor();
        assert!(
            w.painted_quads().iter().any(|q| {
                let b = q.bounds.intersect(&q.content_mask.bounds);
                let gap = reset.top().as_f32() - b.bottom().0 / scale;
                (0.0..=9.).contains(&gap)
                    && b.size.height.0 == scale
                    && b.size.width.0 / scale >= reset.size.width.as_f32() - 1.
                    && q.corner_radii.top_left.0 == 0.
                    && q.corner_radii.top_right.0 == 0.
            }),
            "reset needs an independent straight separator"
        );
    });
    click(&mut ui, "toolbar-custom-browser");
    let hide = ui.debug_bounds("toolbar-browser-hide").unwrap();
    assert!(hide.right() <= ui.update(|w, _| w.viewport_size().width));
    click(&mut ui, "toolbar-browser-collapse");
    frame(&mut ui);
    assert!(ui.debug_bounds(BROWSER).is_none());
    assert!(ui.debug_bounds("sp-customize-popover").is_none());
    click(&mut ui, "sp-toolbar-overflow");
    assert!(ui.debug_bounds("sp-overflow-item-browser").is_some());
    click(&mut ui, "sp-toolbar-overflow");
    assert!(ui.debug_bounds("sp-overflow-item-browser").is_none());
    for id in ["sp-toolbar-split-horizontal", "sp-toolbar-split-vertical", "sp-toolbar-dock-select"] {
        click(&mut ui, id);
        assert!(ui.read(|cx| shell.read(cx).side_panel_state.toolbar_popover.is_some()), "{id}");
        click(&mut ui, id);
        assert!(ui.read(|cx| shell.read(cx).side_panel_state.toolbar_popover.is_none()), "{id}");
    }
    menu(&mut ui, BAR);
    click(&mut ui, "toolbar-custom-history");
    click(&mut ui, "toolbar-history-hide");
    menu(&mut ui, BAR);
    click(&mut ui, "toolbar-custom-scripts");
    click(&mut ui, "toolbar-scripts-earlier");
    assert!(ui.debug_bounds("sp-customize-popover").is_some());
    assert!(ui.debug_bounds("toolbar-scripts-later").is_some());
    let saved = SettingsRuntime::open_in_dir(root.path().into())
        .unwrap()
        .local_ui::<serde_json::Value>(TAB_LAYOUT_KEY)
        .unwrap();
    assert_eq!(saved["order"][0], "browser");
    assert_eq!(saved["order"][1], "scripts");
    assert_eq!(saved["placement"]["browser"], "collapse");
    assert_eq!(saved["placement"]["history"], "hide");
    app.quit();
    drop(shell);
    let (_app, shell, mut ui) = start();
    assert!(ui.debug_bounds(BROWSER).is_none());
    assert!(ui.debug_bounds("sp-toolbar-tool-history").is_none());
    assert!(
        ui.debug_bounds("sp-toolbar-tool-scripts").unwrap().left()
            < ui.debug_bounds(SFTP).unwrap().left()
    );
    menu(&mut ui, BAR);
    click(&mut ui, "toolbar-custom-ai");
    let last = ui.debug_bounds("toolbar-ai-earlier").unwrap();
    assert!(last.bottom() <= ui.update(|w, _| w.viewport_size().height));
    click(&mut ui, "toolbar-custom-reset");
    assert!(ui.debug_bounds(BROWSER).unwrap().left() > ui.debug_bounds(SFTP).unwrap().left());
    assert!(ui.debug_bounds("sp-toolbar-tool-history").is_some());
    menu(&mut ui, BAR);
    click(&mut ui, "toolbar-custom-sftp");
    click(&mut ui, "toolbar-sftp-hide");
    assert!(!ui.read(|cx| shell.read(cx).side_panel_state.open));
}

#[path = "system_tab_layout_tests.rs"]
mod system_tab_layout_tests;

#[::core::prelude::v1::test]
fn panel_split_menu_excludes_occupied_tools_and_tracks_nested_pane_size() {
    const V: &str = "sp-toolbar-split-vertical";
    const H: &str = "sp-toolbar-split-horizontal";
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_toolbar(root.path(), SidePanelTool::History);
    frame(&mut ui);
    click(&mut ui, V);
    assert!(ui.debug_bounds("sp-split-vertical-history").is_none());
    let notes = ui.debug_bounds("sp-split-vertical-notes").unwrap();
    assert_eq!(notes.size.height, px(28.));
    let browser = ui.debug_bounds("sp-split-vertical-browser").unwrap();
    let scripts = ui.debug_bounds("sp-split-vertical-scripts").unwrap();
    assert_eq!(browser.bottom(), scripts.top());
    click(&mut ui, "sp-split-vertical-notes");
    frame(&mut ui);
    ui.read(|cx| {
        let state = &shell.read(cx).side_panel_state;
        assert_eq!(state.active_pane_count(), 2);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::Notes));
        assert!(state.toolbar_popover.is_none());
    });

    // Two columns at minimum dock width are too narrow for another
    // vertical split. Splitting the same pane horizontally remains valid.
    for width in [280., 420.] {
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.side_panel_state.panel_width = width;
            cx.notify();
        }));
        frame(&mut ui);
        frame(&mut ui);
        click(&mut ui, V);
        if width == 280. {
            assert!(ui.read(|cx| shell.read(cx).side_panel_state.toolbar_popover.is_none()));
            click(&mut ui, H);
            assert!(ui.debug_bounds("sp-split-horizontal-history").is_none());
            assert!(ui.debug_bounds("sp-split-horizontal-notes").is_none());
            assert!(ui.debug_bounds("sp-split-horizontal-ai").is_some());
            click(&mut ui, H);
        } else {
            assert!(ui.debug_bounds("sp-split-vertical-ai").is_some());
            click(&mut ui, V);
        }
    }
}

#[::core::prelude::v1::test]
fn panel_split_menu_revalidates_source_and_axis_on_selection() {
    use crate::chrome::side_panel::state::{SidePanelAction, SidePanelState, SplitDirection};
    use SplitDirection::{Horizontal, Vertical};
    let mut state = SidePanelState::new();
    state.open_tool(SidePanelTool::History);
    assert!(!state.can_split_axis(Vertical));
    let source = state.focused_pane_id.clone();
    let pick = || SidePanelAction::SplitPaneWithDomainTool {
        direction: Vertical,
        tool: SidePanelTool::Notes.into(),
        menu_pane_id: Some(source.clone()),
    };
    let measurements = state.pane_bounds.clone();
    let measure = |width: f32| {
        measurements.lock().insert(
            source.clone(),
            Bounds::new(point(px(0.), px(0.)), size(px(width), px(160.))),
        );
    };
    measure(161.);
    assert!(state.can_split_axis(Vertical));
    assert!(!state.can_split_axis(Horizontal));
    let stale = pick();
    measure(160.);
    state.apply(stale);
    assert_eq!(state.active_pane_count(), 1);
    measure(161.);
    state.apply(pick());
    assert_eq!(state.active_pane_count(), 2);
    assert_eq!(state.focused_tool(), Some(SidePanelTool::Notes));
    state.apply(SidePanelAction::FocusPane(source.clone()));
    state.apply(pick());
    assert_eq!(state.focused_tool(), Some(SidePanelTool::History));
}

#[::core::prelude::v1::test]
fn panel_split_menu_desktop_only_offers_unoccupied_eligible_tools() {
    use crate::chrome::side_panel::state::{SidePanelAction, SidePanelPluginPage, SidePanelState, SplitDirection};
    use netcatty_domain::side_panel::SidePanelTool as DomainTool;
    let mut state = SidePanelState::new();
    state.open_tool(SidePanelTool::Notes);
    let plugin = DomainTool::PluginView("plugin-view:example".into());
    state.plugin_pages.push(SidePanelPluginPage {
        tool: plugin.clone(),
        plugin_id: "example".into(),
        view_id: "example".into(),
        plugin_name: "Sample".into(),
        title: "Example".into(),
    });
    assert!(state.available_split_tools().contains(&plugin));
    state.focused_session_protocol = Some("vnc".into());
    assert_eq!(state.available_split_tools(), vec![DomainTool::from(SidePanelTool::AiCatty)]);
    state.apply(SidePanelAction::SplitPane(SplitDirection::Horizontal));
    assert!(!state.can_split());
    state.focused_session_protocol = Some("rdp".into());
    state.remote_desktop_companion_sftp = true;
    assert_eq!(state.available_split_tools(), vec![DomainTool::from(SidePanelTool::Sftp)]);
}

#[::core::prelude::v1::test]
fn panel_split_menu_keyboard_opens_the_highlighted_tool() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_toolbar(root.path(), SidePanelTool::History);
    ui.update(|w, _| w.activate_window());
    frame(&mut ui);
    click(&mut ui, "sp-toolbar-split-horizontal");
    frame(&mut ui);
    let target = ui.read(|cx| {
        let panel = &shell.read(cx).side_panel_state;
        assert_eq!(panel.popover_selected_index, None);
        panel.available_split_tools()[1].clone()
    });
    for index in [0, 1] {
        ui.simulate_keystrokes("down");
        frame(&mut ui);
        assert_eq!(ui.read(|cx| shell.read(cx).side_panel_state.popover_selected_index), Some(index));
    }
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.read(|cx| {
        let panel = &shell.read(cx).side_panel_state;
        assert!(panel.toolbar_popover.is_none());
        assert_eq!(panel.focused_domain_tool(), Some(target));
        assert_eq!(panel.active_pane_count(), 2);
    });
}

#[::core::prelude::v1::test]
fn rail_overflow_keyboard_traverses_only_visible_choices_and_dock_keeps_tool() {
    use crate::chrome::side_panel::SidePanelDock;
    const MORE: &str = "sp-toolbar-overflow";
    const DOCK: &str = "sp-toolbar-dock-select";
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_toolbar(root.path(), SidePanelTool::History);
    ui.update(|w, _| w.activate_window());
    frame(&mut ui);
    click(&mut ui, MORE);
    frame(&mut ui);
    let button = ui.debug_bounds(MORE).unwrap();
    let item = ui.debug_bounds("sp-overflow-item-ai").unwrap();
    assert_eq!(item.size, size(px(160.), px(28.)));
    assert!((button.right() - item.right() - px(5.)).abs() <= px(1.));
    for _ in 0..3 {
        ui.simulate_keystrokes("down");
        frame(&mut ui);
        assert_eq!(ui.read(|cx| shell.read(cx).side_panel_state.popover_selected_index), Some(0));
    }
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("sp-overflow-item-ai").is_none());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.side_panel_state.panel_width = 280.;
        cx.notify();
    }));
    frame(&mut ui);
    click(&mut ui, MORE);
    frame(&mut ui);
    let first = ui.debug_bounds("sp-overflow-item-browser").unwrap();
    assert!(first.left() >= ui.debug_bounds(PANEL).unwrap().left());
    assert_eq!(first.bottom(), ui.debug_bounds("sp-overflow-item-scripts").unwrap().top());
    assert!(ui.debug_bounds("sp-overflow-item-history").is_none());
    for key in ["down", "down", "enter"] {
        ui.simulate_keystrokes(key);
        frame(&mut ui);
    }
    assert!(ui.debug_bounds("sp-toolbar-tool-scripts").is_some());
    assert!(ui.debug_bounds("sp-overflow-item-browser").is_none());
    click(&mut ui, DOCK);
    frame(&mut ui);
    let left = ui.debug_bounds("sp-toolbar-dock-left").unwrap();
    let right = ui.debug_bounds("sp-toolbar-dock-right").unwrap();
    assert_eq!(left.size, size(px(102.), px(32.)));
    assert_eq!(left.bottom(), right.top());
    for key in ["down", "enter"] {
        ui.simulate_keystrokes(key);
        frame(&mut ui);
    }
    ui.read(|cx| {
        let panel = &shell.read(cx).side_panel_state;
        assert_eq!(panel.dock, SidePanelDock::Right);
        assert_eq!(panel.focused_tool(), Some(SidePanelTool::Scripts));
        assert!(panel.toolbar_popover.is_none());
    });
    click(&mut ui, DOCK);
    click(&mut ui, "sp-toolbar-dock-bottom");
    frame(&mut ui);
    assert!(ui.debug_bounds(MORE).is_none());
    assert!(ui.debug_bounds("sp-toolbar-tool-ai").is_some());
    click(&mut ui, "sp-toolbar-close");
    frame(&mut ui);
    assert!(ui.debug_bounds(PANEL).is_none());
}
