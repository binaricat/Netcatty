use super::*;

/// Frameless editor controls (EditorWindowPage.tsx:35-85). The host reads
/// maximized state on each render, including native resize events.
pub fn render_editor_window_controls<V: 'static>(
    tokens: &NetcattyTokens,
    is_mac: bool,
    is_maximized: bool,
    on_control: impl Fn(&mut V, EditorWindowControlAction, &mut Window, &mut Context<V>)
    + Clone
    + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use EditorWindowControlAction::*;
    let row = div().id("editor-window-controls");
    if is_mac {
        return row;
    }
    let foreground = tokens.foreground;
    let muted = tokens.muted;
    let close_hover = tokens.destructive.alpha(0.20);
    let button = |id: &'static str, label: &'static str, action, area, icon, icon_size| {
        let dispatch = on_control.clone();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label)
            .focusable()
            .tab_index(0)
            .focus_visible(move |s| s.bg(muted).text_color(foreground))
            .window_control_area(area)
            .h(px(EDITOR_WINDOW_HEADER_HEIGHT))
            .w(px(44.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .map(|button| {
                if action == CloseWindow {
                    button
                        .text_color(foreground)
                        .opacity(0.8)
                        .hover(move |s| s.bg(close_hover).opacity(1.0))
                } else {
                    button
                        .text_color(tokens.muted_foreground)
                        .hover(move |s| s.bg(muted).text_color(foreground))
                }
            })
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                dispatch(view, action, window, cx);
            }))
            .child(
                div()
                    .debug_selector(move || label.into())
                    .size(px(icon_size))
                    .child(Icon::new(icon).size(px(icon_size))),
            )
    };

    let (label, icon, width) = if is_maximized {
        ("Restore", IconName::Copy, 14.)
    } else {
        ("Maximize", IconName::Square, 13.)
    };
    row.ml_auto()
        .h(px(EDITOR_WINDOW_HEADER_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .child(button(
            "editor-win-btn-minimize",
            "Minimize",
            Minimize,
            WindowControlArea::Min,
            IconName::Minus,
            15.,
        ))
        .child(button(
            "editor-win-btn-maximize",
            label,
            ToggleMaximize,
            WindowControlArea::Max,
            icon,
            width,
        ))
        .child(button(
            "editor-win-btn-close",
            "Close",
            CloseWindow,
            WindowControlArea::Close,
            IconName::X,
            16.,
        ))
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
