//! Electron SftpTabBar scrolls on activation, but leaves a manually scrolled
//! strip alone on subsequent paints. Keyboard traversal must reveal its target
//! even when it has not activated the tab yet.
use super::*;

pub(super) fn strip(element: Div, pane: &SftpPaneState, cx: &mut App) -> Div {
    let state = pane.strip.clone();
    let active = pane.active_tab_id.clone();
    let index = pane.tabs.iter().position(|t| t.id == active);
    // Let GPUI reveal a newly selected item before prepainting its children.
    // Otherwise the fade updates a frame before the actual tabs and hitboxes.
    let active_changed = *state.active.borrow() != active;
    let previous = state.handle.offset();
    if let Some(i) = index.filter(|_| active_changed) {
        state.handle.scroll_to_item(i);
    }
    let handles: Vec<_> = pane
        .tabs
        .iter()
        .map(|t| {
            t.tab_focus
                .get_or_init(|| cx.focus_handle().tab_stop(true))
                .clone()
        })
        .collect();
    element.on_children_prepainted(move |_, w, cx| {
        let focused = handles.iter().position(|h| h.contains_focused(w, cx));
        let focus_changed = state.focused.replace(focused) != focused;
        let target = if active_changed {
            state.active.replace(active.clone());
            index
        } else if focus_changed {
            focused
        } else {
            None
        };
        let scroll = &state.handle;
        let Some(mut tab) = target.and_then(|i| scroll.bounds_for_item(i)) else {
            return;
        };
        let viewport = scroll.bounds();
        let offset = scroll.offset();
        // GPUI does minimal scrolling. Match the 8px contextual margin from
        // SftpTabBar only if the tab was clipped before activation.
        let origin = if active_changed { previous } else { offset };
        tab.origin += origin;
        let dx = if tab.left() < viewport.left() {
            viewport.left() - tab.left() + px(8.)
        } else if tab.right() > viewport.right() {
            viewport.right() - tab.right() - px(8.)
        } else {
            return;
        };
        let next = (origin.x + dx).clamp(-scroll.max_offset().x, px(0.));
        if next != offset.x {
            scroll.set_offset(point(next, offset.y));
            w.request_animation_frame();
        }
    })
}

fn fade_edges(handle: &ScrollHandle) -> [(bool, Bounds<Pixels>, f32); 2] {
    let viewport = handle.bounds();
    let left = -handle.offset().x;
    let right = handle.max_offset().x - left;
    let width = px(24.).min(viewport.size.width);
    let mask = |x| Bounds::new(point(x, viewport.top()), size(width, viewport.size.height));
    [
        (left > px(0.), mask(viewport.left()), 90.),
        (right > px(1.), mask(viewport.right() - width), 270.),
    ]
}

pub(super) fn fades(pane: &SftpPaneState, background: Hsla) -> impl IntoElement {
    let handle = pane.strip.handle.clone();
    canvas(
        |_, _, _| {},
        move |_, _, w, _| {
            for (show, bounds, angle) in fade_edges(&handle) {
                if show {
                    let fade = linear_gradient(
                        angle,
                        linear_color_stop(background.alpha(0.9), 0.),
                        linear_color_stop(background.alpha(0.), 1.),
                    );
                    w.paint_quad(fill(bounds, fade));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
