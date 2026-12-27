//! Native 1100px Fleet table. Coordinates come from the stock Electron
//! heading's 6px grip. All changes below enter through the window.
//!
//! Use the offline fleet-entry.tsx package built by the Fleet workflow in
//! scripts/plugin-baseline/gpui/capture.sh. With the same paths, clock and
//! theme, run the test binary with NETCATTY_BASELINE_FLEET=1,
//! NETCATTY_BASELINE_PLUGIN=monitor, NETCATTY_BASELINE_LOCALE=en and
//! NETCATTY_BASELINE_WIDTH=1100. Filter on --ignored original_monitor_column_drag.
use super::super::context_menu::{press, send};
use super::*;
use gpui_kit::{
    KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    point,
};

#[::core::prelude::v1::test]
#[ignore = "requires the isolated Monitor Fleet capture package and output directory"]
fn original_monitor_column_drag() {
    capture_viewport(true);
}

fn check_header(tree: &SemanticView, ids: &[Arc<str>], expected: u32, hovered: bool) -> bool {
    ids.iter().any(|id| {
        let node = tree.node(id).unwrap();
        let grip = node.children.iter().find_map(|id| {
            let child = tree.node(id).unwrap();
            (child.props["layout"]["cursor"] == "col-resize" && child.props["layout"]["width"] == 6)
                .then_some(child)
        });
        if let Some(grip) = grip {
            if find(tree, &node.children, "tooltip", "host (text)").is_none() {
                return false;
            }
            assert_eq!(
                node.props["layout"]["width"].as_f64(),
                Some(expected as f64)
            );
            let layout = &grip.props["layout"];
            assert_eq!(layout["dragOnly"], true);
            assert_eq!(layout["backgroundRgba"].is_number(), hovered);
            if hovered {
                assert!((layout["opacity"].as_f64().unwrap() - 0.6).abs() < 0.001);
            }
            return true;
        }
        check_header(tree, &node.children, expected, hovered)
    })
}

// Follow the actual first-column cells, independently of header geometry.
// The column hosts are the table's double-click targets.
fn host_widths(tree: &SemanticView, ids: &[Arc<str>], widths: &mut Vec<f64>) {
    for id in ids {
        let node = tree.node(id).unwrap();
        if node.events.iter().any(|event| event == "dblclick")
            && node.props["layout"]["width"].is_number()
            && find(tree, &node.children, "textPrefix", "api-east (").is_some()
        {
            widths.push(node.props["layout"]["width"].as_f64().unwrap());
        }
        host_widths(tree, &node.children, widths);
    }
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let left = MouseButton::Left;
    let at = |x| point(px(x), px(256.));
    let motion = |app: &mut HeadlessAppContext, x, down: bool| {
        send(
            app,
            window,
            MouseMoveEvent {
                position: at(x),
                pressed_button: down.then_some(left),
                ..Default::default()
            },
        );
    };
    let captured = |app: &mut HeadlessAppContext, expected| {
        app.update_window(window, |_, w, _| {
            assert_eq!(w.captured_hitbox().is_some(), expected)
        })
        .unwrap();
    };
    let down = |app: &mut HeadlessAppContext, x, click_count| {
        send(
            app,
            window,
            MouseDownEvent {
                position: at(x),
                button: left,
                click_count,
                ..Default::default()
            },
        );
        captured(app, true);
    };
    let up = |app: &mut HeadlessAppContext, x, click_count| {
        send(
            app,
            window,
            MouseUpEvent {
                position: at(x),
                button: left,
                click_count,
                ..Default::default()
            },
        );
        captured(app, false);
    };
    let verify = |app: &mut HeadlessAppContext, width, hovered, sorted| {
        settle(
            app,
            window,
            view,
            "text",
            if sorted {
                "↑"
            } else {
                "api-east (192.0.2.11)"
            },
        );
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            assert!(
                check_header(&tree, tree.roots(), width, hovered),
                "host header missing"
            );
            let mut widths = vec![];
            host_widths(&tree, tree.roots(), &mut widths);
            assert_eq!(
                widths,
                [width as f64],
                "first cell and header should stay aligned"
            );
            let rows = labels(&tree, tree.roots(), &mut vec![]);
            let [east, queue, desktop] = [
                "api-east (192.0.2.11)",
                "queue-west (192.0.2.12)",
                "desktop (192.0.2.13)",
            ]
            .map(|row| rows.find(row).unwrap());
            assert!(east < queue && east < desktop);
            assert_eq!(desktop < queue, sorted);
            assert_eq!(find(&tree, tree.roots(), "text", "↑").is_some(), sorted);
            eprintln!("host width={width}, hover={hovered}, sorted={sorted}");
        });
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    app.run_until_parked();
    // Let activation reach the hover listeners before entering the grip.
    motion(app, 400., false);
    verify(app, 200, false, false);
    motion(app, 502., false);
    verify(app, 200, true, false);
    snapshot(app, "column-hover");
    down(app, 502., 1);
    motion(app, 574., true);
    up(app, 574., 1);
    verify(app, 272, true, false);
    snapshot(app, "column-drag");
    // Double-click keeps the last explicit width. Only the heading sorts.
    for count in [1, 2] {
        down(app, 574., count);
        up(app, 574., count);
    }
    verify(app, 272, true, false);
    down(app, 574., 1);
    motion(app, 612., true);
    settle(app, window, view, "text", "api-east (192.0.2.11)");
    let keystroke = Keystroke::parse("escape").unwrap();
    send(
        app,
        window,
        KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        },
    );
    send(app, window, KeyUpEvent { keystroke });
    captured(app, false);
    motion(app, 650., true);
    up(app, 650., 1);
    motion(app, 340., false);
    verify(app, 310, false, false);
    snapshot(app, "column-cancel");
    press(app, window, left, 340., 256.);
    verify(app, 310, false, true);
    snapshot(app, "column-sorted");

    // The fixture closes the window now and checks the view and last tree
    // are released, including when the grip is still held.
    motion(app, 612., false);
    down(app, 612., 1);
}
