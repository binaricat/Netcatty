use super::*;

/// Render the Theme & Font side panel matching `components/terminal/ThemeSidePanel.tsx`.
pub fn render_theme_side_panel(
    tokens: &NetcattyTokens,
    props: &ThemeSidePanelProps,
    on_event: ThemePanelCallback,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let scope = ThemePanelScope::mount(&props.tab_id, window, cx);
    let controls = window.use_keyed_state(
        SharedString::from(format!("theme-panel-controls-{}", props.tab_id)),
        cx,
        |_, cx| ThemePanelControls {
            focus: cx.focus_handle(),
            weight_bounds: Default::default(),
            weight_focus: cx.focus_handle().tab_stop(true),
            theme_list_state: ListState::new(0, ListAlignment::Top, px(188.0))
                .with_uniform_item_height(px(47.0)),
            theme_list_fingerprint: 0,
            theme_list_count: 0,
            font_scroll: UniformListScrollHandle::new(),
            custom_scroll: UniformListScrollHandle::new(),
        },
    );
    let messages = crate::chrome::i18n::Messages::current(cx);
    let focus_handle = controls.read(cx).focus.clone();
    // The listed choice can be an inherited host theme while the surrounding
    // terminal is following the application. Paint from the mounted panel.
    let panel_bg = tokens.terminal_bg;
    let panel_fg = tokens.terminal_fg;
    let panel_muted = tokens.terminal_muted;
    let panel_border = tokens.terminal_border;
    let panel_hover = crate::theme::mix_srgb(panel_fg, panel_bg, 0.12);
    let panel_active = crate::theme::mix_srgb(panel_fg, panel_bg, 0.16);

    let custom_themes = cx
        .try_global::<AppearanceStoreHandle>()
        .map(|h| h.0.read(cx).custom_themes().to_vec())
        .unwrap_or_default();
    let mut ui_state = scope.current(cx);
    if props.follow_app_terminal_theme && ui_state.active_tab == ThemePanelTab::Custom {
        scope.update(cx, |s| s.reconcile_follow_app(true));
        ui_state = scope.current(cx);
    }

    let follow_app = props.follow_app_terminal_theme;
    let current_theme_id = props.current_theme_id.clone();

    let builtin_themes = builtin_panel_themes(follow_app);

    let hidden_selected_theme = if !follow_app && is_ui_match_terminal_theme_id(&current_theme_id) {
        builtin_theme_ref_by_id(&current_theme_id)
    } else {
        None
    };

    let global_theme = props.can_reset_theme.then(|| {
        builtin_theme_ref_by_id(&props.global_theme_id)
            .cloned()
            .or_else(|| {
                custom_themes
                    .iter()
                    .find(|t| t.id == props.global_theme_id)
                    .map(domain_to_renderer_theme)
            })
            .unwrap_or_else(|| all_themes()[0].clone())
    });

    let footer_theme_name = builtin_theme_ref_by_id(&current_theme_id)
        .map(|t| t.name.as_str())
        .or_else(|| {
            custom_themes
                .iter()
                .find(|t| t.id == current_theme_id)
                .map(|t| t.name.as_str())
        })
        .unwrap_or(current_theme_id.as_str());
    let footer_font_name =
        crate::theme::terminal_appearance::terminal_font_family_name(&props.current_font_family_id);
    let footer_label = format!(
        "{} • {} • {:.0}px • {}",
        footer_theme_name, footer_font_name, props.current_font_size, props.current_font_weight
    );

    let tab_button = |tab: ThemePanelTab, icon: IconName, label: &'static str| -> Stateful<Div> {
        let is_active = ui_state.active_tab == tab;
        let tab_label = messages.text(match tab {
            ThemePanelTab::Theme => "terminal.themeModal.tab.theme",
            ThemePanelTab::Font => "terminal.themeModal.tab.font",
            ThemePanelTab::Custom => "terminal.themeModal.tab.custom",
        });
        let activate = move |window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            scope.update(cx, |s| {
                s.active_tab = tab;
                s.font_weight_menu_open = false;
                if tab == ThemePanelTab::Theme {
                    s.editing_modal = None;
                }
            });
            window.refresh();
        };
        div()
            .id(SharedString::from(format!("sp-theme-tab-{label}")))
            .debug_selector(move || format!("sp-theme-tab-{label}"))
            .role(Role::Button)
            .aria_label(tab_label)
            .focusable()
            .tab_index(0)
            .h(px(24.0))
            .flex_1()
            .px(px(6.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .bg(if is_active {
                panel_active
            } else {
                Hsla::transparent_black()
            })
            .text_color(if is_active { panel_fg } else { panel_muted })
            .hover(move |s| {
                if is_active {
                    s.bg(panel_active)
                } else {
                    s.bg(panel_hover)
                }
            })
            .on_click(move |_, w, cx| activate(w, cx))
            .on_key_down(move |ev, w, cx| {
                if matches!(ev.keystroke.key.as_str(), "space" | "enter") {
                    w.prevent_default();
                    activate(w, cx)
                }
            })
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .child(Icon::new(icon).size(px(12.0)))
            .child(tab_label)
    };

    let list_content = build_theme_panel_list_content(
        tokens,
        props,
        &ui_state,
        scope,
        &controls,
        messages,
        panel_bg,
        panel_fg,
        panel_muted,
        panel_border,
        panel_hover,
        panel_active,
        &custom_themes,
        builtin_themes,
        hidden_selected_theme,
        global_theme,
        &current_theme_id,
        follow_app,
        on_event.clone(),
        window,
        cx,
    );
    // Font Size + Font Weight footer controls (only in Font tab, `ThemeSidePanel.tsx:492-588`)
    let font_size = props.current_font_size;
    let on_size_dec = on_event.clone();
    let on_size_inc = on_event.clone();
    let on_size_reset = on_event.clone();
    let on_weight_reset = on_event.clone();

    let focus_for_click = focus_handle.clone();
    let weight_focus=controls.read(cx).weight_focus.clone();
    let focus_for_weight=weight_focus.clone();
    let measure_weight = controls.read(cx).weight_bounds.clone();
    // The measuring child occupies the inside of the one-pixel trigger border.
    let weight_bounds = measure_weight.get().dilate(px(1.));
    let selected_weight = FONT_WEIGHT_OPTIONS.iter().position(|(weight,_)| *weight==props.current_font_weight).unwrap_or(3);
    let weight_action = on_event.clone();
    let mut root = div()
        .id("terminal-theme-side-panel")
        .track_focus(&focus_handle)
        .relative()
        .h_full()
        .w_full()
        .bg(panel_bg)
        .text_color(panel_fg)
        .border_color(panel_border)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_key_down(move |ev, window, cx| {
            let current=scope.current(cx);
            if current.font_weight_menu_open {
                let next=match ev.keystroke.key.as_str() {
                    "down"=>Some((current.weight_index+1).min(FONT_WEIGHT_OPTIONS.len()-1)),
                    "up"=>Some(current.weight_index.saturating_sub(1)),
                    "home"=>Some(0),
                    "end"=>Some(FONT_WEIGHT_OPTIONS.len()-1),
                    "enter"|"space"=>{
                        scope.update(cx,|s|s.font_weight_menu_open=false);
                        weight_action(ThemePanelEvent::SetFontWeight(FONT_WEIGHT_OPTIONS[current.weight_index].0),window,cx);
                        cx.stop_propagation();
                        window.refresh();
                        return;
                    }
                    _=>None,
                };
                if let Some(next)=next {
                    scope.update(cx,|s|s.weight_index=next);
                    cx.stop_propagation();
                    window.refresh();
                    return;
                }
            }
            if ev.keystroke.key == "escape" {
                let mut closed = false;
                scope.update(cx, |s| {
                    closed = s.close_popovers_or_modals();
                });
                if closed {
                    cx.stop_propagation();
                    window.refresh();
                }
            }
        })
        // Outside-click dismiss for font weight dropdown
        .on_click(move |_, window, cx| {
            focus_for_click.focus(window, cx);
            let mut closed = false;
            scope.update(cx, |s| {
                if s.font_weight_menu_open {
                    s.font_weight_menu_open = false;
                    closed = true;
                }
            });
            if closed {
                window.refresh();
            }
        })
        // Inner tab bar (`TERMINAL_SIDE_PANEL_INNER_HEADER_CLASS` = h-8 / 32px)
        .child(
            div()
                .h(px(32.0))
                .pt(px(1.0))
                .px(px(6.0))
                .border_b_1()
                .border_color(panel_border)
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(tab_button(ThemePanelTab::Theme, IconName::Palette, "Theme"))
                .child(tab_button(ThemePanelTab::Font, IconName::Type, "Font"))
                .when(!follow_app, |el| {
                    el.child(tab_button(
                        ThemePanelTab::Custom,
                        IconName::Sparkles,
                        "Custom",
                    ))
                }),
        )
        // Scrollable list area
        .child(
            div()
                .id("sp-theme-scroll-area")
                .debug_selector(|| "sp-theme-scroll-area".into())
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(list_content),
        )
        // Font size control (Font tab only)
        .when(ui_state.active_tab == ThemePanelTab::Font, |el| {
            el.child(
                div()
                    .p(px(10.0))
                    .border_t_1()
                    .border_color(panel_border)
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(9.0))
                                    .line_height(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(panel_muted)
                                    .child(
                                        messages
                                            .text("terminal.themeModal.fontSize")
                                            .to_uppercase(),
                                    ),
                            )
                            .when(props.can_reset_font_size, |h| {
                                h.child(
                                    div()
                                        .id("sp-font-size-reset")
                                        .debug_selector(|| "sp-font-size-reset".into())
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(panel_fg)
                                        .cursor_pointer()
                                        .on_click(move |_, window, cx| {
                                            on_size_reset(
                                                ThemePanelEvent::ResetFontSize,
                                                window,
                                                cx,
                                            );
                                        })
                                        .child(messages.text("common.useGlobal")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .p(px(6.0))
                            .rounded(px(8.0))
                            .bg(panel_hover)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("sp-font-size-dec")
                                    .debug_selector(|| "sp-font-size-dec".into())
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(panel_border)
                                    .bg(panel_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(font_size <= MIN_FONT_SIZE, |b| b.opacity(0.3))
                                    .when(font_size > MIN_FONT_SIZE, |b| {
                                        b.cursor_pointer().on_click(move |_, window, cx| {
                                            let next = (font_size - 1.0)
                                                .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
                                            on_size_dec(
                                                ThemePanelEvent::SetFontSize(next),
                                                window,
                                                cx,
                                            );
                                            window.refresh();
                                        })
                                    })
                                    .child(Icon::new(IconName::Minus).size(px(12.0))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(18.0))
                                            .font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
                                            .font_weight(FontWeight::BOLD)
                                            .child(format!("{font_size:.0}")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(9.0))
                                            .text_color(panel_muted)
                                            .child("px"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sp-font-size-inc")
                                    .debug_selector(|| "sp-font-size-inc".into())
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(panel_border)
                                    .bg(panel_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(font_size >= MAX_FONT_SIZE, |b| b.opacity(0.3))
                                    .when(font_size < MAX_FONT_SIZE, |b| {
                                        b.cursor_pointer().on_click(move |_, window, cx| {
                                            let next = (font_size + 1.0)
                                                .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
                                            on_size_inc(
                                                ThemePanelEvent::SetFontSize(next),
                                                window,
                                                cx,
                                            );
                                            window.refresh();
                                        })
                                    })
                                    .child(Icon::new(IconName::Plus).size(px(12.0))),
                            ),
                    ),
            )
            // Font weight control with toggle-on-second-click dropdown + outside/Esc close
            .child(
                div()
                    .relative()
                    .p(px(10.0))
                    .border_t_1()
                    .border_color(panel_border)
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(9.0))
                                    .line_height(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(panel_muted)
                                    .child(
                                        messages
                                            .text("terminal.themeModal.fontWeight")
                                            .to_uppercase(),
                                    ),
                            )
                            .when(props.can_reset_font_weight, |h| {
                                h.child(
                                    div()
                                        .id("sp-font-weight-reset").debug_selector(||"sp-font-weight-reset".into())
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(panel_fg)
                                        .cursor_pointer()
                                        .on_click(move |_, window, cx| {
                                            on_weight_reset(
                                                ThemePanelEvent::ResetFontWeight,
                                                window,
                                                cx,
                                            );
                                        })
                                        .child(messages.text("common.useGlobal")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .p(px(6.0))
                            .rounded(px(8.0))
                            .bg(panel_hover)
                            .child(
                        div()
                            .id("sp-font-weight-trigger").debug_selector(||"sp-font-weight-trigger".into())
                            .track_focus(&weight_focus).tab_index(0)
                            .on_key_down(move|ev,w,cx|{
                                if !scope.current(cx).font_weight_menu_open && matches!(ev.keystroke.key.as_str(),"enter"|"space"|"up"|"down"){
                                    scope.update(cx,|s| {s.weight_index=selected_weight;s.font_weight_menu_open=true;});
                                    cx.stop_propagation();w.refresh();
                                }
                            })
                            .relative().child(canvas(move |bounds,_,_|measure_weight.set(bounds),|_,_,_,_|{}).absolute().inset_0().size_full())
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(panel_border)
                            .bg(panel_bg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(panel_hover))
                            .on_click(move |event, window, cx| {
                                // Key-down and the panel handle choosing the highlighted weight.
                                if matches!(event, ClickEvent::Keyboard(_)) {
                                    return;
                                }
                                cx.stop_propagation();
                                focus_for_weight.focus(window,cx);
                                scope.update(cx, |s| {s.weight_index=selected_weight; s.toggle_font_weight_menu();});
                                window.refresh();
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(panel_fg)
                                    .child(font_weight_label(props.current_font_weight)),
                            )
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .size(px(12.0))
                                    .text_color(panel_muted),
                            ),
                            ),
                    )
                    .when(ui_state.font_weight_menu_open, |wrap| {
                        let mut menu = div()
                            .id("sp-font-weight-menu").debug_selector(||"sp-font-weight-menu".into())
                            .w(weight_bounds.size.width).max_h((window.viewport_size().height-px(16.)).max(px(40.))).overflow_y_scroll().occlude()
                            .on_mouse_down_out(move|event,w,cx|{if !weight_bounds.contains(&event.position){scope.update(cx,|s|s.font_weight_menu_open=false);w.refresh();}})
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(panel_border)
                            .bg(panel_bg)
                            .py(px(3.0))
                            .flex()
                            .flex_col()
                            .on_click(|_, _, cx| cx.stop_propagation());
                        for (index, &(w, label)) in FONT_WEIGHT_OPTIONS.iter().enumerate() {
                            let selected = props.current_font_weight == w;
                            let on_w = on_event.clone();
                            menu = menu.child(
                                div()
                                    .id(SharedString::from(format!("sp-font-weight-opt-{w}"))).debug_selector(move||format!("sp-font-weight-opt-{w}"))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .cursor_pointer()
                                    .bg(if index == ui_state.weight_index {
                                        panel_active
                                    } else {
                                        Hsla::transparent_black()
                                    })
                                    .hover(move |s| s.bg(panel_hover))
                                    .on_click(move |_, window, cx| {
                                        scope.update(cx, |s| {
                                            s.font_weight_menu_open = false;
                                        });
                                        on_w(ThemePanelEvent::SetFontWeight(w), window, cx);
                                        window.refresh();
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(11.0))
                                    .text_color(panel_fg)
                                    .child(label)
                                    .when(selected, |row| {
                                        row.child(Icon::new(IconName::Check).size(px(11.0)))
                                    }),
                            );
                        }
                        wrap.child(deferred(anchored().anchor(Anchor::BottomLeft)
                            .position(point(weight_bounds.left(),weight_bounds.top()-px(4.)))
                            .snap_to_window_with_margin(px(8.)).child(menu))
                            .with_priority(netcatty_ui::overlay::Z_POPOVER))
                    }),
            )
        })
        // Footer selection summary (`ThemeSidePanel.tsx:591-595`)
        .child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .border_t_1()
                .border_color(panel_border)
                .flex_shrink_0()
                .child(
                    div()
                        .text_size(px(9.0))
                        .line_height(px(13.5))
                        .text_color(panel_muted)
                        .truncate()
                        .child(footer_label),
                ),
        );

    // Optional CustomThemeModal overlay
    if let Some(edit_modal) = ui_state.editing_modal.as_ref() {
        if edit_modal.open {
            let on_ev_for_modal = on_event.clone();
            let active_tid = props.current_theme_id.clone();
            let modal_cb = Rc::new(
                move |action: CustomThemeModalAction, window: &mut Window, cx: &mut App| {
                    match action {
                        CustomThemeModalAction::UpdateName(name) => {
                            scope.update(cx, |s| {
                                if let Some(ref mut m) = s.editing_modal {
                                    m.update_name(name);
                                }
                            });
                        }
                        CustomThemeModalAction::ToggleType => {
                            scope.update(cx, |s| {
                                if let Some(ref mut m) = s.editing_modal {
                                    m.toggle_type();
                                }
                            });
                        }
                        CustomThemeModalAction::ToggleForegroundIntense(enabled) => {
                            scope.update(cx, |s| {
                                if let Some(ref mut m) = s.editing_modal {
                                    m.set_foreground_intense_enabled(enabled);
                                }
                            });
                        }
                        CustomThemeModalAction::PickColor(field, hex) => {
                            scope.update(cx, |s| {
                                if let Some(ref mut m) = s.editing_modal {
                                    m.set_color(field, &hex);
                                }
                            });
                        }
                        CustomThemeModalAction::Save => {
                            let saved = scope.current(cx).editing_modal;
                            if let Some(m) = saved {
                                let theme = m.editing_theme.clone();
                                let tid = theme.id.clone();
                                if let Some(handle) =
                                    cx.try_global::<AppearanceStoreHandle>().cloned()
                                {
                                    let result = handle.0.update(cx, |store, cx| {
                                        if m.is_new {
                                            store.add_custom_theme(theme, cx)
                                        } else {
                                            store.save_edited_custom_theme(
                                                &m.original_theme,
                                                theme,
                                                cx,
                                            )
                                        }
                                    });
                                    if let Err(error) = result {
                                        scope.update(cx, |s| {
                                            if let Some(editor) = s.editing_modal.as_mut() {
                                                editor.error = Some(error.clone())
                                            }
                                        });
                                        crate::chrome::overlays::toast_error(error, None);
                                        window.refresh();
                                        return;
                                    }
                                }
                                if m.is_new || active_tid == tid {
                                    on_ev_for_modal(ThemePanelEvent::SelectTheme(tid), window, cx);
                                }
                            }
                            scope.update(cx, |s| {
                                s.editing_modal = None;
                            });
                        }
                        CustomThemeModalAction::Delete(tid) => {
                            if let Some(handle) = cx.try_global::<AppearanceStoreHandle>().cloned()
                            {
                                if let Err(error) = handle
                                    .0
                                    .update(cx, |store, cx| store.delete_custom_theme(&tid, cx))
                                {
                                    crate::chrome::overlays::toast_error(error, None);
                                    return;
                                }
                            }
                            if active_tid == tid {
                                let fallback = all_themes()[0].id.clone();
                                on_ev_for_modal(ThemePanelEvent::SelectTheme(fallback), window, cx);
                            }
                            scope.update(cx, |s| {
                                s.editing_modal = None;
                            });
                        }
                        CustomThemeModalAction::Cancel => {
                            scope.update(cx, |s| {
                                s.editing_modal = None;
                            });
                        }
                    }
                    window.refresh();
                },
            );
            root = root.child(render_custom_theme_modal(
                tokens, edit_modal, modal_cb, window, cx,
            ));
        }
    }

    root.into_any_element()
}

