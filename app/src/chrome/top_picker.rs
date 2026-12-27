//! Window-relative geometry and pointer handling shared by the two top selectors.
use gpui_kit::*;
use netcatty_ui::prelude::UiTokens;

pub(super) fn list_max_height(window: &Window) -> Pixels {
    (window.viewport_size().height - px(224.)).clamp(px(0.), px(360.))
}

pub(super) fn panel(id: &'static str, title: &'static str, t: UiTokens) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Dialog)
        .aria_label(title)
        .occlude()
        .w_full()
        .max_w(px(672.))
        .max_h(px(520.))
        .flex()
        .flex_col()
        .rounded(px(12.))
        .border_1()
        .border_color(t.border)
        .bg(t.background)
        .text_color(t.foreground)
        .shadow_2xl()
        .overflow_hidden()
}

pub(super) fn frame(
    panel: impl IntoElement,
    dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .absolute()
        .inset_0()
        .pt(px(56.))
        .px(px(16.))
        .flex()
        .items_start()
        .justify_center()
        // Behind the occluding panel and any menu it opens. A press outside dismisses
        // without consuming the event that activates the original control underneath.
        .child(div().absolute().inset_0().on_any_mouse_down(dismiss))
        .child(panel)
}
