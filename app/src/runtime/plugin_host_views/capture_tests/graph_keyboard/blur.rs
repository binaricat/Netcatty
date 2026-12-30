//! Move activation to another headless GPUI window. This drives the normal
//! window-deactivation path; no direct pointercancel and no OS-level input.
use super::*;
use gpui_kit::{MouseDownEvent, MouseUpEvent};

struct Other;
impl Render for Other {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn activate(app: &mut HeadlessAppContext, window: AnyWindowHandle) {
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    app.run_until_parked();
    app.update_window(window, |_, w, _| assert!(w.is_window_active()))
        .unwrap();
}

// Locate a node disc well away from its neighbours. The graph runs its own
// spring simulation after a node drag; cancellation stops following the mouse,
// not the physics. Reacquire the current centre before clicking again.
pub(super) fn disc(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    x: i32,
    y: i32,
    radius: i32,
) -> Option<(f32, f32)> {
    let img = app.capture_screenshot(window).unwrap();
    let (mut n, mut sx, mut sy) = (0, 0, 0);
    for py in 2 * (y - radius)..2 * (y + radius) {
        for px in 2 * (x - radius)..2 * (x + radius) {
            let [r, g, b, _] = img.get_pixel(px as u32, py as u32).0;
            if r.saturating_sub(g) > 50 && r.saturating_sub(b) > 40 {
                n += 1;
                sx += px;
                sy += py;
            }
        }
    }
    (n > 600).then(|| (sx as f32 / (2 * n) as f32, sy as f32 / (2 * n) as f32))
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    let other: AnyWindowHandle = app
        .open_window(size(px(80.), px(80.)), |_, cx| cx.new(|_| Other))
        .unwrap()
        .into();
    activate(app, window);
    let check = |app: &mut HeadlessAppContext, trace: &str| {
        settle(app, window, view, "text", &trace);
        app.update_window(window, |_, w, _| assert!(w.captured_hitbox().is_none()))
            .unwrap();
        eprintln!("graph callbacks {trace}, capture released");
    };
    let down = |app: &mut HeadlessAppContext, x, y| {
        let position = point(px(x), px(y));
        send(
            app,
            window,
            MouseMoveEvent {
                position,
                ..Default::default()
            },
        );
        send(
            app,
            window,
            MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            },
        );
        app.update_window(window, |_, w, _| assert!(w.captured_hitbox().is_some()))
            .unwrap();
    };
    let drag = |app: &mut HeadlessAppContext, x, y| {
        send(
            app,
            window,
            MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
        );
    };
    let blur = |app: &mut HeadlessAppContext, trace: &str, x, y| {
        app.update_window(window, |_, w, _| {
            assert!(w.is_window_active() && w.captured_hitbox().is_some())
        })
        .unwrap();
        activate(app, other);
        app.update_window(window, |_, w, _| {
            assert!(!w.is_window_active());
            assert!(
                w.captured_hitbox().is_none(),
                "retained capture after window deactivation"
            );
        })
        .unwrap();
        activate(app, window);
        // A stale move and release may arrive after the app becomes active.
        drag(app, x, y);
        send(
            app,
            window,
            MouseUpEvent {
                position: point(px(x), px(y)),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            },
        );
        send(
            app,
            window,
            MouseMoveEvent {
                position: point(px(4.), px(140.)),
                ..Default::default()
            },
        );
        check(app, trace);
    };
    press(app, window, MouseButton::Left, 411., 214.);
    check(app, "sA sB");
    // Cancel an actual pan. Keep the already rendered offset (+35, +20),
    // ignore the much larger stale movement and do not deselect B.
    down(app, 320., 170.);
    drag(app, 355., 190.);
    settle(app, window, view, "text", "sA sB");
    assert!(disc(app, window, 317, 123, 18).is_some());
    blur(app, "sA sB", 520., 300.);
    assert!(disc(app, window, 317, 123, 18).is_some());
    snapshot(app, "pan-blur");

    // Deactivating with a pressed node must swallow a late release even
    // at the exact same position. A fresh click there must work normally.
    down(app, 264., 285.);
    settle(app, window, view, "text", "sA sB");
    blur(app, "sA sB", 264., 285.);
    press(app, window, MouseButton::Left, 264., 285.);
    check(app, "sA sB sC");

    down(app, 317., 123.);
    drag(app, 374., 86.);
    settle(app, window, view, "text", "sA sB sC");
    assert!(
        disc(app, window, 374, 86, 18).is_some(),
        "node did not follow drag"
    );
    snapshot(app, "drag-before-blur");
    blur(app, "sA sB sC", 572., 300.);
    assert!(
        disc(app, window, 572, 300, 24).is_none(),
        "drag continued after reactivation"
    );
    snapshot(app, "drag-blur");
    let (bx, by) = disc(app, window, 446, 234, 60).expect("B after drag");
    press(app, window, MouseButton::Left, bx, by);
    check(app, "sA sB sC sB");
    let (ax, ay) = disc(app, window, 374, 86, 70).expect("A after drag");
    eprintln!("graph reselect B ({bx},{by}), A ({ax},{ay})");
    press(app, window, MouseButton::Left, ax, ay);
    check(app, "sA sB sC sB sA");
    snapshot(app, "reselected");
    app.update_window(other, |_, w, _| w.remove_window())
        .unwrap();
    app.run_until_parked();
}
