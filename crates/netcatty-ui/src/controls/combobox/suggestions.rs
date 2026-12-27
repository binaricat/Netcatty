use super::*;

impl NcCombobox {
    /// Keep focus on the text input while choosing a suggestion.
    pub fn suggestions(mut self, label: impl Into<SharedString>) -> Self {
        self.suggestion_label = Some(label.into());
        self
    }
}

pub(super) fn label_chevron(button: Stateful<Div>, label: SharedString) -> Stateful<Div> {
    button
        .role(Role::Button)
        .aria_label(label.clone())
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx)
        })
}

pub(super) fn bind_option(
    row: Stateful<Div>,
    suggestion: bool,
    value: SharedString,
    select: Option<ValueHandler<SharedString>>,
    open: Option<ValueHandler<bool>>,
) -> Stateful<Div> {
    let choose = move |window: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        if let Some(cb) = &select {
            cb(value.clone(), window, cx);
        }
        if let Some(cb) = &open {
            cb(false, window, cx);
        }
    };
    if suggestion {
        row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.prevent_default();
            choose(window, cx);
        })
    } else {
        row.on_click(move |_, window, cx| choose(window, cx))
    }
}
