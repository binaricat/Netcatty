//! Tailwind preflight sets placeholder color to 50% currentColor. Each
//! terminal field further scales it instead of using the global muted color.
use gpui_kit::base::input::{InputBaseState, InputEditorStyle, InputModeKind};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{canvas, AppContext, Entity, Hsla, IntoElement, Styled};

pub(super) const SEARCH: f32 = 0.4;
pub(super) const COMPOSE: f32 = 0.7;

fn placeholder_color(foreground: Hsla, opacity: f32) -> Hsla {
    foreground.opacity(0.5 * opacity)
}

pub(super) fn before_input_paint<M: InputModeKind>(
    input: Entity<InputBaseState<M>>,
    foreground: Hsla,
    opacity: f32,
) -> impl IntoElement {
    canvas(
        move |_, _, cx| {
            if !input.read(cx).value().is_empty() {
                return;
            }
            let theme = cx.theme();
            let style = InputEditorStyle {
                foreground,
                muted_foreground: placeholder_color(foreground, opacity),
                background: theme
                    .highlight_theme
                    .style
                    .editor_background
                    .unwrap_or_else(|| theme.input_background()),
                caret: theme.caret,
                selection: theme.selection,
                border: theme.border,
                highlight_styles: theme.highlight_theme.clone(),
                ..Default::default()
            };
            input.update(cx, |input, _| input.set_editor_style(style));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    #[test]
    fn chromium_placeholder_opacity_preserves_each_terminal_foreground() {
        for (hex, expected) in [
            ("#d4d4d4", 0.35),
            ("#103050", 0.35),
            ("#d0905020", 0.04392157),
            ("#00bba7", 0.35),
        ] {
            let color = crate::themes::parse_hex_hsla(hex).unwrap();
            let placeholder = super::placeholder_color(color, super::COMPOSE);
            assert_eq!(
                (placeholder.h, placeholder.s, placeholder.l),
                (color.h, color.s, color.l)
            );
            let search = super::placeholder_color(color, super::SEARCH);
            assert_eq!((search.h, search.s, search.l), (color.h, color.s, color.l));
            assert!((search.a - color.a * 0.2).abs() < 0.000001);
            assert!((placeholder.a - expected).abs() < 0.000001);
        }
    }
}
