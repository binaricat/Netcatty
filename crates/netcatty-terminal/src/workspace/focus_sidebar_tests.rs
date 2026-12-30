use super::*;
use crate::backend::{BroadcastBus, BroadcastScope, RecordingByteSink};
use crate::{SessionStatus, TerminalConfig, TerminalSessionEntity};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, WindowOptions, open_window};

#[::core::prelude::v1::test]
fn filtered_reorder_anchors_to_last_visible_sibling() {
    let order = ["hidden-a", "one", "hidden-middle", "two", "hidden-b"].map(String::from);
    let index = |y| {
        super::super::view_render_nodes::visible_drop_target(
            [
                (&order[1], px(30.), px(50.)),
                (&order[3], px(80.), px(100.)),
            ]
            .into_iter(),
            px(y),
        ).map(|(id, after)| order.iter().position(|s| s == id).unwrap() + usize::from(after))
    };
    assert_eq!(index(1.), Some(1));
    assert_eq!(index(40.), Some(2));
    assert_eq!(index(50.), Some(2));
    assert_eq!(index(51.), Some(3));
    assert_eq!(index(79.), Some(3));
    assert_eq!(index(80.), Some(4));
    assert_eq!(index(120.), Some(4));
}

#[::core::prelude::v1::test]
fn focus_row_release_uses_only_the_visible_drag_indicator_for_this_drag() {
    use super::super::view_render_nodes::focus_row_release;
    let row = |id: &str, y| {
        let rect = Bounds::new(gpui_kit::point(px(0.), px(y)), gpui_kit::size(px(100.), px(40.)));
        (id.to_owned(), Rc::new(Cell::new(Some(rect))))
    };
    let rows = [row("a", 0.), row("b", 44.)];
    let preview = FocusRowPreview { source: "c".into(), target: "a".into(), after: true };
    let release = |source: &str, y| focus_row_release(&rows, source, Some(&preview), px(y));
    assert_eq!(release("c", 10.), Some((&rows[0].0, true)));
    assert_eq!(release("c", 42.), Some((&rows[0].0, true)));
    assert_eq!(release("c", 46.), Some((&rows[1].0, false)));
    assert_eq!(release("d", 10.), Some((&rows[0].0, false)));
    assert_eq!(focus_row_release(&rows[1..], "c", Some(&preview), px(10.)), Some((&rows[1].0, false)));
}

fn click(ui: &mut VisualTestContext, id: &'static str) {
    let center = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    ui.simulate_click(center, Modifiers::default());
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
    });
}

#[::core::prelude::v1::test]
fn restored_focus_filter_does_not_change_pane_geometry_or_broadcast_recipients() {
    let app = TestAppContext::single();
    let bus = BroadcastBus::new();
    let a = RecordingByteSink::new();
    let b = RecordingByteSink::new();
    let outside = RecordingByteSink::new();
    let root = SplitWorkspaceNode::Split {
        id: "saved".into(),
        direction: SplitDirection::Horizontal,
        children: vec![SplitWorkspaceNode::pane("a"), SplitWorkspaceNode::pane("b")],
        sizes: vec![0.35, 0.65],
    };
    let saved = serde_json::to_string(&root).unwrap();
    let (handle, ws) = app.update(|cx| {
        gpui_kit::init(cx);
        let mut panes = HashMap::new();
        for (id, label, sink) in [("a", "Blue", a.clone()), ("b", "Orange", b.clone())] {
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id,
                    label,
                    "fixture",
                    "ssh",
                    sink,
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                if id == "a" {
                    s.custom_name = Some("Build".into());
                    s.network_target =
                        Some(netcatty_domain::models::settings::SessionNetworkTarget {
                            hostname: "archive.invalid".into(),
                            username: "Alice".into(),
                            port: None,
                        });
                }
                s.set_status(SessionStatus::Connected, cx);
                s.attach_broadcast(bus.clone());
            });
            bus.set_session_workspace(id, Some("test".into()));
            panes.insert(
                id.to_owned(),
                cx.new(|cx| TerminalView::new(session, Default::default(), cx)),
            );
        }
        bus.register("outside", outside.clone());
        bus.set_session_workspace("outside", Some("other".into()));
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| {
                let mut w = SplitWorkspaceView::from_layout(
                    "test",
                    serde_json::from_str(&saved).unwrap(),
                    "b".into(),
                    panes,
                );
                w.focus_session_order = vec!["b".into(), "stale".into(), "b".into(), "a".into()];
                w
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(1100.), px(720.)));
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
        assert!(ws.read(cx).panes["a"].read(cx).dimmed);
        assert!(!ws.read(cx).panes["b"].read(cx).dimmed);
        ws.update(cx, |ws, cx| ws.toggle_view_mode(cx));
        w.render_frame(cx);
    });
    assert!(
        ui.debug_bounds("focus-session-b").unwrap().top()
            < ui.debug_bounds("focus-session-a").unwrap().top()
    );
    // Deliver the title through the session so it populates the same
    // searchable presentation as a live terminal, even with a custom name.
    let (tx, rx) = async_channel::unbounded();
    ui.update(|_, cx| {
        crate::session_title::Mode::All.publish(cx);
        let session = ws.read(cx).session("a", cx).unwrap();
        session.update(cx, |s, cx| s.attach_stream(rx, cx));
    });
    tx.try_send(crate::TerminalByteEvent::Title("Editor".into())).unwrap();
    ui.run_until_parked();
    bus.set_scope(BroadcastScope::Workspace);
    click(&mut ui, "workspace-focus-search");
    for (query, show_a, show_b) in [
        (" BLUE ", true, false),
        ("Orange", false, true),
        ("aliCe", true, false),
        ("archive", true, false),
        ("editor", true, false),
        ("absent", false, false),
        ("Build", true, false),
    ] {
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input(query);
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.render_frame(cx);
        });
        assert_eq!(
            ui.debug_bounds("focus-session-a").is_some(),
            show_a,
            "{query}"
        );
        assert_eq!(
            ui.debug_bounds("focus-session-b").is_some(),
            show_b,
            "{query}"
        );
        assert_eq!(ui.read(|cx| ws.read(cx).focused_session_id.clone()), "b");
    }
    assert_eq!(a.written_utf8(), "");
    assert_eq!(b.written_utf8(), "");
    click(&mut ui, "focus-session-a");
    ui.simulate_keystrokes("x");
    assert_eq!(a.written_utf8(), "x");
    assert_eq!(b.written_utf8(), "x");
    assert_eq!(outside.written_utf8(), "");
    bus.set_scope(BroadcastScope::Off);
    click(&mut ui, "workspace-show-split-panes");
    ui.update(|_, cx| {
        let ws = ws.read(cx);
        assert_eq!(ws.focused_session_id, "a");
        assert_eq!(ws.root, root);
        assert_eq!(ws.resolved_focus_session_order(), ["b", "a"]);
        assert!(ws.panes["b"].read(cx).dimmed);
        assert!(!ws.panes["a"].read(cx).dimmed);
    });
    ui.simulate_keystrokes("y");
    assert_eq!(a.written_utf8(), "xy");
    assert_eq!(b.written_utf8(), "x");
    let right = ui
        .debug_bounds("workspace-terminal-pane-b")
        .unwrap()
        .center();
    ui.update(|_, cx| {
        crate::input::MousePreferences {
            middle: "disabled",
            ..Default::default()
        }
        .publish(cx)
    });
    ui.simulate_mouse_down(right, MouseButton::Middle, Default::default());
    ui.simulate_mouse_up(right, MouseButton::Middle, Default::default());
    ui.simulate_keystrokes("z");
    assert_eq!(ui.read(|cx| ws.read(cx).focused_session_id.clone()), "b");
    assert_eq!(b.written_utf8(), "xz");
    assert_eq!(a.written_utf8(), "xy");
}

