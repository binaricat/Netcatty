use gpui_kit::*;
use netcatty_forms::NcMultilineTextarea;

/// Keep the grip outside the editor so it never captures text selection.
pub(super) fn resizable(
    key: SharedString,
    selector: &'static str,
    area: NcMultilineTextarea,
    min: f32,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (height, grip) = netcatty_forms::textarea_resize_grip(key, selector, min, color, window, cx);
    div()
        .relative()
        .w_full()
        .h(px(height))
        .flex_none()
        .child(area.h(height).font_size(12.).padding_x(2.).padding_y(0.))
        .child(grip)
        .into_any_element()
}
