use super::*;

// ---------------------------------------------------------------------------
// 5. Theme & Font Live Preview
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub fn render_theme_font_panel<V: 'static>(
    tokens: &NetcattyTokens,
    state: &ThemeFontPanelState,
    on_action: impl Fn(&mut V, SidePanelAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;

    let active_swatch = state
        .themes
        .iter()
        .find(|t| t.id == state.selected_theme_id)
        .or_else(|| state.themes.first());

    let on_follow = on_action.clone();
    let on_dec = on_action.clone();
    let on_inc = on_action.clone();

    let theme_rows: Vec<AnyElement> = state
        .themes
        .iter()
        .enumerate()
        .map(|(idx, theme)| {
            let selected = !state.follow_app_theme && state.selected_theme_id == theme.id;
            let theme_id = theme.id.clone();
            let on_pick = on_action.clone();
            let swatch_bg: Hsla = rgb(theme.bg_hex).into();
            let swatch_green: Hsla = rgb(theme.green_hex).into();
            let swatch_blue: Hsla = rgb(theme.blue_hex).into();
            let swatch_yellow: Hsla = rgb(theme.yellow_hex).into();

            div()
                .id(("sp-theme-swatch", idx))
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(if selected {
                    tokens.primary
                } else {
                    tokens.border.alpha(0.45)
                })
                .bg(if selected {
                    tokens.primary.alpha(0.10)
                } else {
                    tokens.card
                })
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_pick(
                        view,
                        SidePanelAction::ThemeSelect(theme_id.clone()),
                        window,
                        cx,
                    );
                }))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(34.0))
                        .h(px(22.0))
                        .flex_shrink_0()
                        .rounded(px(4.0))
                        .bg(swatch_bg)
                        .border_1()
                        .border_color(tokens.border.alpha(0.5))
                        .px(px(4.0))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(2.5))
                        .child(
                            div()
                                .h(px(2.0))
                                .w(px(12.0))
                                .rounded(px(1.0))
                                .bg(swatch_green),
                        )
                        .child(
                            div()
                                .h(px(2.0))
                                .w(px(18.0))
                                .rounded(px(1.0))
                                .bg(swatch_blue),
                        )
                        .child(
                            div()
                                .h(px(2.0))
                                .w(px(8.0))
                                .rounded(px(1.0))
                                .bg(swatch_yellow),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .truncate()
                                .child(theme.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(muted)
                                .child(if theme.is_dark { "Dark" } else { "Light" }),
                        ),
                )
                .when(selected, |el| {
                    el.child(
                        Icon::new(IconName::Check)
                            .size(px(13.0))
                            .text_color(tokens.primary),
                    )
                })
                .into_any_element()
        })
        .collect();

    let font_pills: Vec<AnyElement> = state
        .available_fonts
        .iter()
        .enumerate()
        .map(|(idx, font)| {
            let selected = state.font_family == *font;
            let font_name = font.clone();
            let on_font = on_action.clone();
            div()
                .id(("sp-font-pill", idx))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if selected {
                    tokens.primary
                } else {
                    tokens.border.alpha(0.45)
                })
                .bg(if selected {
                    tokens.primary.alpha(0.14)
                } else {
                    tokens.secondary
                })
                .cursor_pointer()
                .text_size(px(11.0))
                .text_color(if selected { tokens.primary } else { fg })
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_font(
                        view,
                        SidePanelAction::ThemeSelectFont(font_name.clone()),
                        window,
                        cx,
                    );
                }))
                .child(font.clone())
                .into_any_element()
        })
        .collect();

    let (prev_bg, prev_fg, prev_green, prev_blue) = if state.follow_app_theme {
        (
            tokens.terminal_bg,
            tokens.terminal_fg,
            tokens.terminal_prompt_user,
            tokens.terminal_prompt_path,
        )
    } else if let Some(sw) = active_swatch {
        (
            rgb(sw.bg_hex).into(),
            rgb(sw.fg_hex).into(),
            rgb(sw.green_hex).into(),
            rgb(sw.blue_hex).into(),
        )
    } else {
        (
            tokens.terminal_bg,
            tokens.terminal_fg,
            tokens.terminal_prompt_user,
            tokens.terminal_prompt_path,
        )
    };

    div()
        .id("sp-theme-root")
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .when_some(
            render_status_strip(tokens, state.status_notice.as_deref()),
            |el, strip| el.child(strip),
        )
        .child(
            div()
                .id("sp-theme-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .p(px(10.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                // Live terminal preview box
                .child(
                    div()
                        .w_full()
                        .p(px(10.0))
                        .rounded(px(6.0))
                        .bg(prev_bg)
                        .border_1()
                        .border_color(tokens.border.alpha(0.6))
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(state.font_size.clamp(11.0, 16.0)))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .child(div().text_color(prev_green).child("user@host"))
                                .child(div().text_color(prev_fg).child(":"))
                                .child(div().text_color(prev_blue).child("~/workspace"))
                                .child(div().text_color(prev_fg).child("$ echo 'preview'")),
                        )
                        .child(
                            div()
                                .text_color(prev_fg.alpha(0.85))
                                .child("AaBbCc 0123456789 -> != == [] {}"),
                        ),
                )
                // Follow app theme toggle
                .child(
                    div()
                        .id("sp-theme-follow-app")
                        .w_full()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(tokens.card)
                        .border_1()
                        .border_color(tokens.border.alpha(0.5))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_follow(view, SidePanelAction::ThemeToggleFollowApp, window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    Icon::new(IconName::Sparkles)
                                        .size(px(13.0))
                                        .text_color(tokens.primary),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .child("Follow App Theme"),
                                ),
                        )
                        .child(
                            div()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(99.0))
                                .bg(if state.follow_app_theme {
                                    tokens.primary.alpha(0.18)
                                } else {
                                    tokens.secondary
                                })
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if state.follow_app_theme {
                                    tokens.primary
                                } else {
                                    muted
                                })
                                .child(if state.follow_app_theme { "ON" } else { "OFF" }),
                        ),
                )
                // Font size stepper + family picker
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(muted)
                                        .child(Icon::new(IconName::Type).size(px(12.0)))
                                        .child("Font & Size"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id("sp-font-minus")
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(4.0))
                                                .bg(tokens.secondary)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_color(fg)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        on_dec(
                                                            view,
                                                            SidePanelAction::ThemeFontSizeDelta(
                                                                -1.0,
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(Icon::new(IconName::Minus).size(px(11.0))),
                                        )
                                        .child(
                                            div()
                                                .w(px(36.0))
                                                .text_center()
                                                .font_family(MONO_FONT_FAMILY)
                                                .text_size(px(11.0))
                                                .text_color(fg)
                                                .child(format!("{:.0}px", state.font_size)),
                                        )
                                        .child(
                                            div()
                                                .id("sp-font-plus")
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(4.0))
                                                .bg(tokens.secondary)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_color(fg)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        on_inc(
                                                            view,
                                                            SidePanelAction::ThemeFontSizeDelta(
                                                                1.0,
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(Icon::new(IconName::Plus).size(px(11.0))),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(5.0))
                                .children(font_pills),
                        ),
                )
                // Terminal theme swatches
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child(Icon::new(IconName::Palette).size(px(12.0)))
                                .child("Terminal Themes"),
                        )
                        .children(theme_rows),
                ),
        )
        .into_any_element()
}
