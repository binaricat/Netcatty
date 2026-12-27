use gpui_kit::*;
use std::{cell::Cell, rc::Rc};

/// Keep the grip outside the editor so it never captures text selection.
pub fn textarea_resize_grip(
    key: SharedString,
    selector: &'static str,
    min: f32,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> (f32, AnyElement) {
    let size = window
        .use_keyed_state(key, cx, |_, _| {
            Rc::new(Cell::new((min, None::<(Pixels, f32)>)))
        })
        .read(cx)
        .clone();
    let height = size.get().0;
    let grip = canvas(
        |b, w, _| w.insert_hitbox(b, HitboxBehavior::Normal),
        move |b, hitbox, w, _| {
            for inset in [3., 6.] {
                let mut stroke = PathBuilder::stroke(px(0.8));
                stroke.move_to(point(b.right() - px(inset), b.bottom()));
                stroke.line_to(point(b.right(), b.bottom() - px(inset)));
                if let Ok(line) = stroke.build() {
                    w.paint_path(line, color);
                }
            }
            let id = hitbox.id;
            let start = size.clone();
            w.on_mouse_event(move |ev: &MouseDownEvent, phase, w, cx| {
                if phase.bubble() && ev.button == MouseButton::Left && id.is_hovered(w) {
                    w.prevent_default();
                    w.capture_pointer(id);
                    start.set((height, Some((ev.position.y, height))));
                    cx.stop_propagation();
                }
            });
            let moving = size.clone();
            w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                if !phase.capture() {
                    return;
                }
                let (_, drag) = moving.get();
                if let Some((origin, initial)) = drag {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        moving.set(((initial + (ev.position.y - origin).as_f32()).max(min), drag));
                        w.refresh();
                        cx.stop_propagation();
                    } else {
                        moving.set((moving.get().0, None));
                        w.release_pointer();
                    }
                }
            });
            w.on_mouse_event(move |ev: &MouseUpEvent, phase, w, cx| {
                if phase.capture() && ev.button == MouseButton::Left && size.get().1.is_some() {
                    size.set((size.get().0, None));
                    w.release_pointer();
                    cx.stop_propagation();
                }
            });
        },
    );
    (
        height,
        div()
            .absolute()
            .right(px(3.))
            .bottom(px(3.))
            .size(px(10.))
            .cursor_row_resize()
            .debug_selector(move || selector.into())
            .child(grip.size_full())
            .into_any_element(),
    )
}
