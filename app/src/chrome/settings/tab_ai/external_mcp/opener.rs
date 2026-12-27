use super::*;

// Radix disables pointer events behind a dialog. Chromium keeps :hover from
// the opening click until the pointer moves or the viewport changes.
impl SettingsWindowView {
    pub(in crate::chrome::settings) fn tool_opener(
        &self,
        id: &'static str,
        label: &'static str,
        focus: &FocusHandle,
        cx: &mut Context<Self>,
        open: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> NcButton {
        let ui = to_ui_tokens(&self.tokens(cx));
        let hovered = self.mcp_focus.hover.is_some_and(|(key, _, _)| key == id);
        NcButton::new(id, &ui)
            .track_focus(focus)
            .size(NcButtonSize::Sm)
            .font_size(px(14.))
            .variant(NcButtonVariant::Outline)
            .active(hovered)
            .when(hovered, |button| {
                button.text_colors(ui.accent_foreground, ui.accent_foreground)
            })
            .accessibility_label(label)
            .label(label)
            .on_click(cx.listener(move |view, event, w, cx| {
                view.mcp_focus.hover = matches!(event, ClickEvent::Mouse(_))
                    .then(|| (id, w.mouse_position(), w.viewport_size()));
                open(view, w, cx);
            }))
    }

    pub(in crate::chrome::settings) fn tool_hover_guard(
        &mut self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (_, origin, size) = self.mcp_focus.hover?;
        if (self.state.mcp_dialog.is_none() && !self.state.ai_privacy_open)
            || w.viewport_size() != size
            || w.mouse_position() != origin
        {
            self.mcp_focus.hover = None;
            return None;
        }
        let view = cx.weak_entity();
        Some(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() && event.position != origin {
                            let _ = view.update(cx, |v, cx| {
                                if v.mcp_focus.hover.take().is_some() {
                                    cx.notify();
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
}
