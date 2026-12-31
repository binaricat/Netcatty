use super::*;
use crate::backend::RecordingByteSink;
use crate::input::font_zoom::Bindings;
use crate::input::shortcut_chord::parse_shortcut_chord;
use crate::{SessionStatus, TerminalConfig, TerminalSessionEntity};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{open_window, TestAppContext, VisualTestContext, WindowOptions};
use std::sync::Arc;

fn workspace(
    mode: WorkspaceViewMode,
    count: usize,
    check: impl FnOnce(&mut VisualTestContext, Entity<SplitWorkspaceView>, Vec<Arc<RecordingByteSink>>),
) {
    let app = TestAppContext::single();
    let sinks: Vec<_> = (0..count).map(|_| RecordingByteSink::new()).collect();
    let (handle, ws) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Bindings {
            mac_wheel: false,
            disabled: false,
            keys: vec![],
            application_keys: vec![
                (
                    parse_shortcut_chord("Ctrl + Alt + arrows").unwrap(),
                    "move-focus",
                ),
                (parse_shortcut_chord("Alt + M").unwrap(), "toggle-pane-zoom"),
            ],
            menu_scheme: netcatty_ui::prelude::NcHotkeyScheme::Disabled,
            menu_chords: vec![],
        });
        let mut panes = HashMap::new();
        let mut children = Vec::new();
        for (ix, sink) in sinks.iter().enumerate() {
            let id = format!("pane-{ix}");
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id.clone(),
                    id.clone(),
                    "fixture",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            children.push(SplitWorkspaceNode::pane(&id));
            panes.insert(
                id,
                cx.new(|cx| TerminalView::new(session, Default::default(), cx)),
            );
        }
        let tree = if count == 1 {
            children.pop().unwrap()
        } else {
            SplitWorkspaceNode::Split {
                id: "layout".into(),
                direction: SplitDirection::Horizontal,
                children,
                sizes: vec![1. / count as f32; count],
            }
        };
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| {
                let mut ws = SplitWorkspaceView::from_layout("demo", tree, "pane-0".into(), panes);
                ws.view_mode = mode;
                ws
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(1180.), px(620.)));
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
        ws.update(cx, |ws, cx| ws.focus_active_pane(w, cx));
        w.render_frame(cx);
    });
    // Settle the harness's initial viewport change before measuring pane drags.
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(250));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.update(|w, cx| w.render_frame(cx));
    check(&mut ui, ws, sinks);
}

