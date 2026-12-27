use super::*;

/// Official `ToolCallGroup.tsx` collapsible container (`"Tools used: N"`).
pub fn ai_tool_call_group(
    id: impl Into<ElementId>,
    tool_count: usize,
    labels: netcatty_ui::i18n::Messages,
    expanded: bool,
    on_toggle: Option<ClickHandler>,
    cards: Vec<AnyElement>,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    let base_id: ElementId = id.into();
    let debug = base_id.to_string();
    let label = labels.format("ai.chat.usedTools", &[("n", &tool_count.to_string())]);

    let mut header = div()
        .id((base_id.clone(), "hdr"))
        .debug_selector(move || format!("{debug}-toggle"))
        .w_full()
        .min_w_0()
        .px(px(12.0))
        .py(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(t.muted.alpha(0.20)))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.muted_foreground.alpha(0.70))
        .child(
            Icon::new(if expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .size(px(12.0))
            .text_color(t.muted_foreground.alpha(0.50)),
        )
        .child(label);
    if let Some(cb) = on_toggle {
        header = header.on_click(move |ev, window, cx| cb(ev, window, cx));
    }

    div()
        .id(base_id.clone())
        .w_full()
        .min_w_0()
        .rounded(px(6.0))
        .border_1()
        .border_color(t.border.alpha(0.20))
        .bg(t.muted.alpha(0.05))
        .overflow_hidden()
        .child(
            Collapsible::new()
                .motion_id((base_id, "group"))
                .open(expanded)
                .child(header)
                .content(
                    div()
                        .w_full()
                        .min_w_0()
                        .border_t_1()
                        .border_color(t.border.alpha(0.20))
                        .p(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .children(cards),
                ),
        )
        .into_any_element()
}

/// Official `ChatMessageList.tsx:886-898` assistant turn error banner.
pub fn ai_error_banner(
    message: impl Into<SharedString>,
    retry_hint: Option<SharedString>,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    div()
        .debug_selector(|| "ai-error-banner".to_string())
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(t.destructive.alpha(0.20))
        .bg(t.destructive.alpha(0.10))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(8.0))
        .child(
            div()
                .debug_selector(|| "ai-error-icon".into())
                .mt(px(2.0))
                .flex_shrink_0()
                .child(
                    Icon::new(IconName::CircleAlert)
                        .size(px(16.0))
                        .text_color(t.destructive),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .debug_selector(|| "ai-error-text".into())
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.destructive)
                        .child(message.into()),
                )
                .when_some(retry_hint, |this, hint| {
                    this.child(
                        div()
                            .debug_selector(|| "ai-error-retry-hint".to_string())
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(t.muted_foreground)
                            .child(hint),
                    )
                }),
        )
        .into_any_element()
}
