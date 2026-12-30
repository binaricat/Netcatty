use super::super::*;
use gpui_kit::base::text::editor_host::{BlockNode, Caret};

// MDXEditor gives task lists a 2.4px inset and a 28px marker column.
// gpui-base reserves 0.9375rem plus 0.5rem for its built-in marker.
pub(super) fn list(node: &BlockNode, rem: Pixels) -> Option<(BlockNode, Pixels)> {
    let BlockNode::List { children, .. } = node else {
        return None;
    };
    if !children.iter().any(|item| {
        matches!(
            item,
            BlockNode::ListItem {
                checked: Some(_),
                ..
            }
        )
    }) {
        return None;
    }
    let mut display = node.clone();
    if let BlockNode::List { children, .. } = &mut display {
        // Let the overlay draw checked state. The native checked marker
        // would also mute the text and request a second checkmark image.
        for item in children {
            if let BlockNode::ListItem {
                checked: Some(value),
                ..
            } = item
            {
                *value = false;
            }
        }
    }
    Some((display, (px(30.4) - rem * 1.4375).max(px(0.))))
}

// This canvas follows the editor in prepaint order. Use its mounted leaves
// directly so images, wrapping and scrolling cannot shift the overlay.
pub(super) fn decorations(state: Entity<BlockEditorState>, ui: UiTokens) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            let mut layers = Vec::new();
            let mut strikes = Vec::new();
            let viewport = window.viewport_size().height;
            let mut markers = Vec::new();
            state.read(cx).visit_task_layouts(|_, checked, leaf| {
                let b = leaf.bounds();
                let line = leaf.line_height();
                if line <= px(0.) || b.bottom() < px(0.) || b.top() > viewport {
                    return;
                }
                let center = point(b.left() - px(20.), b.top() + line / 2.);
                if center.y >= px(-8.) && center.y <= viewport + px(8.) {
                    markers.push((center, checked));
                }
                if !checked {
                    return;
                }
                let mut y = center.y;
                if y < px(0.) {
                    y += line * (-y / line).ceil();
                }
                while y < b.bottom() && y <= viewport {
                    let end = leaf.index_for_position(point(b.right(), y));
                    let right = leaf.position_for_caret(Caret::upstream(end)).x;
                    if right > b.left() {
                        strikes.push(Bounds::new(
                            point(b.left(), y),
                            size(right - b.left(), px(1.)),
                        ));
                    }
                    y += line;
                }
            });
            for (center, checked) in markers {
                let marker = div()
                    .size(px(16.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(ui.border)
                    .bg(ui.background)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |el| {
                        el.bg(ui.primary)
                            .border_color(ui.primary)
                            .text_color(white())
                            .child(Icon::new(IconName::Check).size(px(13.)))
                    });
                let mut layer = div()
                    .w(px(28.))
                    .h(px(16.))
                    .bg(ui.background)
                    .child(marker)
                    .into_any_element();
                layer.prepaint_as_root(
                    center - point(px(8.), px(8.)),
                    size(AvailableSpace::MinContent, AvailableSpace::MinContent),
                    window,
                    cx,
                );
                layers.push(layer);
            }
            (layers, strikes)
        },
        move |_, (layers, strikes), window, cx| {
            for mut layer in layers {
                layer.paint(window, cx);
            }
            for strike in strikes {
                window.paint_quad(fill(strike, ui.foreground));
            }
        },
    )
    .absolute()
    .inset_0()
}
