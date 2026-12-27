use super::*;

/// MultilinePasteConfirmDialog.tsx keeps the original summary as the user edits.
pub(super) fn body<F>(
    messages: netcatty_ui::i18n::Messages,
    text: &str,
    line_count: usize,
    char_count: usize,
    textarea: Option<&Entity<TextareaState>>,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let summary = messages.format(
        "terminal.pasteConfirm.summary",
        &[
            ("lines", &line_count.to_string()),
            ("chars", &char_count.to_string()),
        ],
    );
    let height = (line_count as f32 * 16.0 + 22.0).clamp(128.0, 256.0);
    let preview = div()
        .debug_selector(|| "terminal-paste-preview".into())
        .w_full()
        .h(px(height))
        .p(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.border.opacity(0.75))
        .bg(colors.surface_bg)
        .overflow_hidden()
        .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
        .text_xs()
        .text_color(colors.surface_fg)
        .child(match textarea {
            Some(ta) => Textarea::new(ta)
                .appearance(false)
                .h(px(height - 22.))
                .into_any_element(),
            None => SharedString::from(text.to_owned()).into_any_element(),
        });
    let on_close = on_action.clone();
    let on_cancel = on_action.clone();
    let on_lines = on_action.clone();
    let hover_bg = colors.toolbar_btn_hover;
    let close = div()
        .id("terminal-paste-close")
        .debug_selector(|| "terminal-paste-close".into())
        .role(gpui_kit::Role::Button)
        .aria_label(messages.text("common.close"))
        .focusable()
        .tab_index(0)
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(colors.muted_fg)
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_close(TerminalChromeAction::DismissPrompt, window, cx);
        })
        .child(Icon::new(IconName::X).size(px(16.0)));
    // Never commit terminal input on mouse-down. Dragging away must cancel the click.
    let label = messages.text("terminal.pasteConfirm.send");
    let send = div()
        .id(SharedString::from(format!("connection-action-{label}")))
        .debug_selector(move || format!("connection-action-{label}"))
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .focusable()
        .tab_index(0)
        .h(px(28.0))
        .px(px(12.0))
        .rounded(px(6.0))
        .bg(colors.accent)
        .text_color(hex_rgb(0xffffff))
        .text_xs()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_action(
                TerminalChromeAction::ConfirmMultilinePasteEdited,
                window,
                cx,
            );
        })
        .child(label);
    div()
        .p(px(24.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.surface_fg)
                .child(messages.text("terminal.pasteConfirm.title"))
                .child(close),
        )
        .child(
            div()
                .text_sm()
                .text_color(colors.muted_fg)
                .child(SharedString::from(summary)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_fg)
                        .child(messages.text("terminal.pasteConfirm.preview")),
                )
                .child(preview),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(render_ghost_small_btn(
                    messages.text("terminal.pasteConfirm.cancel"),
                    colors,
                    move |window, cx| on_cancel(TerminalChromeAction::DismissPrompt, window, cx),
                ))
                .child(render_outline_small_btn(
                    messages.text("terminal.pasteConfirm.sendLineByLine"),
                    colors,
                    move |window, cx| {
                        on_lines(
                            TerminalChromeAction::ConfirmMultilinePasteLineByLine,
                            window,
                            cx,
                        )
                    },
                ))
                .child(send),
        )
        .into_any_element()
}