fn press(ui: &mut VisualTestContext, key: &'static str) {
    ui.simulate_keystrokes(key);
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn single_terminal_reserves_focus_and_magnification_without_sending_input() {
    workspace(WorkspaceViewMode::Split, 1, |ui, _, sinks| {
        press(ui, "ctrl-alt-right");
        press(ui, "alt-m");
        press(ui, "x");
        assert_eq!(sinks[0].written_utf8(), "x");
    });
}

#[::core::prelude::v1::test]
fn focus_sidebar_mode_moves_keyboard_to_visible_terminal_and_leaves_filter_alone() {
    workspace(WorkspaceViewMode::Focus, 2, |ui, ws, sinks| {
        press(ui, "ctrl-alt-right");
        press(ui, "x");
        assert_eq!(sinks[1].written_utf8(), "x");
        assert_eq!(sinks[0].written_utf8(), "");
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(250));
        let field = ui.debug_bounds("workspace-focus-search").unwrap().center();
        ui.simulate_click(field, Default::default());
        press(ui, "ctrl-alt-left");
        assert_eq!(
            ui.read(|cx| ws.read(cx).focused_session_id.clone()),
            "pane-1"
        );
        assert_eq!(sinks[0].written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn rapid_repeat_does_not_skip_pane_but_next_press_at_200ms_moves_again() {
    workspace(WorkspaceViewMode::Split, 3, |ui, _, sinks| {
        press(ui, "ctrl-alt-right");
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(199));
        press(ui, "ctrl-alt-right");
        press(ui, "x");
        assert_eq!(sinks[1].written_utf8(), "x");
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(1));
        press(ui, "ctrl-alt-right");
        press(ui, "y");
        assert_eq!(sinks[2].written_utf8(), "y");
        assert_eq!(sinks[0].written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn magnified_terminal_blocks_navigation_until_restored() {
    workspace(WorkspaceViewMode::Split, 2, |ui, ws, sinks| {
        press(ui, "alt-m");
        assert_eq!(
            ui.read(|cx| ws.read(cx).magnified_session_id.clone())
                .as_deref(),
            Some("pane-0")
        );
        press(ui, "ctrl-alt-right");
        press(ui, "x");
        assert_eq!(sinks[0].written_utf8(), "x");
        assert_eq!(sinks[1].written_utf8(), "");
        press(ui, "alt-m");
        press(ui, "ctrl-alt-right");
        press(ui, "y");
        assert_eq!(sinks[1].written_utf8(), "y");
    });
}

#[::core::prelude::v1::test]
fn focus_sidebar_search_uses_stored_titles_not_raw_osc_or_display_prefixes() {
    workspace(WorkspaceViewMode::Focus, 2, |ui, ws, _| {
        let (tx, rx) = async_channel::unbounded();
        ui.update(|_, cx| {
            let session = ws.read(cx).session("pane-0", cx).unwrap();
            session.update(cx, |s, cx| {
                s.mark_external_mcp_owned(&crate::backend::BroadcastBus::new());
                s.custom_name = Some("work".into());
                s.attach_stream(rx, cx);
            });
        });
        let mut search = |mode: crate::session_title::Mode, title: &str, query: &str, visible: bool| {
            ui.update(|_, cx| mode.publish(cx));
            tx.try_send(crate::TerminalByteEvent::Title(title.into())).unwrap();
            ui.run_until_parked();
            ui.update(|w, cx| {
                let field = ws.read(cx).sidebar_search.as_ref().unwrap().0.clone();
                field.update(cx, |s, cx| s.set_value(query.to_owned(), w, cx));
                w.refresh();
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert_eq!(ui.debug_bounds("focus-session-pane-0").is_some(), visible, "{query}");
        };
        use crate::session_title::Mode;
        search(Mode::Off, "build-server", "server", false);
        search(Mode::Agent, "build-server", "build", false);
        search(Mode::All, "build-server", "BUILD", true);
        search(Mode::All, "build-server", "[AI]", false);
        search(Mode::All, "⠋ Droid", "⠋", false);
        search(Mode::All, "⠋ Droid", "droid", true);
        search(Mode::Off, "build-server", "work", true);
    });
}

#[::core::prelude::v1::test]
fn focus_sidebar_filters_local_username_and_serial_device_before_keyboard_selection() {
    workspace(WorkspaceViewMode::Focus, 2, |ui, ws, sinks| {
        ui.update(|w, cx| {
            for (id, protocol, address) in [
                ("pane-0", "local", "build-node"),
                ("pane-1", "serial", "/dev/ttyDevice42"),
            ] {
                let session = ws.read(cx).session(id, cx).unwrap();
                session.update(cx, |s, cx| {
                    s.protocol = protocol.into();
                    s.connection_address = address.into();
                    cx.notify();
                });
            }
            w.refresh();
            w.render_frame(cx);
        });
        for (query, id, visible, hidden) in [
            (
                "LoCaL",
                "pane-0",
                "focus-session-pane-0",
                "focus-session-pane-1",
            ),
            (
                "ttyDEVICE42",
                "pane-1",
                "focus-session-pane-1",
                "focus-session-pane-0",
            ),
        ] {
            ui.update(|w, cx| {
                let field = ws.read(cx).sidebar_search.as_ref().unwrap().0.clone();
                field.update(cx, |s, cx| {
                    s.focus(w, cx);
                    s.select_all(w, cx);
                });
                w.input(query, cx);
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds(visible).is_some(), "{query}");
            assert!(ui.debug_bounds(hidden).is_none());
            ui.update(|w, cx| ws.read(cx).row_focus[id].handle.clone().focus(w, cx));
            press(ui, "enter");
            press(ui, "x");
        }
        assert_eq!(sinks[0].written_utf8(), "x");
        assert_eq!(sinks[1].written_utf8(), "x");
    });
}

#[::core::prelude::v1::test]
fn focus_sidebar_keyboard_traversal_reveals_the_row_before_activation() {
    workspace(WorkspaceViewMode::Focus, 16, |ui, ws, sinks| {
        ui.update(|w, cx| {
            ws.read(cx).row_focus["pane-0"].handle.clone().focus(w, cx);
            w.render_frame(cx);
            for _ in 1..16 {
                w.focus_next(cx);
                w.render_frame(cx);
            }
            assert!(ws.read(cx).row_focus["pane-15"].handle.is_focused(w));
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let row = ui.debug_bounds("focus-session-pane-15").unwrap();
        assert!(row.bottom() <= px(620.), "{row:?}");
        press(ui, "space");
        press(ui, "k");
        assert_eq!(sinks[15].written_utf8(), "k");
        assert_eq!(sinks[0].written_utf8(), "");
        ui.update(|w, cx| {
            ws.read(cx).row_focus["pane-15"].handle.clone().focus(w, cx);
            w.render_frame(cx);
            for _ in 1..16 {
                w.focus_prev(cx);
                w.render_frame(cx);
            }
            assert!(ws.read(cx).row_focus["pane-0"].handle.is_focused(w));
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let row = ui.debug_bounds("focus-session-pane-0").unwrap();
        assert!(row.top() >= px(FOCUS_SIDEBAR_HEADER_HEIGHT), "{row:?}");
        press(ui, "enter");
        press(ui, "z");
        assert_eq!(sinks[0].written_utf8(), "z");
        assert_eq!(sinks[15].written_utf8(), "k");
    });
}

#[::core::prelude::v1::test]
fn focus_sidebar_rename_commits_enter_chords_and_cancels_escape_without_terminal_input() {
    workspace(WorkspaceViewMode::Focus, 2, |ui, ws, sinks| {
        let mut index = 0;
        let mut expected = "pane-0".to_owned();
        for key in ["enter", "escape"] {
            for prefix in [
                "",
                "alt-",
                "ctrl-",
                "cmd-",
                "ctrl-alt-",
                "cmd-alt-",
                "ctrl-cmd-",
                "ctrl-cmd-alt-",
            ] {
                for shift in ["", "shift-"] {
                    index += 1;
                    let chord = format!("{shift}{prefix}{key}");
                    ui.update(|w, cx| {
                        ws.update(cx, |v, cx| v.start_row_rename("pane-0", w, cx));
                        w.render_frame(cx);
                        w.input(&format!(" worker-{index} "), cx);
                    });
                    ui.simulate_keystrokes(&chord);
                    ui.run_until_parked();
                    ui.update(|w, cx| w.render_frame(cx));
                    if key == "enter" {
                        expected = format!("worker-{index}");
                    }
                    ui.read(|cx| {
                        let v = ws.read(cx);
                        assert!(v.row_rename.is_none(), "{chord}");
                        let session = v.session("pane-0", cx).unwrap();
                        assert_eq!(session.read(cx).label, expected, "{chord}");
                        assert_eq!(v.focused_session_id, "pane-0");
                    });
                }
            }
        }
        assert_eq!(sinks[0].written_utf8(), "");
        assert_eq!(sinks[1].written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn focus_sidebar_rename_double_click_commits_on_blur_only_for_the_original_pane() {
    workspace(WorkspaceViewMode::Focus, 2, |ui, ws, sinks| {
        let title = ui.debug_bounds("focus-session-pane-1").unwrap().origin
            + gpui_kit::point(px(53.), px(14.));
        for click_count in [1, 2] {
            ui.simulate_event(MouseDownEvent {
                position: title,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            });
            ui.simulate_event(MouseUpEvent {
                position: title,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        ui.update(|w, cx| {
            let v = ws.read(cx);
            assert_eq!(v.focused_session_id, "pane-1");
            assert_eq!(v.row_rename.as_ref().unwrap().session_id, "pane-1");
            w.input("  Build  ", cx);
        });
        let first = ui.debug_bounds("focus-session-pane-0").unwrap().center();
        ui.simulate_click(first, Default::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            let v = ws.read(cx);
            assert!(v.row_rename.is_none());
            assert_eq!(v.session("pane-1", cx).unwrap().read(cx).label, "Build");
            assert_eq!(v.session("pane-0", cx).unwrap().read(cx).label, "pane-0");
            assert_eq!(v.focused_session_id, "pane-0");
        });
        press(ui, "a");
        assert_eq!(sinks[0].written_utf8(), "a");
        assert_eq!(sinks[1].written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn split_drag_normalizes_all_siblings_from_press_sizes_after_window_shrinks() {
    // Electron workspaceSplitResize.ts: both adjacent panes fall below the
    // 120px floor after shrinking a window. Ratios include the third pane.
    for (axis, index, sizes, expected) in [
        (
            SplitDirection::Horizontal,
            0,
            vec![1., 1., 10.],
            [[0.09809264, 0.09809264, 0.8038147]; 4],
        ),
        (
            SplitDirection::Vertical,
            1,
            vec![5., 1., 1.],
            [[0.64853555, 0.17573222, 0.17573222]; 4],
        ),
        // An unconstrained pair still tracks the pointer, preserving the
        // unedited sibling while dragging in both directions.
        (
            SplitDirection::Horizontal,
            1,
            vec![1., 1., 1.],
            [
                [1. / 3.; 3],
                [1. / 3., 0.3460452, 0.32062146],
                [1. / 3., 0.31299436, 0.35367233],
                [1. / 3., 0.56497175, 0.10169491],
            ],
        ),
    ] {
        workspace(WorkspaceViewMode::Split, 3, |ui, ws, sinks| {
            ui.update(|w, cx| {
                ws.update(cx, |ws, cx| {
                    let SplitWorkspaceNode::Split {
                        direction,
                        sizes: weights,
                        ..
                    } = &mut ws.root
                    else {
                        unreachable!()
                    };
                    *direction = axis;
                    *weights = sizes;
                    cx.notify();
                });
                w.render_frame(cx);
            });
            let handle = ui
                .debug_bounds(
                    [
                        "workspace-split-divider-layout-0",
                        "workspace-split-divider-layout-1",
                    ][index],
                )
                .unwrap()
                .center();
            // Flush the fixture layout before counting backend resize calls.
            ui.update(|w, cx| w.render_frame(cx));
            let committed = ui.read(|cx| ws.read(cx).root.clone());
            for sink in &sinks {
                sink.resizes.lock().clear();
            }
            ui.simulate_mouse_down(handle, MouseButton::Left, Default::default());
            let mut at = handle;
            for (delta, want_sizes) in [0., 15., -24., 300.].into_iter().zip(expected) {
                at = handle + gpui_kit::point(px(delta), px(delta));
                if delta != 0. {
                    ui.simulate_mouse_move(at, Some(MouseButton::Left), Default::default());
                }
                ui.update(|w, cx| w.render_frame(cx));
                ui.read(|cx| {
                    let workspace = ws.read(cx);
                    assert_eq!(workspace.root, committed);
                    let preview = workspace.layout_for_render();
                    let SplitWorkspaceNode::Split { sizes, .. } = preview.as_ref() else {
                        unreachable!()
                    };
                    assert_eq!(sizes.len(), want_sizes.len());
                    for (size, want) in sizes.iter().zip(want_sizes) {
                        assert!(
                            (size - want).abs() < 1e-5,
                            "{axis:?} {delta} {sizes:?} vs {want_sizes:?}"
                        );
                    }
                });
            }
            assert!(sinks.iter().all(|sink| sink.resizes.lock().is_empty()));
            let preview = ui.read(|cx| ws.read(cx).layout_for_render().into_owned());
            ui.simulate_mouse_up(at, MouseButton::Left, Default::default());
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            ui.read(|cx| {
                let workspace = ws.read(cx);
                assert!(!workspace.split_resize_active());
                assert_eq!(workspace.root, preview);
                assert_ne!(workspace.root, committed);
            });
            assert!(sinks.iter().any(|sink| !sink.resizes.lock().is_empty()));
            press(ui, "k");
            assert_eq!(sinks[0].written_utf8(), "k");
            assert_eq!(sinks[1].written_utf8(), "");
            assert_eq!(sinks[2].written_utf8(), "");
        });
    }
}

#[::core::prelude::v1::test]
fn pane_drag_commits_at_release_even_if_move_is_missing_or_stale() {
    // useTerminalWorkspaceLayout.pointerDrag: the last preview is not the drop.
    for (preview, destination) in [(false, 2), (true, 2), (true, 1)] {
        workspace(WorkspaceViewMode::Split, 3, |ui, ws, sinks| {
            ui.simulate_resize(gpui_kit::size(px(2160.), px(620.)));
            ui.update(|w, cx| w.render_frame(cx));
            let start = ui
                .debug_bounds("terminal-pane-drag-handle-pane-1")
                .unwrap()
                .center();
            let point = |index: usize, fraction: f32| {
                ui.read(|cx| {
                    let (x, y, width, height) =
                        ws.read(cx).pane_rect_px(&format!("pane-{index}")).unwrap();
                    gpui_kit::point(px(x + width * 0.5), px(y + height * fraction))
                })
            };
            let stale = point(0, 0.85);
            let release = point(destination, 0.15);
            ui.simulate_mouse_move(start, None, Default::default());
            ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                assert!(ws.read(cx).active_pane_drag.is_some());
            });
            if preview {
                ui.simulate_mouse_move(stale, Some(MouseButton::Left), Default::default());
                ui.update(|w, cx| {
                    w.render_frame(cx);
                    let hint = ws.read(cx).drop_hint.as_ref().unwrap();
                    assert_eq!(hint.target_session_id, "pane-0");
                    assert_eq!(hint.position, SplitDropPosition::Bottom);
                });
            }
            ui.simulate_mouse_up(release, MouseButton::Left, Default::default());
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                let layout = ws.read(cx);
                assert!(layout.active_pane_drag.is_none());
                assert!(layout.drop_hint.is_none());
                assert!(cx.try_global::<PaneDragPointer>().is_none());
                let rects: HashMap<_, _> = layout.root.compute_pane_rects().into_iter().collect();
                assert_eq!(rects["pane-0"].h, 1.);
                if destination == 2 {
                    assert_eq!(rects["pane-1"].x, rects["pane-2"].x);
                    assert_eq!(rects["pane-1"].h, 0.5);
                    assert_eq!(rects["pane-1"].y, 0.);
                    assert_eq!(rects["pane-2"].y, 0.5);
                } else {
                    assert_eq!(rects["pane-1"].h, 1.);
                    assert_eq!(rects["pane-2"].h, 1.);
                }
                assert_eq!(layout.focused_session_id, "pane-0");
            });
            press(ui, "k");
            assert_eq!(sinks[0].written_utf8(), "k");
            assert_eq!(sinks[1].written_utf8(), "");
            assert_eq!(sinks[2].written_utf8(), "");
        });
    }
}

#[::core::prelude::v1::test]
fn pane_drag_focus_and_magnification_allow_detach_but_never_retile_hidden_panes() {
    for mode in [WorkspaceViewMode::Split, WorkspaceViewMode::Focus] {
        workspace(mode, 2, |ui, ws, sinks| {
            let drops = Rc::new(Cell::new(0));
            let received = drops.clone();
            let _listener = ui.update(|w, cx| {
                let listener = cx.subscribe(&ws, move |_, event: &PaneDragDroppedOutside, _| {
                    assert_eq!(event.session_id, "pane-1");
                    assert_eq!(event.position.y, px(-20.));
                    received.set(received.get() + 1);
                });
                ws.update(cx, |v, cx| {
                    v.set_focused("pane-1".into(), cx);
                    if mode == WorkspaceViewMode::Split {
                        v.toggle_magnify_focused(cx);
                    }
                    v.focus_active_pane(w, cx);
                });
                w.render_frame(cx);
                listener
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            for y in [300., -20.] {
                let start = ui
                    .debug_bounds("terminal-pane-drag-handle-pane-1")
                    .unwrap()
                    .center();
                ui.simulate_mouse_move(start, None, Default::default());
                ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
                ui.update(|w, cx| w.render_frame(cx));
                ui.read(|cx| assert!(ws.read(cx).active_pane_drag.is_some(), "{mode:?} {start:?} {y}"));
                let inside = gpui_kit::point(px(420.), px(300.));
                ui.simulate_mouse_move(inside, Some(MouseButton::Left), Default::default());
                ui.update(|w, cx| {
                    w.render_frame(cx);
                    let pointer = cx
                        .try_global::<PaneDragPointer>()
                        .unwrap_or_else(|| panic!("visible pane owns drag {mode:?} {start:?} {y}"));
                    assert_eq!(pointer.session_id, "pane-1");
                    assert!(ws.read(cx).drop_hint.is_none());
                });
                let end = gpui_kit::point(px(420.), px(y));
                ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
                ui.run_until_parked();
                ui.update(|w, cx| {
                    w.render_frame(cx);
                    assert!(cx.try_global::<PaneDragPointer>().is_none());
                    let v = ws.read(cx);
                    assert!(v.active_pane_drag.is_none() && v.drop_hint.is_none());
                    assert_eq!(v.focused_session_id, "pane-1");
                    assert_eq!(v.view_mode, mode);
                    assert_eq!(
                        v.magnified_session_id.as_deref(),
                        (mode == WorkspaceViewMode::Split).then_some("pane-1")
                    );
                    assert_eq!(v.root.collect_session_ids(), ["pane-0", "pane-1"]);
                });
                assert_eq!(drops.get(), usize::from(y < 0.));
            }
            press(ui, "k");
            assert_eq!(sinks[0].written_utf8(), "");
            assert_eq!(sinks[1].written_utf8(), "k");
        });
    }
}

#[::core::prelude::v1::test]
fn pane_drag_of_already_focused_terminal_does_not_redirect_the_next_key() {
    for (keyboard, target) in [(true, 0), (false, 0), (true, 1), (false, 1)] {
        workspace(WorkspaceViewMode::Split, 2, |ui, ws, sinks| {
            let first = ui.debug_bounds("workspace-terminal-pane-pane-0").unwrap();
            let second = ui.debug_bounds("workspace-terminal-pane-pane-1").unwrap();
            if keyboard {
                press(ui, "ctrl-alt-right");
            } else {
                ui.simulate_click(second.center(), Default::default());
            }
            press(ui, "j");
            assert_eq!(sinks[1].written_utf8(), "j");
            let start = ui
                .debug_bounds("terminal-pane-drag-handle-pane-1")
                .unwrap()
                .center();
            let mut end = [first, second][target].center();
            end.y = first.origin.y + px(90.);
            ui.simulate_mouse_move(start, None, Default::default());
            ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
            ui.update(|w, cx| {
                w.render_frame(cx);
                assert!(cx.try_global::<PaneDragPointer>().is_some());
            });
            ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            press(ui, "k");
            assert_eq!(
                sinks[0].written_utf8(),
                "",
                "keyboard={keyboard} target={target}"
            );
            assert_eq!(sinks[1].written_utf8(), "jk");
            ui.read(|cx| {
                let layout = ws.read(cx);
                assert_eq!(layout.focused_session_id, "pane-1");
                assert_eq!(
                    layout.root.collect_session_ids(),
                    if target == 0 {
                        ["pane-1", "pane-0"]
                    } else {
                        ["pane-0", "pane-1"]
                    }
                );
            });
        });
    }
}

#[::core::prelude::v1::test]
fn pane_drag_on_divider_keeps_source_ratio_and_targets_first_layout_pane() {
    for axis in [SplitDirection::Horizontal, SplitDirection::Vertical] {
        workspace(WorkspaceViewMode::Split, 2, |ui, ws, _| {
            ui.simulate_resize(gpui_kit::size(px(1000.), px(500.)));
            ui.update(|w, cx| {
                ws.update(cx, |v, cx| {
                    let SplitWorkspaceNode::Split {
                        direction, sizes, ..
                    } = &mut v.root
                    else {
                        unreachable!()
                    };
                    *direction = axis;
                    *sizes = vec![0.75, 0.25];
                    cx.notify();
                });
                w.render_frame(cx);
            });
            let (edge, next, before, after) = match axis {
                SplitDirection::Horizontal => (
                    gpui_kit::point(px(750.), px(250.)),
                    gpui_kit::point(px(751.), px(250.)),
                    SplitDropPosition::Left,
                    SplitDropPosition::Right,
                ),
                SplitDirection::Vertical => (
                    gpui_kit::point(px(500.), px(375.)),
                    gpui_kit::point(px(500.), px(376.)),
                    SplitDropPosition::Top,
                    SplitDropPosition::Bottom,
                ),
            };
            let start = ui
                .debug_bounds("terminal-pane-drag-handle-pane-0")
                .unwrap()
                .center();
            ui.simulate_mouse_move(start, None, Default::default());
            ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_mouse_move(next, Some(MouseButton::Left), Default::default());
            ui.update(|w, cx| {
                w.render_frame(cx);
                let hint = ws.read(cx).drop_hint.as_ref().unwrap();
                assert_eq!(hint.target_session_id, "pane-1");
                assert_eq!(hint.position, before);
            });
            ui.simulate_mouse_move(edge, Some(MouseButton::Left), Default::default());
            ui.update(|w, cx| {
                w.render_frame(cx);
                assert!(ws.read(cx).drop_hint.is_none(), "{axis:?} at {edge:?}");
            });
            ui.simulate_mouse_up(edge, MouseButton::Left, Default::default());
            ui.update(|w, cx| {
                w.render_frame(cx);
                ws.update(cx, |v, cx| {
                    let SplitWorkspaceNode::Split { sizes, .. } = &v.root else {
                        unreachable!()
                    };
                    assert_eq!(sizes, &[0.75, 0.25]);
                    v.begin_external_drag("standalone", cx);
                    v.update_external_drag_hint(edge, cx);
                    let hint = v.drop_hint.as_ref().unwrap();
                    assert_eq!(hint.target_session_id, "pane-0");
                    assert_eq!(hint.position, after);
                    v.cancel_external_drag(cx);
                });
            });
        });
    }
}

#[::core::prelude::v1::test]
fn split_drag_cancellation_discards_preview_even_if_a_late_release_arrives() {
    workspace(WorkspaceViewMode::Split, 3, |ui, ws, sinks| {
        ui.update(|w, cx| w.render_frame(cx));
        let committed = ui.read(|cx| ws.read(cx).root.clone());
        let start = ui.debug_bounds("workspace-split-divider-layout-0").unwrap().center();
        let end = start + gpui_kit::point(px(46.), px(0.));
        for sink in &sinks {
            sink.resizes.lock().clear();
        }
        for lost_button in [true, false] {
            ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
            ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
            ui.update(|w, cx| w.render_frame(cx));
            ui.read(|cx| {
                let workspace = ws.read(cx);
                assert!(workspace.split_resize_active());
                assert_ne!(workspace.layout_for_render().as_ref(), &committed);
            });
            if lost_button {
                ui.simulate_mouse_move(end, None, Default::default());
            } else {
                ui.update(|w, cx| ws.update(cx, |ws, cx| ws.cancel_drag_to_split(w, cx)));
            }
            ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            ui.read(|cx| {
                let workspace = ws.read(cx);
                assert!(!workspace.split_resize_active());
                assert_eq!(workspace.root, committed);
            });
            assert!(sinks.iter().all(|sink| sink.resizes.lock().is_empty()));
        }
    });
}

#[::core::prelude::v1::test]
fn idle_terminal_fits_after_sidebar_layout_without_output_or_input() {
    workspace(WorkspaceViewMode::Focus, 2, |ui, ws, sinks| {
        let session = ui.read(|cx| ws.read(cx).session("pane-0", cx).unwrap());
        let initial = ui.read(|cx| session.read(cx).engine.dimensions());
        for sink in &sinks {
            sink.resizes.lock().clear();
        }
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            ws.update(cx, |ws, cx| {
                ws.focus_sidebar_width += 96.;
                cx.notify();
            });
            w.render_frame(cx);
        });
        // An idle PTY won't wake the view for a second render.
        if ui.update(|w, cx| w.simulate_next_frame(cx)) > 0 {
            ui.update(|w, cx| w.render_frame(cx));
        }
        let fitted = ui.read(|cx| session.read(cx).engine.dimensions());
        assert!(fitted.0 < initial.0);
        assert_eq!(fitted.1, initial.1);
        assert_eq!(&*sinks[0].resizes.lock(), &[(fitted.0 as u16, fitted.1 as u16)]);
        assert!(sinks[1].resizes.lock().is_empty());
    });
}

#[::core::prelude::v1::test]
fn focus_sidebar_drag_only_resizes_the_visible_pty_on_commit() {
    workspace(WorkspaceViewMode::Focus, 2, |ui, ws, sinks| {
        let settle = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };
        settle(ui);
        let initial = ui.read(|cx| ws.read(cx).focus_sidebar_width);
        for sink in &sinks {
            sink.resizes.lock().clear();
        }
        for commit in [false, true] {
            let start = gpui_kit::point(px(initial - 1.), px(150.));
            ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
            let mut at = start;
            for dx in [2., 30., 60., 90.] {
                at = start + gpui_kit::point(px(dx), px(0.));
                ui.simulate_mouse_move(at, Some(MouseButton::Left), Default::default());
                settle(ui);
                assert_eq!(ui.read(|cx| ws.read(cx).focus_sidebar_width), initial + dx);
                assert!(sinks.iter().all(|sink| sink.resizes.lock().is_empty()));
            }
            if !commit {
                ui.simulate_mouse_move(at, None, Default::default());
            }
            ui.simulate_mouse_up(at, MouseButton::Left, Default::default());
            settle(ui);
            let expected = if commit { initial + 90. } else { initial };
            assert_eq!(ui.read(|cx| ws.read(cx).focus_sidebar_width), expected);
            assert_eq!(sinks[0].resizes.lock().len(), usize::from(commit));
            assert!(sinks[1].resizes.lock().is_empty());
        }
    });
}

#[::core::prelude::v1::test]
fn window_fit_coalesces_live_resizes_until_250ms_after_the_last_change() {
    workspace(WorkspaceViewMode::Split, 1, |ui, _, sinks| {
        let frame = |ui: &mut VisualTestContext, millis| {
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(millis));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            ui.update(|w, cx| w.render_frame(cx));
        };
        let sink = &sinks[0];
        sink.resizes.lock().clear();
        for width in [1120., 1060., 950.] {
            ui.simulate_resize(gpui_kit::size(px(width), px(620.)));
            frame(ui, 0);
            frame(ui, 249);
            assert!(sink.resizes.lock().is_empty());
        }
        frame(ui, 1);
        assert_eq!(sink.resizes.lock().len(), 1);
        frame(ui, 250);
        assert_eq!(sink.resizes.lock().len(), 1);
    });
}
