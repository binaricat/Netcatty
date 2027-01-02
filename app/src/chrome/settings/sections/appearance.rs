use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) fn render_appearance_tab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let topic = view.topic(SettingsTab::Appearance);
    let input_owner = window.window_handle().window_id();
    let (
        tokens,
        theme_mode,
        resolved_mode,
        active_palette,
        accent_mode,
        custom_accent,
        window_opacity_pct,
        window_background_blur,
        ui_language,
    ) = {
        let store = view.appearance.read(cx);
        (
            view.tokens(cx),
            store.theme_mode,
            store.resolved_mode(),
            store.active_palette(),
            store.accent_mode,
            store.custom_accent.clone(),
            store.window_opacity_pct(),
            store.window_background_blur,
            store.ui_language,
        )
    };
    #[cfg(not(target_os = "macos"))]
    let _ = window_background_blur;
    let ui = to_ui_tokens(&tokens);
    let messages = crate::chrome::i18n::Messages::for_locale(ui_language);
    let is_dark = resolved_mode == ResolvedThemeMode::Dark;
    let visible_palettes = ui_themes_for_mode(resolved_mode);
    let packs = &view.appearance.read(cx).plugin_packs;
    let selected_pack = packs.selected(resolved_mode);
    let swatch = |id: String, name: SharedString, bg: Hsla, check: Hsla, selected: bool| {
        let ring = tokens.ring;
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .focusable().tab_index(0).role(Role::Button)
            .aria_label(name.clone()).aria_selected(selected)
            .size(px(24.)).rounded(px(RADIUS_FULL)).bg(bg)
            .when(selected, |el| el.border_2().border_color(tokens.foreground))
            .when(!selected, |el| el.border_1().border_color(tokens.border.alpha(0.75)))
            .focus_visible(move |el| el.border_2().border_color(ring))
            .flex().items_center().justify_center().cursor_pointer()
            .tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(name.clone()).build(window, cx))
            .when(selected, |el| el.child(Icon::new(IconName::Check).size(px(11.)).text_color(check)))
    };
    let mut swatches = Vec::new();
    for preset in visible_palettes {
        let id = preset.id;
        let check = resolve_readable_foreground_for_hsl(
            preset.tokens.background,
            if is_dark { "0 0% 100%" } else { "0 0% 0%" },
        );
        swatches.push(swatch(
            format!("ui-theme-swatch-{id}"), preset.name.into(),
            hsl_from_token(preset.tokens.background), hsl_from_token(check),
            selected_pack.is_none() && active_palette.id == id,
        ).on_click(cx.listener(move |this, _, _, cx| this.choose_builtin(id, cx))));
    }
    if view.sidepanel_controller.is_some() {
        for entry in packs.entries.iter().filter(|e| e.palette.dark == is_dark) {
            let reference = entry.reference.clone();
            swatches.push(swatch(
                format!("plugin-theme-swatch-{}", entry.key()), entry.name().into(),
                rgb(entry.palette.colors["background"]).into(), rgb(entry.palette.colors["foreground"]).into(),
                selected_pack == Some(&reference),
            ).on_click(cx.listener(move |this, _, _, cx| {
                this.apply_theme_pack(Some(reference.clone()), cx);
            })));
        }
    }

    let opacity_presets: &[(u8, f32, &str)] = &[
        (100, 1.0, "100%"),
        (85, 0.85, "85%"),
        (70, 0.70, "70%"),
    ];

    let custom_accent_label = OFFICIAL_ACCENT_PRESETS
        .iter()
        .find(|p| p.hsl == custom_accent.as_str())
        .map(|p| p.name)
        .unwrap_or_else(|| messages.text("settings.appearance.customColor"));

    let mut ui_theme_rows = vec![
        setting_row(
            &tokens,
            messages.text("settings.appearance.theme"),
            None,
            NcSegmentedControl::new(
                "appearance-theme-mode-seg",
                vec![
                    NcSegmentItem::new("light", messages.text("settings.appearance.theme.light")).icon(IconName::Sun),
                    NcSegmentItem::new("system", messages.text("settings.appearance.theme.system")).icon(IconName::Monitor),
                    NcSegmentItem::new("dark", messages.text("settings.appearance.theme.dark")).icon(IconName::Moon),
                ],
                theme_mode.id(),
                &ui,
            )
            .full_width(false)
            .item_height(20.0)
            // Electron `SettingsAppearanceTab.tsx:346`: `border border-border bg-muted/50 p-0.5`.
            .track(ui.muted.alpha(0.5))
            .border(tokens.border)
            .on_select(view_value_cb(cx, |this, id: SharedString, _, cx| {
                let mode = match id.as_ref() {
                    "light" => ThemeModePreference::Light,
                    "dark" => ThemeModePreference::Dark,
                    _ => ThemeModePreference::System,
                };
                this.appearance
                    .update(cx, |store, cx| store.set_theme_mode(mode, cx));
                this.persist_settings(&*cx);
            })),
        ).at_setting("appearance-theme", view, cx),
        // Built-in and enabled plugin palettes for the resolved mode.
        div()
            .w_full()
            .py(px(12.0))
            .gap(px(16.0))
            .flex()
            .flex_row()
            .items_start()
            .justify_between()
            .child(
                div().flex_shrink_0().pt(px(2.)).text_size(px(14.)).font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.foreground).child(messages.text(if is_dark{"settings.appearance.themeColor.dark"}else{"settings.appearance.themeColor.light"}))
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.0))
                    .children(swatches),
            )
            .at_setting("appearance-theme-color", view, cx),
        setting_row(
            &tokens,
            messages.text("settings.appearance.accentColor.mode"),
            Some(messages.text("settings.appearance.accentColor.mode.desc")),
            render_toggle(
                "appearance-custom-accent-toggle",
                &tokens,
                accent_mode == AccentMode::Custom,
                |this, _, cx| {
                    this.appearance.update(cx, |store, cx| {
                        let next = if store.accent_mode == AccentMode::Custom {
                            AccentMode::Theme
                        } else {
                            AccentMode::Custom
                        };
                        store.set_accent_mode(next, cx);
                    });
                    this.persist_settings(&*cx);
                },
                cx,
            ),
        ).at_setting("appearance-accent-mode", view, cx),
    ];

    if view.sidepanel_controller.is_some() {
        if let Some(row) = super::super::theme_pack_picker::feedback(view, &tokens, cx) {
            ui_theme_rows.insert(2, row);
        }
    }
    if accent_mode == AccentMode::Custom {
        let custom_accent_state = UiInputRegistry::ensure(
            "settings.appearance.custom_accent_hex",
            &custom_accent,
            "#3b82f6 or 221.2 83.2% 53.3%",
            window,
            &mut *cx,
        );
        let current_accent_color = hsl_from_token(&custom_accent);
        ui_theme_rows.push(
            div()
                .w_full()
                .py(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .child(format!("{} · {custom_accent_label}", messages.text("settings.appearance.accentColor.custom"))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .children(OFFICIAL_ACCENT_PRESETS.iter().map(|preset| {
                            let name = preset.name;
                            let hsl_val = preset.hsl;
                            let color = hsl_from_token(hsl_val);
                            let selected = custom_accent.as_str() == hsl_val;
                            let check_fg = hsl_from_token(resolve_readable_foreground_for_hsl(
                                hsl_val,
                                "0 0% 100%",
                            ));
                            div()
                                .id(SharedString::from(format!("accent-swatch-{name}")))
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded(px(RADIUS_FULL))
                                .bg(color)
                                .when(selected, |el| {
                                    el.border_2().border_color(tokens.foreground)
                                })
                                .when(!selected, |el| {
                                    el.border_1().border_color(transparent_black())
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(name).build(window, cx))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.state.custom_accent_error = None;
                                    UiInputRegistry::set_value(
                                        "settings.appearance.custom_accent_hex",
                                        hsl_val,
                                        window,
                                        &mut *cx,
                                    );
                                    this.appearance.update(cx, |store, cx| {
                                        store.set_custom_accent(hsl_val, cx)
                                    });
                                    this.persist_settings(&*cx);
                                }))
                                .when(selected, |el| {
                                    el.child(
                                        Icon::new(IconName::Check)
                                            .size(px(11.0))
                                            .text_color(check_fg),
                                    )
                                })
                        })),
                )
                // Custom Accent Hex / HSL NcInput
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child({
                            let settings = cx.weak_entity();
                            div()
                                .id("appearance-custom-accent-picker")
                                .debug_selector(|| "appearance-custom-accent-picker".into())
                                .flex_shrink_0()
                                .child(netcatty_terminal::chrome::render_keyword_color_picker(
                                    "appearance-custom-accent-color-picker".into(),
                                    current_accent_color,
                                    messages.text("settings.appearance.accentColor.custom").to_string(),
                                    move |hex, window, cx| {
                                        let _ = settings.update(cx, |this, cx| {
                                            if let Some(hsl_token) = parse_hex_or_hsl_to_token(&hex) {
                                                this.state.custom_accent_error = None;
                                                UiInputRegistry::set_value(
                                                    "settings.appearance.custom_accent_hex",
                                                    &hsl_token,
                                                    window,
                                                    &mut *cx,
                                                );
                                                this.appearance.update(cx, |store, cx| {
                                                    store.set_accent_mode(AccentMode::Custom, cx);
                                                    store.set_custom_accent(&hsl_token, cx);
                                                });
                                                this.persist_settings(&*cx);
                                                cx.notify();
                                            }
                                        });
                                    },
                                    window,
                                    cx,
                                ))
                        })
                        .child(
                            div().flex_1().min_w_0().child(
                                NcInput::new(&custom_accent_state, &ui)
                                    .size(NcInputSize::Compact)
                                    .monospace(true)
                                    .error(view.state.custom_accent_error.is_some()),
                            ),
                        )
                        .child(
                            NcButton::new("appearance-apply-accent-hex", &ui)
                                .variant(NcButtonVariant::Default)
                                .size(NcButtonSize::Compact)
                                .label(messages.text("common.apply"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let raw = UiInputRegistry::value(input_owner,
                                        "settings.appearance.custom_accent_hex",
                                        &*cx,
                                    );
                                    if let Some(hsl_token) = parse_hex_or_hsl_to_token(&raw) {
                                        this.state.custom_accent_error = None;
                                        this.appearance.update(cx, |store, cx| {
                                            store.set_accent_mode(AccentMode::Custom, cx);
                                            store.set_custom_accent(&hsl_token, cx);
                                        });
                                        this.persist_settings(&*cx);
                                    } else {
                                        this.state.custom_accent_error = Some(
                                            crate::chrome::i18n::Messages::current(cx).text("settings.appearance.invalidAccent")
                                                .to_string(),
                                        );
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .when_some(view.state.custom_accent_error.clone(), |el, err| {
                    el.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.destructive)
                            .child(err),
                    )
                })
                .into_any_element(),
        );
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(20.0))
        // Language & Interface Font (+ Custom UI Font-Family NcInput)
        .children(topic.shows(Topic::Interface).then(|| section_block(
            &tokens,
            messages.text("settings.appearance.language"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.appearance.language"),
                        Some(messages.text("settings.appearance.language.desc")),
                        render_select_dropdown(
                            "appearance-language",
                            view,
                            &tokens,
                            resolve_supported_locale(ui_language),
                            SUPPORTED_UI_LOCALES,
                            160.0,
                            |this, chosen, _, cx| {
                                let resolved = resolve_supported_locale(chosen.as_ref());
                                this.appearance
                                    .update(cx, |store, cx| store.set_ui_language(resolved, cx));
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-language", view, cx),
                    super::super::cjk_font::interface(view,&tokens,cx),
                ],
            ),
        )))
        // Window Opacity (continuous interactive NcSlider 50..=100) + macOS Frosted glass
        .children(topic.shows(Topic::Interface).then(|| section_block(
            &tokens,
            messages.text("settings.appearance.windowOpacity"),
            setting_card(&tokens, {
                #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
                let mut rows = vec![setting_row(
                    &tokens,
                    messages.text("settings.appearance.windowOpacity"),
                    Some(messages.text("settings.appearance.windowOpacity.desc")),
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div().w(px(104.0)).child(
                                        NcSlider::new(
                                            "appearance-opacity-slider",
                                            window_opacity_pct as f32,
                                            50.0,
                                            100.0,
                                            &ui,
                                        )
                                        .step(1.0)
                                        .on_change(view_value_cb(cx, |this, pct: f32, _, cx| {
                                            let opacity = (pct / 100.0).clamp(0.5, 1.0);
                                            this.appearance.update(cx, |store, cx| {
                                                store.set_window_opacity(opacity, cx)
                                            });
                                            this.persist_settings(&*cx);
                                        })),
                                    ),
                                )
                                .child(
                                    div()
                                        .w(px(40.0))
                                        .text_right()
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(12.5))
                                        .text_color(tokens.muted_foreground)
                                        .child(format!("{window_opacity_pct}%")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .children(opacity_presets.iter().copied().map(
                                    |(pct, val, label)| {
                                        let active = window_opacity_pct == pct;
                                        NcButton::new(
                                            SharedString::from(format!(
                                                "opacity-preset-{pct}"
                                            )),
                                            &ui,
                                        )
                                        .variant(if active {
                                            NcButtonVariant::Default
                                        } else {
                                            NcButtonVariant::Outline
                                        })
                                        .size(NcButtonSize::Xs)
                                        .height(px(26.)).width(px(if pct == 100 {52.} else {46.}))
                                        .label(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.appearance.update(cx, |store, cx| {
                                                store.set_window_opacity(val, cx)
                                            });
                                            this.persist_settings(&*cx);
                                        }))
                                    },
                                )),
                        ),
                ).at_setting("appearance-window-opacity", view, cx)];
                #[cfg(target_os = "macos")]
                rows.push(setting_row(
                    &tokens,
                    messages.text("settings.appearance.windowBackgroundBlur"),
                    Some(messages.text("settings.appearance.windowBackgroundBlur.desc")),
                    render_toggle(
                        "appearance-window-background-blur",
                        &tokens,
                        window_background_blur,
                        |this, _, cx| {
                            this.appearance.update(cx, |store, cx| {
                                store.set_window_background_blur(
                                    !store.window_background_blur,
                                    cx,
                                );
                            });
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).at_setting("appearance-window-background-blur", view, cx));
                rows
            }),
        )))
        .children(topic.shows(Topic::Interface).then(||
            render_chrome_sizing_section(view, &tokens, messages, cx)
        ))
        // UI Theme
        .children(topic.shows(Topic::Theme).then(|| section_block(
            &tokens,
            messages.text("settings.appearance.uiTheme"),
            setting_card(&tokens, ui_theme_rows),
        )))
        // App Icon
        .children(topic.shows(Topic::Theme).then(|| section_block(
            &tokens,
            messages.text("settings.appearance.appIcon"),
            div().id("appearance-app-icon").debug_selector(||"appearance-app-icon".into()).flex().flex_col().gap(px(16.)).px(px(16.)).py(px(12.))
                .rounded(px(8.)).border_1().border_color(tokens.border).bg(tokens.card)
                .child(div().text_size(px(12.)).text_color(tokens.muted_foreground)
                    .child(messages.text("settings.appearance.appIcon.desc")))
                .child(div().flex().flex_col().gap(px(12.)).children(crate::app_icon::GROUPS.iter().map(|(key, variants)| {
                    div().flex().flex_col().gap(px(6.)).child(div().text_size(px(11.)).text_color(tokens.muted_foreground)
                        .child(messages.text(key))).child(div().flex().flex_wrap().gap(px(8.)).children(variants.iter().map(|variant| {
                        let selected = view.state.app_icon_variant == variant.id;
                        let label = messages.text(variant.label);
                        div().id(SharedString::from(format!("app-icon-variant-{}", variant.id)))
                            .debug_selector(move || format!("app-icon-variant-{}", variant.id))
                            .group("icon-choice").focusable().tab_index(0).role(Role::Button).aria_label(label).relative().size(px(44.)).flex_none()
                            .cursor_pointer().opacity(if selected { 1. } else { 0.9 })
                            .hover(|el| el.opacity(1.)).tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(label).build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !crate::app_icon::select(variant, cx) { return; }
                                this.state.app_icon_variant = variant.id;
                                this.persist_settings(cx);
                                cx.notify();
                            })).child(div().absolute().inset(px(if selected { -1.1 } else { 0. })).rounded(px(12.)).overflow_hidden()
                                .group_hover("icon-choice", |art| art.inset(px(-1.1)))
                                .child(img(variant.thumbnail).size_full().object_fit(ObjectFit::Cover))
                                .when(selected, |el| el.child(div().absolute().inset_0().flex().items_center().justify_center()
                                    .bg(black().alpha(0.2)).child(Icon::new(IconName::Check).size(px(14.)).text_color(white())))))
                    })))
                }))),
        ).at_setting("appearance-app-icon", view, cx)))
        // Vault appearance
        .children(topic.shows(Topic::Vault).then(|| section_block(
            &tokens,
            messages.text("settings.vault.title"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.showRecentHosts"),
                        Some(messages.text("settings.vault.showRecentHostsDesc")),
                        render_toggle(
                            "appearance-show-recent",
                            &tokens,
                            view.state.show_recent_hosts,
                            |this, _, cx| {
                                this.state.show_recent_hosts = !this.state.show_recent_hosts;
                                this.persist_settings(&*cx);
                                crate::chrome::vault::HostListPreferences::publish(
                                    this.state.show_recent_hosts, this.state.show_only_ungrouped_root,
                                    this.state.select_before_connect, this.state.show_sftp_tab, cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-vault-show-recent", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.selectBeforeConnect"),
                        Some(messages.text("settings.vault.selectBeforeConnectDesc")),
                        render_toggle(
                            "appearance-select-before-connect",
                            &tokens,
                            view.state.select_before_connect,
                            |this, _, cx| {
                                this.state.select_before_connect = !this.state.select_before_connect;
                                this.persist_settings(&*cx);
                                crate::chrome::vault::HostListPreferences::publish(
                                    this.state.show_recent_hosts, this.state.show_only_ungrouped_root,
                                    this.state.select_before_connect, this.state.show_sftp_tab, cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-vault-select-before-connect", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.showOnlyUngroupedHostsInRoot"),
                        Some(messages.text("settings.vault.showOnlyUngroupedHostsInRootDesc")),
                        render_toggle(
                            "appearance-ungrouped-root",
                            &tokens,
                            view.state.show_only_ungrouped_root,
                            |this, _, cx| {
                                this.state.show_only_ungrouped_root =
                                    !this.state.show_only_ungrouped_root;
                                this.persist_settings(&*cx);
                                crate::chrome::vault::HostListPreferences::publish(
                                    this.state.show_recent_hosts, this.state.show_only_ungrouped_root,
                                    this.state.select_before_connect, this.state.show_sftp_tab, cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-vault-ungrouped-root", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.showSftpTab"),
                        Some(messages.text("settings.vault.showSftpTabDesc")),
                        render_toggle(
                            "appearance-show-sftp-tab",
                            &tokens,
                            view.state.show_sftp_tab,
                            |this, _, cx| {
                                this.state.show_sftp_tab = !this.state.show_sftp_tab;
                                this.persist_settings(&*cx);
                                crate::chrome::vault::HostListPreferences::publish(
                                    this.state.show_recent_hosts, this.state.show_only_ungrouped_root,
                                    this.state.select_before_connect, this.state.show_sftp_tab, cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-vault-show-sftp-tab", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.showHostTreeSidebar"),
                        Some(messages.text("settings.vault.showHostTreeSidebarDesc")),
                        render_toggle(
                            "appearance-show-host-tree",
                            &tokens,
                            view.state.show_host_tree_sidebar,
                            |this, _, cx| {
                                this.state.show_host_tree_sidebar =
                                    !this.state.show_host_tree_sidebar;
                                crate::chrome::vault::HostListPreferences::set_show_host_tree_sidebar(this.state.show_host_tree_sidebar, cx);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-vault-host-tree", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.removeTopTabsDragArea"),
                        Some(messages.text("settings.vault.removeTopTabsDragAreaDesc")),
                        render_toggle(
                            "appearance-remove-drag-area",
                            &tokens,
                            view.state.remove_top_tabs_drag_area,
                            |this, _, cx| {
                                this.state.remove_top_tabs_drag_area =
                                    !this.state.remove_top_tabs_drag_area;
                                cx.set_global(crate::chrome::top_tabs::RemoveDragArea(this.state.remove_top_tabs_drag_area));
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-vault-remove-top-tabs-drag-area", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.autoImportSystemKnownHosts"),
                        Some(messages.text("settings.vault.autoImportSystemKnownHostsDesc")),
                        render_toggle(
                            "appearance-auto-known-hosts",
                            &tokens,
                            view.state.auto_import_known_hosts,
                            |this, _, cx| {
                                this.state.auto_import_known_hosts =
                                    !this.state.auto_import_known_hosts;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("appearance-vault-auto-import-known-hosts", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.notesFont"),
                        Some(messages.text("settings.vault.notesFontDesc")),
                        super::super::cjk_font::notes(view, &tokens, cx),
                    ).at_setting("appearance-vault-notes-font", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.notesFontSize"),
                        Some(messages.text("settings.vault.notesFontSizeDesc")),
                        notes_size("appearance-notes-font-size", &tokens, view.state.notes_font_size, 12, |s, v| s.notes_font_size = v, cx),
                    ).at_setting("appearance-vault-notes-font-size", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.vault.notesCodeFontSize"),
                        Some(messages.text("settings.vault.notesCodeFontSizeDesc")),
                        notes_size("appearance-notes-code-font-size", &tokens, view.state.notes_code_font_size, 10, |s, v| s.notes_code_font_size = v, cx),
                    ).at_setting("appearance-vault-notes-code-font-size", view, cx),
                ],
            ),
        )))
}

// ============================================================================
// 4. Terminal (`04-terminal.png` 1:1 + 198 Themes Browser + Keyword Highlights)
// ============================================================================

pub(super) fn terminal_theme_preview_button(
    id: &'static str,
    theme: netcatty_terminal::themes::TerminalTheme,
    filter: TerminalThemeFilter,
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let color =
        |hex: &str| netcatty_terminal::themes::parse_hex_hsla(hex).unwrap_or(tokens.foreground);
    let hover = tokens.accent.alpha(0.5);
    let prompt = || {
        div()
            .font_family("monospace")
            .text_size(px(8.))
            .text_color(color(&theme.ansi[2]))
            .child("$")
    };
    let sample = div()
        .w(px(80.))
        .h(px(56.))
        .flex_none()
        .rounded(px(8.))
        .border_1()
        .border_color(tokens.border.alpha(0.5))
        .bg(color(&theme.background))
        .flex()
        .flex_col()
        .justify_center()
        .items_start()
        .pl(px(8.))
        .gap(px(2.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(prompt())
                .child(
                    div()
                        .font_family("monospace")
                        .text_size(px(8.))
                        .text_color(color(&theme.ansi[4]))
                        .child("ls"),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(2.))
                .child(
                    div()
                        .h(px(4.))
                        .w(px(12.))
                        .rounded_full()
                        .bg(color(&theme.ansi[6])),
                )
                .child(
                    div()
                        .h(px(4.))
                        .w(px(16.))
                        .rounded_full()
                        .bg(color(&theme.ansi[5])),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(prompt())
                .child(
                    div()
                        .w(px(6.))
                        .h(px(8.))
                        .bg(color(&theme.cursor))
                        .with_animation(
                            (ElementId::from(id), "cursor"),
                            Animation::new(std::time::Duration::from_secs(2)).repeat(),
                            |el, t| el.opacity(1. - 0.5 * (1. - (2. * t - 1.).abs())),
                        ),
                ),
        );
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(format!("{} {}", theme.name, messages.text("settings.terminal.theme.selectButton")))
        .focusable()
        .tab_index(0)
        .focus_visible({
            let ring = tokens.ring;
            move |style| style.border_color(ring)
        })
        .w_full()
        .flex()
        .items_center()
        .gap(px(16.))
        .p(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.card)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .child(sample)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(theme.name),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(tokens.muted_foreground)
                        .child(if theme.is_dark { "Dark" } else { "Light" }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.terminal.theme.selectButton"))
                .child(Icon::new(IconName::ChevronRight).size(px(16.))),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.terminal_theme_picker_open = true;
            this.state.terminal_theme_filter = filter;
            cx.notify();
        }))
}

pub(super) fn terminal_range(
    id: &'static str,
    tokens: &NetcattyTokens,
    value: u8,
    range: std::ops::RangeInclusive<u8>,
    suffix: &'static str,
    update: fn(&mut super::super::SettingsState, u8),
    cx: &Context<SettingsWindowView>,
) -> AnyElement {
    let min = *range.start();
    let max = *range.end();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div().debug_selector(move || id.into()).w(px(96.)).child(
                NcSlider::new(
                    id,
                    value.into(),
                    min.into(),
                    max.into(),
                    &to_ui_tokens(tokens),
                )
                .step(1.)
                .on_change(view_value_cb(cx, move |view, value: f32, _, cx| {
                    update(&mut view.state, (value.round() as u8).clamp(min, max));
                    view.publish_terminal_text_options(cx);
                    view.persist_settings(cx);
                })),
            ),
        )
        .child(
            div()
                .w(px(24.))
                .text_center()
                .text_size(px(14.))
                .text_color(tokens.muted_foreground)
                .child(format!("{value}{suffix}")),
        )
        .into_any_element()
}


fn apply_chrome_sizing_change(
    view: &mut SettingsWindowView,
    mutate: impl FnOnce(&mut netcatty_ui::chrome_sizing::UiChromeSizing),
    cx: &mut Context<SettingsWindowView>,
) {
    use netcatty_ui::chrome_sizing::{
        GlobalUiChromeSizing, UiChromeSizing, UI_CHROME_SIZING_STORAGE_KEY,
    };
    let mut next = GlobalUiChromeSizing::current(cx);
    mutate(&mut next);
    let next = next.sanitized();
    GlobalUiChromeSizing::set(next, cx);
    if let Some(rt) = view.settings_runtime.as_mut() {
        let _ = rt.update_local_ui::<UiChromeSizing>(UI_CHROME_SIZING_STORAGE_KEY, |slot| {
            *slot = next;
        });
    }
    cx.notify();
}

fn chrome_sizing_slider(
    id: &'static str,
    tokens: &NetcattyTokens,
    value: f32,
    min: f32,
    max: f32,
    update: fn(&mut netcatty_ui::chrome_sizing::UiChromeSizing, f32),
    cx: &Context<SettingsWindowView>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div().debug_selector(move || id.into()).w(px(112.)).child(
                NcSlider::new(id, value, min, max, &to_ui_tokens(tokens))
                    .step(1.)
                    .on_change(view_value_cb(cx, move |view, next: f32, _, cx| {
                        apply_chrome_sizing_change(view, |s| update(s, next), cx);
                    })),
            ),
        )
        .child(
            div()
                .w(px(40.))
                .text_right()
                .text_size(px(14.))
                .text_color(tokens.muted_foreground)
                .child(format!("{}px", value.round() as u32)),
        )
        .into_any_element()
}

fn render_chrome_sizing_section(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    use netcatty_ui::chrome_sizing::{
        GlobalUiChromeSizing, UiChromeSizing, MAX_SECONDARY_FONT_SIZE, MAX_SECONDARY_ICON_SIZE,
        MAX_TOP_TAB_FONT_SIZE, MAX_TOP_TAB_ICON_SIZE, MIN_SECONDARY_FONT_SIZE,
        MIN_SECONDARY_ICON_SIZE, MIN_TOP_TAB_FONT_SIZE, MIN_TOP_TAB_ICON_SIZE,
    };

    let sizing = GlobalUiChromeSizing::current(cx);
    let expanded = view.chrome_sizing_expanded;
    let is_custom = !sizing.is_default();
    let hover_bg = tokens.accent.alpha(0.4);

    let header = div()
        .id("appearance-chrome-sizing-toggle")
        .debug_selector(|| "appearance-chrome-sizing-toggle".into())
        .w_full()
        .py(px(12.0))
        .px(px(16.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(cx.listener(|this, _, _, cx| {
            this.chrome_sizing_expanded = !this.chrome_sizing_expanded;
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .flex_1()
                .child(
                    Icon::new(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(px(14.0))
                    .text_color(tokens.muted_foreground),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.foreground)
                                .child(messages.text("settings.appearance.chromeSizing.title")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(messages.text("settings.appearance.chromeSizing.desc")),
                        ),
                ),
        )
        .when(is_custom, |row| {
            row.child(
                div()
                    .id("appearance-chrome-sizing-reset")
                    .debug_selector(|| "appearance-chrome-sizing-reset".into())
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(tokens.border)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.foreground)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        apply_chrome_sizing_change(this, |s| *s = UiChromeSizing::default(), cx);
                    }))
                    .child(messages.text("settings.appearance.chromeSizing.reset")),
            )
        });

    let mut card = div()
        .w_full()
        .rounded(px(10.0))
        .border_1()
        .border_color(tokens.border.alpha(0.6))
        .bg(tokens.card)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header);

    if expanded {
        let mut rows = vec![
            setting_row(
                tokens,
                messages.text("settings.appearance.chromeSizing.topTabFont"),
                Some(messages.text("settings.appearance.chromeSizing.topTabFontDesc")),
                chrome_sizing_slider(
                    "appearance-chrome-top-tab-font",
                    tokens,
                    sizing.top_tab_font_size(),
                    MIN_TOP_TAB_FONT_SIZE,
                    MAX_TOP_TAB_FONT_SIZE,
                    |s, v| s.top_tab_font_size = v,
                    cx,
                ),
            ),
            setting_row(
                tokens,
                messages.text("settings.appearance.chromeSizing.topTabIcon"),
                Some(messages.text("settings.appearance.chromeSizing.topTabIconDesc")),
                chrome_sizing_slider(
                    "appearance-chrome-top-tab-icon",
                    tokens,
                    sizing.top_tab_icon_size(),
                    MIN_TOP_TAB_ICON_SIZE,
                    MAX_TOP_TAB_ICON_SIZE,
                    |s, v| s.top_tab_icon_size = v,
                    cx,
                ),
            ),
            setting_row(
                tokens,
                messages.text("settings.appearance.chromeSizing.syncSecondary"),
                Some(messages.text("settings.appearance.chromeSizing.syncSecondaryDesc")),
                render_toggle(
                    "appearance-chrome-sync-secondary",
                    tokens,
                    sizing.sync_secondary_chrome,
                    |this, _, cx| {
                        apply_chrome_sizing_change(
                            this,
                            |s| s.sync_secondary_chrome = !s.sync_secondary_chrome,
                            cx,
                        );
                    },
                    cx,
                ),
            ),
        ];
        if !sizing.sync_secondary_chrome {
            rows.push(setting_row(
                tokens,
                messages.text("settings.appearance.chromeSizing.secondaryFont"),
                Some(messages.text("settings.appearance.chromeSizing.secondaryFontDesc")),
                chrome_sizing_slider(
                    "appearance-chrome-secondary-font",
                    tokens,
                    sizing.effective_secondary_font_size(),
                    MIN_SECONDARY_FONT_SIZE,
                    MAX_SECONDARY_FONT_SIZE,
                    |s, v| s.secondary_font_size = v,
                    cx,
                ),
            ));
            rows.push(setting_row(
                tokens,
                messages.text("settings.appearance.chromeSizing.secondaryIcon"),
                Some(messages.text("settings.appearance.chromeSizing.secondaryIconDesc")),
                chrome_sizing_slider(
                    "appearance-chrome-secondary-icon",
                    tokens,
                    sizing.effective_secondary_icon_size(),
                    MIN_SECONDARY_ICON_SIZE,
                    MAX_SECONDARY_ICON_SIZE,
                    |s, v| s.secondary_icon_size = v,
                    cx,
                ),
            ));
        }
        card = card.child(
            div()
                .w_full()
                .border_t_1()
                .border_color(tokens.border.alpha(0.6))
                .px(px(16.0))
                .flex()
                .flex_col()
                .children(rows),
        );
    }

    section_block(
        tokens,
        messages.text("settings.appearance.chromeSizing.section"),
        card,
    )
    .at_setting("appearance-chrome-sizing", view, cx)
}

fn notes_size(
    id: &'static str,
    tokens: &NetcattyTokens,
    value: u8,
    min: u8,
    update: fn(&mut super::super::SettingsState, u8),
    cx: &Context<SettingsWindowView>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div().debug_selector(move || id.into()).w(px(112.)).child(
                NcSlider::new(id, value.into(), min.into(), 22., &to_ui_tokens(tokens))
                    .step(1.)
                    .on_change(view_value_cb(cx, move |view, value: f32, _, cx| {
                        update(&mut view.state, (value.round() as u8).clamp(min, 22));
                        view.persist_settings(cx);
                    })),
            ),
        )
        .child(
            div()
                .w(px(40.))
                .text_right()
                .text_size(px(14.))
                .text_color(tokens.muted_foreground)
                .child(format!("{value}px")),
        )
        .into_any_element()
}