#[::core::prelude::v1::test]
fn filtered_drag_distinguishes_after_visible_row_from_before_next_row() {
    let mut app = TestAppContext::single();
    app.update(|cx| gpui_kit::init(cx));
    let ids = ["a", "hidden", "b", "c"];
    let (ws, ui) = app.add_window_view(|_, cx| {
        let mut panes = HashMap::new();
        for id in ids {
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id,
                    if id == "hidden" { "other" } else { "lab" },
                    "fixture",
                    "ssh",
                    RecordingByteSink::new(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            panes.insert(
                id.to_owned(),
                cx.new(|cx| TerminalView::new(session, Default::default(), cx)),
            );
        }
        let root = SplitWorkspaceNode::Split {
            id: "saved".into(),
            direction: SplitDirection::Horizontal,
            children: ids.into_iter().map(SplitWorkspaceNode::pane).collect(),
            sizes: vec![0.25; 4],
        };
        let mut ws = SplitWorkspaceView::from_layout("test", root, "b".into(), panes);
        ws.view_mode = WorkspaceViewMode::Focus;
        ws
    });
    ui.simulate_resize(gpui_kit::size(px(1100.), px(720.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(ui, "workspace-focus-search");
    ui.simulate_input("lab");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("focus-session-hidden").is_none());
    for (target, dy, expected) in [
        ("focus-session-a", 10., ["a", "c", "hidden", "b"]),
        ("focus-session-b", -10., ["a", "hidden", "c", "b"]),
        ("focus-session-b", 100., ["a", "hidden", "b", "c"]),
    ] {
        let start = ui.debug_bounds("focus-session-c").unwrap().center();
        let end = ui.debug_bounds(target).unwrap().center() + gpui_kit::point(px(0.), px(dy));
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(
            start + gpui_kit::point(px(10.), px(0.)),
            Some(MouseButton::Left),
            Default::default(),
        );
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        let line = ui.debug_bounds("focus-row-drop-line").expect("preview over row or empty space");
        let rect = ui.debug_bounds(target).unwrap();
        assert_eq!(rect.center().y + px(dy), end.y);
        assert_eq!(line.size.height, px(2.));
        if dy < 0. {
            assert_eq!(line.top(), rect.top());
        } else {
            assert_eq!(line.bottom(), rect.bottom());
        }
        // Release on the other half of the same row without a final
        // dragover. The visible line must win on both sides of the midpoint.
        let release = if dy.abs() == 10. {
            rect.center() + gpui_kit::point(px(0.), px(-dy))
        } else {
            end
        };
        ui.simulate_mouse_up(release, MouseButton::Left, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("focus-row-drop-line").is_none());
        ui.read(|cx| {
            assert_eq!(ws.read(cx).resolved_focus_session_order(), expected);
            assert_eq!(ws.read(cx).focused_session_id, "b");
        });
    }
}
