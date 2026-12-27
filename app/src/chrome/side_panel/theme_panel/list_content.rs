use super::*;

const SIDE_PANEL_ROW_HEIGHT: f32 = 47.0;

enum SidePanelThemeRow {
    Hidden(&'static RendererTerminalTheme, SwatchColors),
    Builtin {
        idx: usize,
        theme: &'static RendererTerminalTheme,
        swatch: SwatchColors,
    },
    CustomHeader(String),
    Custom {
        idx: usize,
        domain: DomainTerminalTheme,
        renderer: RendererTerminalTheme,
        swatch: SwatchColors,
    },
    Empty,
}

fn theme_panel_scrollbar<H: gpui_kit::component::scroll::ScrollbarHandle + Clone>(
    id: &'static str,
    handle: &H,
    panel_muted: Hsla,
) -> Scrollbar {
    let thumb_bg = panel_muted.alpha(0.35);
    let thumb_hover = panel_muted.alpha(0.55);
    Scrollbar::vertical(handle)
        .id(id)
        .mode(ScrollbarMode::Always)
        .styles(move |styles| {
            styles
                .track(|s| s.bg(Hsla::transparent_black()))
                .thumb(move |s| {
                    s.bg(thumb_bg)
                        .width(px(4.0))
                        .inset(px(2.0))
                        .radius(px(2.0))
                })
                .thumb_hover(move |s| s.bg(thumb_hover))
                .thumb_active(move |s| s.bg(thumb_hover))
        })
}

#[allow(clippy::too_many_arguments)]
fn render_side_panel_theme_row(
    row_id: String,
    theme: &RendererTerminalTheme,
    swatch: SwatchColors,
    is_selected: bool,
    is_custom: bool,
    scope: ThemePanelScope,
    panel_fg: Hsla,
    panel_muted: Hsla,
    panel_border: Hsla,
    panel_hover: Hsla,
    panel_active: Hsla,
    on_pick: ThemePanelCallback,
    custom_for_edit: Option<DomainTerminalTheme>,
) -> AnyElement {
    let tid = theme.id.clone();
    let tid_key = theme.id.clone();
    let on_pick_key = on_pick.clone();
    let row_group = SharedString::from(row_id.clone());
    let subtitle = if is_custom {
        if theme.is_dark {
            "Dark • custom"
        } else {
            "Light • custom"
        }
    } else if theme.is_dark {
        "Dark"
    } else {
        "Light"
    };

    div()
        .id(SharedString::from(row_id.clone()))
        .group(row_group.clone())
        .tab_index(0)
        .debug_selector({
            let id = row_id.clone();
            move || id.clone()
        })
        .w_full()
        .h(px(SIDE_PANEL_ROW_HEIGHT))
        .px(px(12.0))
        .py(px(8.0))
        .cursor_pointer()
        .bg(if is_selected {
            panel_active
        } else {
            Hsla::transparent_black()
        })
        .hover(move |s| {
            if is_selected {
                s.bg(panel_active)
            } else {
                s.bg(panel_hover)
            }
        })
        .on_click(move |_, window, cx| {
            scope.update(cx, |s| {
                s.editing_modal = None;
            });
            on_pick(ThemePanelEvent::SelectTheme(tid.clone()), window, cx);
            window.refresh();
        })
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key == "enter" || ev.keystroke.key == "space" {
                cx.stop_propagation();
                scope.update(cx, |s| {
                    s.editing_modal = None;
                });
                on_pick_key(ThemePanelEvent::SelectTheme(tid_key.clone()), window, cx);
                window.refresh();
            }
        })
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(render_theme_swatch_colors(swatch, panel_border, 32.0, 24.0).mt(px(1.0)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .relative()
                        .top(px(-1.0))
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(panel_fg)
                        .truncate()
                        .child(theme.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .line_height(px(15.0))
                        .text_color(panel_muted)
                        .child(subtitle),
                ),
        )
        .when_some(custom_for_edit, |el, domain_theme| {
            let domain_theme_key = domain_theme.clone();
            el.child(
                div()
                    .id(SharedString::from(format!("{row_id}-edit")))
                    .tab_index(0)
                    .opacity(0.)
                    .group_hover(row_group, |s| s.opacity(1.))
                    .focus(|s| s.opacity(1.))
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(panel_hover))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        scope.update(cx, |s| {
                            s.editing_modal =
                                Some(CustomThemeModalState::open_edit(&domain_theme));
                        });
                        window.refresh();
                    })
                    .on_key_down(move |ev, window, cx| {
                        if ev.keystroke.key == "enter" || ev.keystroke.key == "space" {
                            cx.stop_propagation();
                            scope.update(cx, |s| {
                                s.editing_modal =
                                    Some(CustomThemeModalState::open_edit(&domain_theme_key));
                            });
                            window.refresh();
                        }
                    })
                    .child(
                        Icon::new(IconName::Pencil)
                            .size(px(10.5))
                            .text_color(panel_muted),
                    ),
            )
        })
        .when(is_selected && !is_custom, |el| {
            el.child(
                Icon::new(IconName::Check)
                    .size(px(12.0))
                    .text_color(panel_fg),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_side_panel_font_row(
    font: &netcatty_domain::appearance::AvailableTerminalFont,
    reset: bool,
    current_font_id: &str,
    installed_families: &[String],
    generic_monospace: Option<&'static str>,
    panel_fg: Hsla,
    panel_muted: Hsla,
    panel_hover: Hsla,
    panel_active: Hsla,
    on_event: ThemePanelCallback,
) -> AnyElement {
    let selected = !reset
        && (current_font_id == font.id || current_font_id.eq_ignore_ascii_case(&font.name));
    let dom_id = if reset {
        "sp-font-reset-global".to_owned()
    } else {
        format!("sp-font-item-{}", font.id)
    };
    let id = font.id.clone();
    let select = move |w: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        on_event(
            if reset {
                ThemePanelEvent::ResetFontFamily
            } else {
                ThemePanelEvent::SelectFontFamily(id.clone())
            },
            w,
            cx,
        );
        w.refresh();
    };
    let keyboard = select.clone();

    div()
        .id(SharedString::from(dom_id.clone()))
        .debug_selector(move || dom_id.clone())
        .tab_index(0)
        .w_full()
        .h(px(SIDE_PANEL_ROW_HEIGHT))
        .px(px(12.))
        .py(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .bg(if selected {
            panel_active
        } else {
            Hsla::transparent_black()
        })
        .hover(move |s| s.bg(if selected { panel_active } else { panel_hover }))
        .on_click(move |_, w, cx| select(w, cx))
        .on_key_down(move |ev, w, cx| {
            if matches!(ev.keystroke.key.as_str(), "space" | "enter") {
                w.prevent_default();
                keyboard(w, cx);
            }
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .font_family(crate::theme::terminal_appearance::preview_font_family(
                            &font.family,
                            installed_families,
                            generic_monospace,
                        ))
                        .text_color(panel_fg)
                        .truncate()
                        .child(font.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(15.))
                        .text_color(panel_muted)
                        .truncate()
                        .child(font.description.clone()),
                ),
        )
        .when(selected, |el| {
            el.child(
                Icon::new(IconName::Check)
                    .size(px(12.))
                    .text_color(panel_fg),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_theme_panel_list_content(
    _tokens: &NetcattyTokens,
    props: &ThemeSidePanelProps,
    ui_state: &ThemePanelUiState,
    scope: ThemePanelScope,
    controls: &Entity<ThemePanelControls>,
    messages: crate::chrome::i18n::Messages,
    _panel_bg: Hsla,
    panel_fg: Hsla,
    panel_muted: Hsla,
    panel_border: Hsla,
    panel_hover: Hsla,
    panel_active: Hsla,
    custom_themes: &[DomainTerminalTheme],
    builtin_themes: &'static [&'static RendererTerminalTheme],
    hidden_selected_theme: Option<&'static RendererTerminalTheme>,
    global_theme: Option<RendererTerminalTheme>,
    current_theme_id: &str,
    follow_app: bool,
    on_event: ThemePanelCallback,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match ui_state.active_tab {
        ThemePanelTab::Theme => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            follow_app.hash(&mut hasher);
            hidden_selected_theme.map(|t| t.id.as_str()).hash(&mut hasher);
            builtin_themes.len().hash(&mut hasher);
            if !follow_app {
                custom_themes.len().hash(&mut hasher);
                for custom in custom_themes {
                    custom.id.hash(&mut hasher);
                }
            }
            let fingerprint = hasher.finish();

            let mut rows = Vec::with_capacity(
                builtin_themes.len()
                    + if follow_app { 0 } else { custom_themes.len() }
                    + 3,
            );
            if let Some(hidden) = hidden_selected_theme {
                rows.push(SidePanelThemeRow::Hidden(
                    hidden,
                    swatch_colors_for_theme(hidden),
                ));
            }
            for (idx, &theme) in builtin_themes.iter().enumerate() {
                rows.push(SidePanelThemeRow::Builtin {
                    idx,
                    theme,
                    swatch: swatch_colors_for_theme(theme),
                });
            }
            if !follow_app && !custom_themes.is_empty() {
                rows.push(SidePanelThemeRow::CustomHeader(
                    messages.text("terminal.customTheme.section").to_uppercase(),
                ));
                for (idx, domain) in custom_themes.iter().enumerate() {
                    let renderer = domain_to_renderer_theme(domain);
                    let swatch = swatch_colors_for_theme(&renderer);
                    rows.push(SidePanelThemeRow::Custom {
                        idx,
                        domain: domain.clone(),
                        renderer,
                        swatch,
                    });
                }
            }
            if builtin_themes.is_empty() && (follow_app || custom_themes.is_empty()) {
                rows.push(SidePanelThemeRow::Empty);
            }

            let list_state =
                controls.update(cx, |ctrl, _| ctrl.sync_theme_list(rows.len(), fingerprint));
            let rows = Rc::new(rows);
            let active_id = Rc::new(current_theme_id.to_owned());
            let editing_closed = ui_state.editing_modal.is_none();
            let on_pick = on_event.clone();

            let list_el = list(list_state.clone(), move |ix, _window, _cx| {
                let Some(row) = rows.get(ix) else {
                    return div().into_any_element();
                };
                match row {
                    SidePanelThemeRow::Hidden(theme, swatch) => render_side_panel_theme_row(
                        "sp-theme-hidden".to_string(),
                        theme,
                        *swatch,
                        editing_closed && active_id.as_str() == theme.id.as_str(),
                        false,
                        scope,
                        panel_fg,
                        panel_muted,
                        panel_border,
                        panel_hover,
                        panel_active,
                        on_pick.clone(),
                        None,
                    ),
                    SidePanelThemeRow::Builtin { idx, theme, swatch } => {
                        render_side_panel_theme_row(
                            format!("sp-theme-builtin-{idx}"),
                            theme,
                            *swatch,
                            editing_closed && active_id.as_str() == theme.id.as_str(),
                            false,
                            scope,
                            panel_fg,
                            panel_muted,
                            panel_border,
                            panel_hover,
                            panel_active,
                            on_pick.clone(),
                            None,
                        )
                    }
                    SidePanelThemeRow::CustomHeader(title) => div()
                        .w_full()
                        .pt(px(8.0))
                        .pb(px(4.0))
                        .px(px(4.0))
                        .text_size(px(9.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(panel_muted)
                        .child(title.clone())
                        .into_any_element(),
                    SidePanelThemeRow::Custom {
                        idx,
                        domain,
                        renderer,
                        swatch,
                    } => render_side_panel_theme_row(
                        format!("sp-theme-custom-{idx}"),
                        renderer,
                        *swatch,
                        editing_closed && active_id.as_str() == renderer.id.as_str(),
                        true,
                        scope,
                        panel_fg,
                        panel_muted,
                        panel_border,
                        panel_hover,
                        panel_active,
                        on_pick.clone(),
                        Some(domain.clone()),
                    ),
                    SidePanelThemeRow::Empty => div()
                        .px(px(12.0))
                        .py(px(20.0))
                        .text_size(px(11.0))
                        .text_color(panel_muted)
                        .child("No matching themes.")
                        .into_any_element(),
                }
            })
            .size_full();

            let mut wrap = div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .py(px(4.0))
                        .overflow_hidden()
                        .child(list_el)
                        .child(theme_panel_scrollbar(
                            "sp-theme-list-scrollbar",
                            &list_state,
                            panel_muted,
                        )),
                );

            if props.can_reset_theme {
                if let Some(ref global_t) = global_theme {
                    let on_reset = on_event.clone();
                    let reset_cb: ThemePanelCallback = Rc::new(move |_, window, cx| {
                        on_reset(ThemePanelEvent::ResetTheme, window, cx);
                    });
                    wrap = wrap.child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(panel_border)
                            .py(px(4.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .pb(px(4.0))
                                    .px(px(8.0))
                                    .text_size(px(9.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(panel_muted)
                                    .child(
                                        messages
                                            .text("terminal.themeModal.globalTheme")
                                            .to_uppercase(),
                                    ),
                            )
                            .child(render_side_panel_theme_row(
                                "sp-theme-reset-global".to_string(),
                                global_t,
                                swatch_colors_for_theme(global_t),
                                false,
                                false,
                                scope,
                                panel_fg,
                                panel_muted,
                                panel_border,
                                panel_hover,
                                panel_active,
                                reset_cb,
                                None,
                            )),
                    );
                }
            }

            wrap.into_any_element()
        }

        ThemePanelTab::Font => {
            let font_snapshot = crate::theme::terminal_appearance::system_font_snapshot(cx);
            let fonts = font_snapshot.terminal_fonts;
            let installed_families = font_snapshot.families;
            let generic_monospace = crate::theme::terminal_appearance::system_generic_monospace();
            let current_font_id = Rc::new(
                netcatty_domain::appearance::resolve_terminal_font_family_id(
                    Some(&props.current_font_family_id),
                    std::env::consts::OS,
                ),
            );
            let font_scroll = controls.read(cx).font_scroll.clone();
            let fonts_for_list = fonts.clone();
            let installed_for_list = installed_families.clone();
            let current_for_list = current_font_id.clone();
            let on_pick = on_event.clone();

            let font_list = uniform_list(
                "sp-font-virtual-list",
                fonts.len(),
                move |range, _window, _cx| {
                    range
                        .map(|ix| {
                            render_side_panel_font_row(
                                &fonts_for_list[ix],
                                false,
                                current_for_list.as_str(),
                                installed_for_list.as_slice(),
                                generic_monospace,
                                panel_fg,
                                panel_muted,
                                panel_hover,
                                panel_active,
                                on_pick.clone(),
                            )
                        })
                        .collect()
                },
            )
            .track_scroll(&font_scroll)
            .size_full();

            let mut wrap = div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .py(px(4.0))
                        .overflow_hidden()
                        .child(font_list)
                        .child(theme_panel_scrollbar(
                            "sp-font-list-scrollbar",
                            &font_scroll,
                            panel_muted,
                        )),
                );

            if props.can_reset_font_family {
                if let Some(global_font) = fonts
                    .iter()
                    .find(|f| {
                        f.id == props.global_font_family_id
                            || f.name.eq_ignore_ascii_case(&props.global_font_family_id)
                    })
                    .or_else(|| fonts.first())
                {
                    wrap = wrap.child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(panel_border)
                            .py(px(4.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .pb(px(4.0))
                                    .px(px(8.0))
                                    .text_size(px(9.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(panel_muted)
                                    .child(
                                        messages
                                            .text("terminal.themeModal.globalFont")
                                            .to_uppercase(),
                                    ),
                            )
                            .child(render_side_panel_font_row(
                                global_font,
                                true,
                                current_font_id.as_str(),
                                installed_families.as_slice(),
                                generic_monospace,
                                panel_fg,
                                panel_muted,
                                panel_hover,
                                panel_active,
                                on_event.clone(),
                            )),
                    );
                }
            }

            wrap.into_any_element()
        }

        ThemePanelTab::Custom => {
            let base_theme_for_new = builtin_theme_ref_by_id(current_theme_id)
                .map(renderer_to_domain_theme)
                .or_else(|| {
                    custom_themes
                        .iter()
                        .find(|t| t.id == current_theme_id)
                        .cloned()
                })
                .unwrap_or_else(|| renderer_to_domain_theme(&all_themes()[0]));

            let mut wrap = div()
                .w_full()
                .flex_1()
                .min_h_0()
                .py(px(4.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("sp-custom-new-theme")
                                .debug_selector(|| "sp-custom-new-theme".into())
                                .role(Role::Button)
                                .aria_label(messages.text("terminal.customTheme.new"))
                                .focusable()
                                .tab_index(0)
                                .w_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(panel_hover))
                                .on_click(move |_, window, cx| {
                                    let now_ms = chrono::Utc::now().timestamp_millis();
                                    scope.update(cx, |s| {
                                        s.editing_modal =
                                            Some(CustomThemeModalState::open_new_from_base(
                                                &base_theme_for_new,
                                                now_ms,
                                            ));
                                    });
                                    window.refresh();
                                })
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded(px(6.0))
                                        .bg(panel_fg.alpha(0.10))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Plus)
                                                .size(px(12.0))
                                                .text_color(panel_fg),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(panel_fg)
                                                .child(messages.text("terminal.customTheme.new")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(panel_muted)
                                                .child(
                                                    messages.text("terminal.customTheme.newDesc"),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("sp-custom-import-toggle")
                                .debug_selector(|| "sp-custom-import-toggle".into())
                                .role(Role::Button)
                                .aria_label(messages.text("terminal.customTheme.import"))
                                .focusable()
                                .tab_index(0)
                                .w_full()
                                .px(px(12.0))
                                .py(px(8.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(panel_hover))
                                .on_click({
                                    let on_import_ev = on_event.clone();
                                    move |_, window, cx| {
                                        prompt_and_import_itermcolors(
                                            scope,
                                            on_import_ev.clone(),
                                            window,
                                            cx,
                                        );
                                    }
                                })
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded(px(6.0))
                                        .bg(rgb(0x3b82f6).alpha(0.15))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Download)
                                                .size(px(12.0))
                                                .text_color(rgb(0x3b82f6)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(panel_fg)
                                                .child(
                                                    messages.text("terminal.customTheme.import"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(panel_muted)
                                                .child(
                                                    messages
                                                        .text("terminal.customTheme.importDesc"),
                                                ),
                                        ),
                                ),
                        )
                        .when_some(ui_state.import_status.clone(), |el, msg| {
                            el.child(
                                div()
                                    .mx(px(12.0))
                                    .my(px(4.0))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(panel_border)
                                    .bg(panel_hover)
                                    .text_size(px(10.0))
                                    .text_color(panel_muted)
                                    .child(msg),
                            )
                        }),
                );

            if !custom_themes.is_empty() {
                let custom_rows: Rc<Vec<(DomainTerminalTheme, RendererTerminalTheme, SwatchColors)>> =
                    Rc::new(
                        custom_themes
                            .iter()
                            .map(|domain| {
                                let renderer = domain_to_renderer_theme(domain);
                                let swatch = swatch_colors_for_theme(&renderer);
                                (domain.clone(), renderer, swatch)
                            })
                            .collect(),
                    );
                let custom_scroll = controls.read(cx).custom_scroll.clone();
                let active_id = Rc::new(current_theme_id.to_owned());
                let on_pick = on_event.clone();
                let count = custom_rows.len();

                wrap = wrap
                    .child(
                        div()
                            .flex_shrink_0()
                            .mt(px(8.0))
                            .mb(px(4.0))
                            .px(px(4.0))
                            .text_size(px(9.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(panel_muted)
                            .child(
                                messages
                                    .text("terminal.customTheme.yourThemes")
                                    .to_uppercase(),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(
                                uniform_list(
                                    "sp-custom-themes-virtual-list",
                                    count,
                                    move |range, _window, _cx| {
                                        range
                                            .map(|idx| {
                                                let (domain, renderer, swatch) = &custom_rows[idx];
                                                render_side_panel_theme_row(
                                                    format!("sp-custom-yours-{idx}"),
                                                    renderer,
                                                    *swatch,
                                                    active_id.as_str() == domain.id.as_str(),
                                                    true,
                                                    scope,
                                                    panel_fg,
                                                    panel_muted,
                                                    panel_border,
                                                    panel_hover,
                                                    panel_active,
                                                    on_pick.clone(),
                                                    Some(domain.clone()),
                                                )
                                            })
                                            .collect()
                                    },
                                )
                                .track_scroll(&custom_scroll)
                                .size_full(),
                            )
                            .child(theme_panel_scrollbar(
                                "sp-custom-list-scrollbar",
                                &custom_scroll,
                                panel_muted,
                            )),
                    );
            }

            wrap.into_any_element()
        }
    }
}
