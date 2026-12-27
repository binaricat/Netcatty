//! Mouse equivalent of the up/down keys on Electron number inputs.
use super::*;
use std::time::Duration;
use std::{cell::Cell, rc::Rc};

pub(super) fn buttons(
    id: &'static str,
    ui: &UiTokens,
    focus: FocusHandle,
    window: &mut Window,
    cx: &mut App,
    step: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let focused = focus.is_focused(window);
    // Hold the task only for the mounted input. In particular, closing the
    // HTTP dialog must not leave anything running against the same registry key.
    let repeat = window.use_keyed_state(SharedString::from(format!("{id}-repeat")), cx, |_, _| {
        None::<(Task<()>, Rc<Cell<bool>>)>
    });
    let release = repeat.clone();
    let monitor = repeat.clone();
    let guard = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let release = release.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && e.button == MouseButton::Left && release.read(cx).is_some() {
                    release.update(cx, |task, _| *task = None);
                }
            });
            let moved = monitor.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if !phase.capture() {
                    return;
                }
                if let Some((_, direction)) = moved.read(cx) {
                    if e.pressed_button == Some(MouseButton::Left) {
                        // Chromium captures the drag, even outside the spin button.
                        direction.set(e.position.y < bounds.center().y);
                    } else {
                        moved.update(cx, |task, _| *task = None);
                    }
                }
            });
        },
    )
    .absolute()
    .inset_0();
    let mut column = div()
        .id(SharedString::from(format!("{id}-stepper")))
        .flex()
        .flex_col()
        .relative()
        .child(guard)
        .flex_shrink_0()
        .w(px(15.))
        .h(px(20.))
        .bg(ui.muted)
        .rounded(px(3.))
        .when(!focused, |col| {
            col.opacity(0.).group_hover(id, |col| col.opacity(1.))
        });
    for (up, icon, suffix) in [
        (true, IconName::ChevronUp, "up"),
        (false, IconName::ChevronDown, "down"),
    ] {
        let step = step.clone();
        let repeat = repeat.clone();
        let focus = focus.clone();
        let hover = ui.border;
        column = column.child(
            div()
                .id(suffix)
                .debug_selector(move || format!("{id}-{suffix}"))
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .min_h_0()
                .hover(move |el| el.bg(hover))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    step(up, w, cx);
                    let focus = focus.clone();
                    let step = step.clone();
                    let executor = cx.background_executor().clone();
                    let direction = Rc::new(Cell::new(up));
                    let current = direction.clone();
                    let task = w.spawn(cx, async move |cx| {
                        executor.timer(Duration::from_millis(500)).await;
                        while cx
                            .update(|w, cx| {
                                if !w.is_window_active() || !focus.is_focused(w) {
                                    return false;
                                }
                                step(current.get(), w, cx);
                                true
                            })
                            .unwrap_or(false)
                        {
                            executor.timer(Duration::from_millis(50)).await;
                        }
                    });
                    repeat.update(cx, |slot, _| *slot = Some((task, direction)));
                    cx.stop_propagation();
                    w.prevent_default();
                })
                .child(Icon::new(icon).size(px(10.)).text_color(ui.foreground)),
        );
    }
    column
}
