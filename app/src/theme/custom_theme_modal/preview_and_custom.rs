use super::*;

pub(super) enum TerminalPreview<'a> {
    Log { family: &'a str, size: f32 },
    Editor,
}

pub fn render_terminal_theme_preview(
    theme: &DomainTerminalTheme,
    font_family: &str,
    font_size: f32,
    border: Hsla,
) -> Div {
    render_appearance_preview(
        theme,
        TerminalPreview::Log {
            family: font_family,
            size: font_size,
        },
        border,
    )
}

pub(super) fn render_appearance_preview(
    theme: &DomainTerminalTheme,
    preview: TerminalPreview<'_>,
    border: Hsla,
) -> Div {
    let p = domain_to_renderer_theme(theme).palette();
    let small = matches!(preview, TerminalPreview::Editor);
    let (family, size, title, circle, gap, inset, swatch_width, swatch_height) = match preview {
        TerminalPreview::Log { family, size } => (
            family,
            size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
            "user@server — bash",
            12.,
            4.,
            16.,
            16.,
            12.,
        ),
        TerminalPreview::Editor => (
            MONO_FONT_FAMILY,
            11.,
            "Terminal Preview",
            10.,
            2.,
            12.,
            14.,
            10.,
        ),
    };
    let line_height = px(size * if small { 1.625 } else { 1.5 });
    let text = |s: &'static str, color| div().flex_shrink_0().text_color(color).child(s);
    let prompt = || {
        div()
            .flex()
            .flex_shrink_0()
            .child(text("user@server", p.ansi[2]))
            .child(text(":", p.foreground))
            .child(text("~", p.ansi[4]))
            .child(text("$ ", p.foreground))
    };
    let mut content = div()
        .id(if small {
            "editor-theme-preview-body"
        } else {
            "log-theme-preview-body"
        })
        .flex_1()
        .min_h_0()
        .p(px(inset))
        .flex()
        .flex_col()
        .gap(px(gap))
        .font_family(family.to_owned())
        .text_size(px(size))
        .line_height(line_height)
        .when(!small, |body| body.overflow_scroll())
        .child(
            prompt()
                .debug_selector(move || {
                    if small {
                        "editor-theme-preview-command".into()
                    } else {
                        "log-theme-preview-command".into()
                    }
                })
                .child(text("neofetch", p.foreground)),
        );

    if small {
        content = content.child(text(r#"  ,g$$P"     """Y$$."".        "#, p.ansi[6]));
    } else {
        content = content
            .child(text("       _,met$$$$$gg.          ", p.ansi[6]))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .child(text("    ,g$$$$$$$$$$$$$$$P.       ", p.ansi[6]))
                    .child(text("user", p.foreground))
                    .child(text("@", p.ansi[3]))
                    .child(text("server", p.foreground)),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .child(text(r#"  ,g$$P"     """Y$$."".        "#, p.ansi[6]))
                    .child(text("-----------", p.foreground)),
            );
    }
    let rows: &[(&str, &str, &str)] = if small {
        &[
            (" ,$$P'   ", "OS", ": Ubuntu 22.04 LTS"),
            (" '',$$P ", "Kernel", ": 5.15.0-generic"),
            (" d$$'  ", "Shell", ": bash 5.1.16"),
            (" $$P   ", "Memory", ": 4.2G / 16G (26%)"),
        ]
    } else {
        &[
            (" ,$$P'              $$$.     ", "OS", ": Ubuntu 22.04 LTS"),
            ("'', $$P, ggs.     $$b:   ", "Kernel", ": 5.15.0-generic"),
            (
                r#"d$$'     ,$P"'   .    $$$    "#,
                "Uptime",
                ": 42 days, 3 hours",
            ),
            (" $$P      d$'     ,    $$P    ", "Shell", ": bash 5.1.16"),
            (
                " $$:      $$.   -    ,d$$'    ",
                "Memory",
                ": 4.2G / 16G (26%)",
            ),
        ]
    };
    for &(art, label, detail) in rows {
        content = content.child(
            div()
                .flex()
                .flex_shrink_0()
                .child(text(art, p.ansi[6]))
                .child(text(label, p.ansi[4]))
                .child(text(detail, p.foreground)),
        );
    }
    content = content.child(div().flex_shrink_0().h(line_height));
    let swatch_id = if small {
        "editor-theme-preview-swatch"
    } else {
        "log-theme-preview-swatch"
    };
    for (index, row) in p.ansi.chunks_exact(8).enumerate() {
        content = content.child(div().flex().flex_shrink_0().gap(px(2.)).children(
            row.iter().enumerate().map(|(col, &color)| {
                div()
                    .w(px(swatch_width))
                    .h(px(swatch_height))
                    .rounded(px(2.))
                    .bg(color)
                    .when(index == 0 && col == 0, |el| {
                        el.debug_selector(move || swatch_id.into())
                    })
            }),
        ));
    }
    let prompt_id = if small {
        "editor-theme-preview-prompt"
    } else {
        "log-theme-preview-prompt"
    };
    content = content.child(div().flex_shrink_0().h(line_height)).child(
        prompt().debug_selector(move || prompt_id.into()).child(
            div()
                .bg(p.cursor)
                .text_color(p.background)
                .child(if small { "\u{a0}" } else { "▋" }),
        ),
    );
    let controls = div()
        .flex()
        .gap(px(6.))
        .children([0xef4444, 0xeab308, 0x22c55e].map(|c| {
            div()
                .size(px(circle))
                .rounded_full()
                .bg(Hsla::from(rgb(c)).alpha(0.8))
        }));
    let header = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(if small { 6. } else { 8. }))
        .px(px(12.))
        .py(px(if small { 6. } else { 8. }))
        .when(small, |el| el.bg(black().alpha(0.2)))
        .when(!small, |el| {
            el.border_b_1().border_color(p.foreground.alpha(21. / 255.))
        })
        .child(controls)
        .child(
            div()
                .flex_1()
                .text_center()
                .font_family(family.to_owned())
                .text_size(px(if small { 10. } else { 12. }))
                .text_color(p.foreground.alpha(0.5))
                .child(title),
        );
    div()
        .flex_1()
        .min_h_0()
        .rounded(px(if small { 8. } else { 12. }))
        .overflow_hidden()
        .border_1()
        .border_color(if small { border.alpha(0.5) } else { border })
        .bg(p.background)
        .text_color(p.foreground)
        .flex()
        .flex_col()
        .child(header)
        .child(content)
}

/// Actions emitted by `render_custom_theme_modal`.
#[derive(Debug, Clone)]
pub enum CustomThemeModalAction {
    UpdateName(String),
    ToggleType,
    ToggleForegroundIntense(bool),
    PickColor(ThemeColorField, String),
    Save,
    Delete(String),
    Cancel,
}

/// Render `CustomThemeModal` overlay matching `components/terminal/CustomThemeModal.tsx`
/// and `CustomThemeEditor.tsx` (backdrop click dismiss, Esc dismiss, editable name & hex
/// inputs, two-column editor + preview).
pub fn render_custom_theme_modal(
    tokens: &NetcattyTokens,
    state: &CustomThemeModalState,
    on_action: Rc<dyn Fn(CustomThemeModalAction, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !state.open {
        return div().into_any_element();
    }
    let messages=netcatty_ui::i18n::Messages::current(cx);
    let ui_tokens = to_ui_tokens(tokens);
    let vp = window.viewport_size();
    let vp_w: f32 = vp.width.into();
    let vp_h: f32 = vp.height.into();
    let modal_w = 820.0_f32.min(vp_w * 0.90);
    let modal_h = 600.0_f32.min(vp_h * 0.85);

    let name_field=fields::name(&state.editing_theme,on_action.clone(),&ui_tokens,window,cx);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let border = tokens.border;
    let hover_bg = tokens.host_tree_row_hover;
    let type_hover_bg = tokens.muted;
    let theme = &state.editing_theme;

    let on_backdrop = on_action.clone();
    let on_close_x = on_action.clone();
    let on_cancel = on_action.clone();
    let on_save = on_action.clone();
    let on_delete = on_action.clone();
    let on_toggle_type = on_action.clone();
    let delete_id = theme.id.clone();

    let mut render_group = |title: &'static str, fields: &'static [ThemeColorField]| -> Div {
        let mut group = div().flex().flex_col().gap(px(4.0)).child(
            div()
                .text_size(px(9.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(title.to_uppercase()),
        );

        for &field in fields{
            let is_intense=field==ThemeColorField::ForegroundIntense;
            let intense_enabled=theme.colors.foreground_intense.is_some();
            let disabled=is_intense && !intense_enabled;
            let toggle_intense_cb=on_action.clone();
            let (swatch,hex)=fields::color(theme,field,disabled,on_action.clone(),&ui_tokens,window,cx);
            let mut row=div().flex().items_center().gap(px(8.));
            if is_intense {
                row = row.child(
                    div()
                        .id("custom-theme-intense-switch").debug_selector(||"custom-theme-intense-switch".into())
                        .w(px(28.0))
                        .h(px(16.0))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(if intense_enabled {
                            tokens.primary
                        } else {
                            tokens.muted
                        })
                        .px(px(2.0))
                        .flex()
                        .items_center()
                        .when(intense_enabled, |el| el.justify_end())
                        .on_click(move |_, window, cx| {
                            toggle_intense_cb(
                                CustomThemeModalAction::ToggleForegroundIntense(!intense_enabled),
                                window,
                                cx,
                            );
                        })
                        .child(div().w(px(12.0)).h(px(12.0)).rounded_full().bg(rgb(0xffffff))),
                );
            }

            group=group.child(row.child(swatch).child(div().flex_1().text_size(px(10.)).text_color(muted).truncate().child(field.localized_label(messages))).child(hex));
        }

        group
    };

    let color_group_0=render_group(messages.text("terminal.customTheme.group.general"), ThemeColorField::GENERAL);
    let color_group_1=render_group(messages.text("terminal.customTheme.group.normal"), ThemeColorField::NORMAL);
    let color_group_2=render_group(messages.text("terminal.customTheme.group.bright"), ThemeColorField::BRIGHT);
    let focus=window.use_keyed_state("custom-theme-editor-focus",cx,|window,cx|{let focus=cx.focus_handle();focus.focus(window,cx);focus}).read(cx).clone();
    let on_escape=on_action.clone();
    deferred(
        anchored()
            .position(point(px(0.0), px(0.0)))
            .child(
                div()
                    .id("custom-theme-modal-backdrop")
                    .w(vp.width)
                    .h(vp.height)
                    .bg(Hsla::black().alpha(0.60))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left,|_,_,cx|cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        on_backdrop(CustomThemeModalAction::Cancel, window, cx);
                    })
                    .child(
                        div()
                            .id("custom-theme-modal-dialog").track_focus(&focus)
                            .capture_key_down(move|e,window,cx|{if e.keystroke.key=="escape"{cx.stop_propagation();on_escape(CustomThemeModalAction::Cancel,window,cx)}})
                            .w(px(modal_w))
                            .h(px(modal_h))
                            .rounded(px(12.0))
                            .bg(tokens.popover.alpha(0.95))
                            .text_color(fg)
                            .border_1()
                            .border_color(tokens.border.alpha(0.5))
                            .shadow(ui_tokens.dialog_shadow())
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                // Header
                .child(
                    div()
                        .h(px(52.0))
                        .px(px(20.0))
                        .border_b_1()
                        .border_color(border)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if state.is_new {
                                    messages.text("terminal.customTheme.newTitle")
                                } else {
                                    messages.text("terminal.customTheme.editTitle")
                                }),
                        )
                        .child(
                            div()
                                .id("custom-theme-modal-close")
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(muted).hover({let background=tokens.muted;move|s|s.bg(background).text_color(fg)})
                                .on_click(move |_, window, cx| {
                                    on_close_x(CustomThemeModalAction::Cancel, window, cx);
                                })
                                .child(Icon::new(IconName::X).size(px(16.0))),
                        ),
                )
                // Body: Editor (left 300px) + Preview (right flex-1)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_row()
                        .child(
                            div()
                                .w(px(300.0))
                                .flex_shrink_0()
                                .border_r_1()
                                .border_color(border)
                                .flex()
                                .flex_col()
                                .min_h_0()
                                .child(
                                    div()
                                        .p(px(8.0))
                                        .border_b_1()
                                        .border_color(border)
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .text_size(px(9.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(muted)
                                                        .child(messages.text("terminal.customTheme.name").to_uppercase()),
                                                )
                                                .child(
                                                    name_field,
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(9.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(muted)
                                                        .child(messages.text("terminal.customTheme.type").to_uppercase()),
                                                )
                                                .child(
                                                    div()
                                                        .id("custom-theme-type-toggle").debug_selector(||"custom-theme-type-toggle".into())
                                                        .px(px(8.0))
                                                        .py(px(2.0))
                                                        .rounded(px(4.0))
                                                        .border_1()
                                                        .border_color(border)
                                                        .bg(tokens.muted.alpha(0.3))
                                                        .text_size(px(10.0))
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(type_hover_bg))
                                                        .on_click(move |_, window, cx| {
                                                            on_toggle_type(
                                                                CustomThemeModalAction::ToggleType,
                                                                window,
                                                                cx,
                                                            );
                                                        })
                                                        .child(if theme.is_dark() {
                                                            "Dark"
                                                        } else {
                                                            "Light"
                                                        }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("custom-theme-colors-scroll").debug_selector(||"custom-theme-colors-scroll".into())
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .p(px(8.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(12.0))
                                        .child(color_group_0)
                                        .child(color_group_1)
                                        .child(color_group_2),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(muted)
                                        .child(messages.text("terminal.themeModal.livePreview")),
                                )
                                .child(render_appearance_preview(
                                    theme,
                                    TerminalPreview::Editor,
                                    border,
                                ))
                                .child(
                                    div()
                                        .text_center()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child(format!(
                                            "{} • {}",
                                            theme.name,
                                            theme.theme_type.as_str().to_ascii_uppercase()
                                        )),
                                ),
                        ),
                )
                // Footer
                .child(
                    div()
                        .h(px(60.0))
                        .px(px(20.0))
                        .border_t_1()
                        .border_color(border)
                        .bg(tokens.muted.alpha(0.2))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .when_some(state.error.clone(),|el,error|el.child(div().min_w_0().flex_1().text_size(px(12.)).text_color(tokens.destructive).child(error)))
                        .when(!state.is_new, |el| {
                            el.child(
                                div()
                                    .id("custom-theme-modal-delete").debug_selector(||"custom-theme-modal-delete".into())
                                    .px(px(12.0))
                                    .h(px(36.0)).flex().items_center().justify_center()
                                    .rounded(px(6.0))
                                    .text_size(px(12.0))
                                    .text_color(tokens.destructive)
                                    .cursor_pointer()
                                    .hover({
                                        let bg = tokens.destructive.alpha(0.10);
                                        move |s| s.bg(bg)
                                    })
                                    .on_click(move |_, window, cx| {
                                        on_delete(
                                            CustomThemeModalAction::Delete(delete_id.clone()),
                                            window,
                                            cx,
                                        );
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(Icon::new(IconName::Trash).size(px(14.0)))
                                    .child(messages.text("terminal.customTheme.delete")),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            div()
                                .id("custom-theme-modal-cancel").debug_selector(||"custom-theme-modal-cancel".into())
                                .px(px(20.0))
                                .h(px(36.0)).flex().items_center().justify_center()
                                .rounded(px(6.0))
                                .text_size(px(12.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(move |_, window, cx| {
                                    on_cancel(CustomThemeModalAction::Cancel, window, cx);
                                })
                                .child(messages.text("common.cancel")),
                        )
                        .child(
                            div()
                                .id("custom-theme-modal-save").debug_selector(||"custom-theme-modal-save".into())
                                .px(px(24.0))
                                .h(px(36.0)).flex().items_center().justify_center()
                                .rounded(px(6.0))
                                .bg(tokens.primary)
                                .text_color(tokens.primary_foreground)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    on_save(CustomThemeModalAction::Save, window, cx);
                                })
                                .child(messages.text("common.save")),
                        ),
                ),
                    ),
            ),
    )
    .with_priority(Z_DIALOG)
    .into_any_element()
}

