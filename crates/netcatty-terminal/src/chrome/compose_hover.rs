//! Color and opacity transitions used by the original compose bar controls.
use gpui_kit::*;
#[derive(IntoElement)]
pub(super) struct ComposeHover {
    id: ElementId,
    control: Stateful<Div>,
    foreground: (Hsla, Hsla),
    background: (Hsla, Hsla),
}
impl ComposeHover {
    pub fn new(
        id: impl Into<ElementId>,
        control: Stateful<Div>,
        foreground: (Hsla, Hsla),
        background: (Hsla, Hsla),
    ) -> Self {
        Self {
            id: id.into(),
            control,
            foreground,
            background,
        }
    }
}
impl RenderOnce for ComposeHover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (control, amount) =
            netcatty_ui::hover::hover_progress(self.id, self.control, window, cx);
        let mix = crate::themes::mix_srgb_hsla;
        control
            .text_color(mix(self.foreground.1, self.foreground.0, amount))
            .bg(mix(self.background.1, self.background.0, amount))
    }
}
