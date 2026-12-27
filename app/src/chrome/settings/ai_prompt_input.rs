//! Shared five-row editor for the two local prompt settings.
use super::*;
use gpui_kit::component::input::{Textarea, TextareaState};

pub(super) fn textarea(
    input: &Entity<TextareaState>,
    label: &'static str,
    mono: bool,
    ui: &netcatty_ui::tokens::UiTokens,
) -> Div {
    div()
        .size_full()
        .border_1()
        .border_color(ui.input)
        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
        .bg(ui.background)
        .text_color(ui.foreground)
        // GPUI's medium multiline editor adds 10px horizontal and 8px
        // vertical inset inside the text viewport even without appearance.
        .px(px(2.))
        .when(mono, |d| {
            d.font_family(if cfg!(target_os = "macos") {
                "Menlo"
            } else {
                MONO_FONT_FAMILY
            })
        })
        .child(
            Textarea::new(input)
                .aria_label(label)
                .appearance(false)
                .bordered(false)
                .h(relative(1.))
                .text_size(px(14.))
                .line_height(px(20.)),
        )
}

pub(super) fn grip(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for length in [4., 7.] {
                let mut path = PathBuilder::stroke(px(1.));
                path.move_to(point(
                    bounds.right() - px(2. + length),
                    bounds.bottom() - px(2.),
                ));
                path.line_to(point(
                    bounds.right() - px(2.),
                    bounds.bottom() - px(2. + length),
                ));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size_full()
}
