use super::*;

/// Actions emitted by `render_theme_customize_modal`.
#[derive(Debug, Clone)]
pub enum ThemeCustomizeModalAction {
    SetTab(ThemeCustomizeTab),
    SelectTheme(String),
    SelectFont(String),
    StepFontSize(f32),
    NewCustomTheme,
    ImportItermcolorsFile,
    ImportItermcolorsPath(String),
    EditCustomTheme(String),
    Save,
    Cancel,
}

/// Render `ThemeCustomizeModal` matching `components/terminal/ThemeCustomizeModal.tsx`
/// (800x560 left-right split: 280px list + live terminal preview + Cancel/Save footer).
pub fn render_theme_customize_modal(
    tokens: &NetcattyTokens,
    state: &ThemeCustomizeModalState,
    on_action: Rc<dyn Fn(ThemeCustomizeModalAction, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !state.open {
        return div().into_any_element();
    }
    let ui_tokens = to_ui_tokens(tokens);
    let vp = window.viewport_size();
    let vp_w: f32 = vp.width.into();
    let vp_h: f32 = vp.height.into();
    let modal_w = 800.0_f32.min(vp_w * 0.92).max(380.0);
    let modal_h = 560.0_f32.min(vp_h * 0.88).max(320.0);
    let messages=netcatty_ui::i18n::Messages::current(cx);
    let fonts=crate::theme::terminal_appearance::available_fonts(cx);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let border = tokens.border.alpha(0.65);
    let hover_bg = tokens.host_tree_row_hover;
    let primary = tokens.primary;
    let focus=window.use_keyed_state("theme-customize-focus",cx,|window,cx|{let focus=cx.focus_handle();focus.focus(window,cx);focus}).read(cx).clone();
    let on_escape=on_action.clone();
    let preview_theme = state.current_preview_theme();
    let current_font = fonts
        .iter()
        .find(|f| f.id == state.selected_font_id || f.name.eq_ignore_ascii_case(&state.selected_font_id))
        .unwrap_or(&fonts[0]);

    let on_backdrop = on_action.clone();
    let on_close_x = on_action.clone();
    let on_cancel = on_action.clone();
    let on_save = on_action.clone();

    let tab_btn = |tab: ThemeCustomizeTab, icon: IconName, label: &'static str| -> Stateful<Div> {
        let active = state.active_tab == tab;
        let cb = on_action.clone();
        div()
            .id(SharedString::from(format!("tcm-tab-{label}"))).debug_selector(move ||format!("tcm-tab-{label}"))
            .flex_1()
            .py(px(6.0))
            .px(px(6.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .bg(if active { primary.alpha(0.15) } else { Hsla::transparent_black() })
            .text_color(if active { primary } else { muted })
            .hover(move |s| if active { s.bg(primary.alpha(0.15)) } else { s.bg(hover_bg) })
            .on_click(move |_, window, cx| {
                cb(ThemeCustomizeModalAction::SetTab(tab), window, cx);
            })
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .child(Icon::new(icon).size(px(12.5)))
            .child(messages.text(match tab{ThemeCustomizeTab::Theme=>"terminal.themeModal.tab.theme",ThemeCustomizeTab::Font=>"terminal.themeModal.tab.font",ThemeCustomizeTab::Custom=>"terminal.themeModal.tab.custom"}))
    };

    let mut left_list = div()
        .id("tcm-left-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(3.0));

    let theme_row = |theme: &netcatty_terminal::themes::TerminalTheme, idx: usize, custom: bool| {
        let select = on_action.clone();
        let select_key = on_action.clone();
        let select_id = theme.id.clone();
        let key_id = theme.id.clone();
        let selected = state.selected_theme_id == theme.id;
        let name = if custom {
            "tcm-custom-row"
        } else {
            "tcm-theme-row"
        };
        let row_group = SharedString::from(format!("{name}-{idx}"));
        let kind = if theme.is_dark { "Dark" } else { "Light" };
        let subtitle = if custom {
            format!("{kind} • custom")
        } else {
            kind.to_owned()
        };
        let mut row = div()
            .id((name, idx))
            .debug_selector(move || format!("{name}-{idx}"))
            .group(row_group.clone())
            .tab_index(0)
            .w_full()
            .px(px(11.))
            .py(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(if selected {
                primary
            } else {
                Hsla::transparent_black()
            })
            .cursor_pointer()
            .bg(if selected {
                primary.alpha(0.15)
            } else {
                Hsla::transparent_black()
            })
            .hover(move |s| {
                s.bg(if selected {
                    primary.alpha(0.15)
                } else {
                    hover_bg
                })
            })
            .on_click(move |_, w, cx| {
                select(
                    ThemeCustomizeModalAction::SelectTheme(select_id.clone()),
                    w,
                    cx,
                )
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    w.prevent_default();
                    select_key(
                        ThemeCustomizeModalAction::SelectTheme(key_id.clone()),
                        w,
                        cx,
                    );
                }
            })
            .flex()
            .items_center()
            .gap(px(12.))
            .child(render_theme_swatch(
                theme,
                tokens.border.alpha(0.5),
                32.,
                32.,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if selected { primary } else { fg })
                            .truncate()
                            .child(theme.name.clone()),
                    )
                    .child(div().text_size(px(10.)).text_color(muted).child(subtitle)),
            );
        if custom {
            let edit = on_action.clone();
            let edit_key = on_action.clone();
            let edit_id = theme.id.clone();
            let key_id = theme.id.clone();
            row = row.child(
                div()
                    .id(("tcm-custom-edit", idx))
                    .debug_selector(move || format!("tcm-custom-edit-{idx}"))
                    .tab_index(0)
                    .size(px(24.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(muted)
                    .opacity(0.)
                    .group_hover(row_group, |s| s.opacity(1.))
                    .hover(move |s| s.bg(hover_bg.alpha(0.8)).text_color(fg))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        edit(
                            ThemeCustomizeModalAction::EditCustomTheme(edit_id.clone()),
                            w,
                            cx,
                        );
                    })
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            cx.stop_propagation();
                            w.prevent_default();
                            edit_key(
                                ThemeCustomizeModalAction::EditCustomTheme(key_id.clone()),
                                w,
                                cx,
                            );
                        }
                    })
                    .child(Icon::new(IconName::Pencil).size(px(11.))),
            );
        } else if selected {
            row = row.child(Icon::new(IconName::Check).size(px(14.)).text_color(primary));
        }
        row
    };
    match state.active_tab {
        ThemeCustomizeTab::Theme => {
            if is_ui_match_terminal_theme_id(&state.selected_theme_id) {
                if let Some(hidden) = theme_by_id(&state.selected_theme_id) {
                    left_list = left_list.child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .mb(px(6.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(border)
                            .bg(tokens.muted.alpha(0.3))
                            .child(div().text_size(px(10.0)).text_color(muted).child(messages.text("terminal.hiddenTheme.title")))
                            .child(div().text_size(px(12.0)).font_weight(FontWeight::MEDIUM).child(hidden.name))
                            .child(div().mt(px(4.)).text_size(px(10.)).text_color(muted).child(messages.text("terminal.hiddenTheme.desc"))),
                    );
                }
            }
            for (idx, theme) in user_visible_themes().iter().enumerate() {
                left_list = left_list.child(theme_row(theme, idx, false));
            }
        }
        ThemeCustomizeTab::Font => {
            for (idx, font) in fonts.iter().enumerate() {
                let selected = state.selected_font_id == font.id
                    || state.selected_font_id.eq_ignore_ascii_case(&font.name);
                let fid = font.id.to_string();
                let cb = on_action.clone();
                let key_id = fid.clone();
                let key_select = cb.clone();
                left_list = left_list.child(
                    div()
                        .id(("tcm-font-row", idx)).debug_selector(move||format!("tcm-font-row-{idx}")).tab_index(0)
                        .w_full()
                        .px(px(11.0))
                        .py(px(9.0))
                        .rounded(px(8.0)).border_1().border_color(if selected { primary } else { Hsla::transparent_black() })
                        .cursor_pointer()
                        .bg(if selected { primary.alpha(0.15) } else { Hsla::transparent_black() })
                        .hover(move |s| if selected { s.bg(primary.alpha(0.15)) } else { s.bg(hover_bg) })
                        .on_key_down(move|event,w,cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                cx.stop_propagation();
                                w.prevent_default();
                                key_select(ThemeCustomizeModalAction::SelectFont(key_id.clone()),w,cx);
                            }
                        })
                        .on_click(move |_, window, cx| {
                            cb(ThemeCustomizeModalAction::SelectFont(fid.clone()), window, cx);
                        })
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_family(font.family.to_string())
                                        .text_color(if selected { primary } else { fg })
                                        .truncate()
                                        .child(font.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(muted)
                                        .truncate()
                                        .child(font.description.clone()),
                                ),
                        )
                        .when(selected, |el| {
                            el.child(Icon::new(IconName::Check).size(px(14.0)).text_color(primary))
                        }),
                );
            }
        }
        ThemeCustomizeTab::Custom => {
            let on_new = on_action.clone();
            let on_import_file = on_action.clone();
            left_list = left_list
                .child(
                    div()
                        .id("tcm-new-custom").debug_selector(||"tcm-new-custom".into())
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            on_new(ThemeCustomizeModalAction::NewCustomTheme, window, cx);
                        })
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(6.0))
                                .bg(primary.alpha(0.12))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Plus).size(px(14.0)).text_color(primary)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .child(div().text_size(px(12.0)).font_weight(FontWeight::MEDIUM).child(messages.text("terminal.customTheme.new")))
                                .child(div().text_size(px(10.0)).text_color(muted).child(messages.text("terminal.customTheme.newDesc"))),
                        ),
                )
                .child(
                    div()
                        .id("tcm-import-iterm-btn")
                        .debug_selector(|| "tcm-import-iterm-btn".into())
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            on_import_file(
                                ThemeCustomizeModalAction::ImportItermcolorsFile,
                                window,
                                cx,
                            );
                        })
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(6.0))
                                .bg(rgb(0x3b82f6).alpha(0.12))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Download).size(px(14.0)).text_color(rgb(0x3b82f6))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .child(div().text_size(px(12.0)).font_weight(FontWeight::MEDIUM).child(messages.text("terminal.customTheme.import")))
                                .child(div().text_size(px(10.0)).text_color(muted).child(messages.text("terminal.customTheme.importDesc"))),
                        ),
                );
        }
    }

    if state.active_tab!=ThemeCustomizeTab::Font && !state.draft_custom_themes.is_empty(){
        let title=messages.text(if state.active_tab==ThemeCustomizeTab::Theme{"terminal.customTheme.section"}else{"terminal.customTheme.yourThemes"});
        left_list=left_list.child(div().mt(px(12.)).text_size(px(9.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(title));
        for (idx, theme) in state.draft_custom_themes.iter().enumerate() {
            left_list = left_list.child(theme_row(&domain_to_renderer_theme(theme), idx, true));
        }
    }
    let on_dec = on_action.clone();
    let on_inc = on_action.clone();


    deferred(
        anchored()
            .position(point(px(0.0), px(0.0)))
            .child(
                div()
                    .id("theme-customize-modal-backdrop")
                    .w(vp.width)
                    .h(vp.height)
                    .bg(Hsla::black().alpha(0.60))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left,|_,_,cx|cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        on_backdrop(ThemeCustomizeModalAction::Cancel, window, cx);
                    })
                    .child(
                        div()
                            .id("theme-customize-modal-dialog").track_focus(&focus)
                            .capture_key_down(move|e,w,cx|{if e.keystroke.key=="escape"{cx.stop_propagation();on_escape(ThemeCustomizeModalAction::Cancel,w,cx)}})
                            .w(px(modal_w))
                            .h(px(modal_h))
                            .rounded(px(16.0))
                            .bg(tokens.background)
                            .text_color(fg)
                            .border_1()
                            .border_color(border)
                            .shadow(ui_tokens.dialog_shadow())
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                // Header
                .child(
                    div()
                        .h(px(50.0))
                        .px(px(20.0))
                        .border_b_1()
                        .border_color(border)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(30.0))
                                        .h(px(30.0))
                                        .rounded(px(8.0))
                                        .bg(primary.alpha(0.12))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(Icon::new(IconName::Palette).size(px(15.0)).text_color(primary)),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(messages.text("terminal.themeModal.title")),
                                ),
                        )
                        .child(
                            div()
                                .id("tcm-close-x")
                                .w(px(30.0))
                                .h(px(30.0))
                                .rounded(px(8.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(move |_, window, cx| {
                                    on_close_x(ThemeCustomizeModalAction::Cancel, window, cx);
                                })
                                .child(Icon::new(IconName::X).size(px(15.0)).text_color(muted)),
                        ),
                )
                // Main left/right split
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_row()
                        .child(
                            div()
                                .w(px(280.0))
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
                                        .gap(px(4.0))
                                        .child(tab_btn(ThemeCustomizeTab::Theme, IconName::Palette, "Theme"))
                                        .child(tab_btn(ThemeCustomizeTab::Font, IconName::Type, "Font"))
                                        .child(tab_btn(ThemeCustomizeTab::Custom, IconName::Sparkles, "Custom")),
                                )
                                .child(left_list)
                                .when(state.active_tab == ThemeCustomizeTab::Font, |el| {
                                    el.child(
                                        div()
                                            .p(px(12.0))
                                            .border_t_1()
                                            .border_color(border)
                                            .flex_shrink_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(muted)
                                                    .child(messages.text("terminal.themeModal.fontSize")),
                                            )
                                            .child(
                                                div()
                                                    .p(px(6.0))
                                                    .rounded(px(8.0))
                                                    .bg(tokens.muted.alpha(0.35))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .id("tcm-font-dec").debug_selector(||"tcm-font-dec".into())
                                                            .w(px(32.0))
                                                            .h(px(32.0))
                                                            .rounded(px(6.0))
                                                            .border_1()
                                                            .border_color(border)
                                                            .bg(tokens.background)
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .when(state.font_size <= MIN_FONT_SIZE, |el| el.opacity(0.30))
                                                            .when(state.font_size > MIN_FONT_SIZE, |el| {
                                                                el.cursor_pointer().on_click(move |_, window, cx| {
                                                                    on_dec(ThemeCustomizeModalAction::StepFontSize(-1.0), window, cx);
                                                                })
                                                            })
                                                            .child(Icon::new(IconName::Minus).size(px(14.0))),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex().items_baseline().gap(px(4.))
                                                            .child(div().text_size(px(20.)).font_weight(FontWeight::BOLD)
                                                                .font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(),1)])))
                                                                .child(format!("{:.0}",state.font_size)))
                                                            .child(div().text_size(px(10.)).text_color(muted).child("px")),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("tcm-font-inc").debug_selector(||"tcm-font-inc".into())
                                                            .w(px(32.0))
                                                            .h(px(32.0))
                                                            .rounded(px(6.0))
                                                            .border_1()
                                                            .border_color(border)
                                                            .bg(tokens.background)
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .when(state.font_size >= MAX_FONT_SIZE, |el| el.opacity(0.30))
                                                            .when(state.font_size < MAX_FONT_SIZE, |el| {
                                                                el.cursor_pointer().on_click(move |_, window, cx| {
                                                                    on_inc(ThemeCustomizeModalAction::StepFontSize(1.0), window, cx);
                                                                })
                                                            })
                                                            .child(Icon::new(IconName::Plus).size(px(14.0))),
                                                    ),
                                            ),
                                    )
                                }),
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
                                .child(render_terminal_theme_preview(
                                    &preview_theme,
                                    &current_font.family,
                                    state.font_size,
                                    border,
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child(format!(
                                            "{} • {} • {:.0}px",
                                            preview_theme.name, current_font.name, state.font_size
                                        ))
                                        .child(preview_theme.theme_type.as_str().to_ascii_uppercase()),
                                ),
                        ),
                )
                // Footer
                .child(
                    div()
                        .h(px(56.0))
                        .px(px(20.0))
                        .border_t_1()
                        .border_color(border)
                        .bg(tokens.muted.alpha(0.2))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .id("tcm-cancel-btn").debug_selector(||"tcm-cancel-btn".into())
                                .flex_1()
                                .h(px(36.0))
                                .rounded(px(8.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(move |_, window, cx| {
                                    on_cancel(ThemeCustomizeModalAction::Cancel, window, cx);
                                })
                                .text_size(px(13.0))
                                .child(messages.text("common.cancel")),
                        )
                        .child(
                            div()
                                .id("tcm-save-btn").debug_selector(||"tcm-save-btn".into())
                                .flex_1()
                                .h(px(36.0))
                                .rounded(px(8.0))
                                .bg(primary)
                                .text_color(tokens.primary_foreground)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    on_save(ThemeCustomizeModalAction::Save, window, cx);
                                })
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child(messages.text("common.save")),
                        ),
                ),
                    ),
            ),
    )
    .with_priority(Z_DIALOG)
    .into_any_element()
}

