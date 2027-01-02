use super::super::keyboard::Row;
use super::super::terminal_scrollback::TerminalNumber;
use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) fn render_terminal_tab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);

    let local_start_dir_state = UiInputRegistry::ensure(
        "settings.terminal.local_start_dir",
        &view.state.terminal_local_start_dir,
        messages.text("settings.terminal.localShell.startDir.placeholder"),
        window,
        &mut *cx,
    );
    let x11_display_state = UiInputRegistry::ensure(
        "settings.terminal.x11_display",
        &view.state.terminal_x11_display,
        messages.text("settings.terminal.connection.x11Display.placeholder"),
        window,
        &mut *cx,
    );

    let shell_probe_started =
        window.use_keyed_state("settings.terminal.local_shells_probe", cx, |_, _| false);
    if netcatty_transport::local_pty::cached_local_shells().is_none()
        && !*shell_probe_started.read(cx)
    {
        shell_probe_started.update(cx, |started, _| *started = true);
        let bg = cx.background_executor().spawn(async move {
            let _ = crate::chrome::settings::warm_local_shells_cache();
        });
        cx.spawn(async move |this, cx| {
            bg.await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
    let mut proxy_profile_options: Vec<(String, String)> = vec![(String::new(), messages.text("settings.terminal.connection.defaultProxy.none").to_string())];
    proxy_profile_options.extend(view.proxy_choices.iter().cloned());

    use crate::chrome::settings::Topic::*;
    let topic = view.topic(SettingsTab::Terminal);
    let root = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(24.0))
        .when(topic.shows(Display), |page| page
        // Terminal Theme (`04-terminal.png` + 198 themes browser)
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.theme"),
            {
                let mut content = div().w_full().flex().flex_col().gap(px(8.)).child(
                    setting_card(&tokens, vec![setting_row(
                            &tokens,
                            messages.text("settings.terminal.theme.followApp"),
                            Some(messages.text("settings.terminal.theme.followApp.desc")),
                            render_toggle(
                                "term-follow-app-theme",
                                &tokens,
                                view.state.follow_app_terminal_theme,
                                |this, _, cx| {
                                    let next = !this.state.follow_app_terminal_theme;
                                    this.state.follow_app_terminal_theme = next;
                                    this.appearance.update(cx, |store, cx| {
                                        store.set_follow_app_terminal_theme(next, cx);
                                    });
                                    this.persist_settings(&*cx);
                                },
                                cx,
                            ),
                        ).at_setting("terminal-theme-follow-app", view, cx)]),
                );
                if !view.state.follow_app_terminal_theme {
                    for (mode, filter, id, label) in [
                        (ResolvedThemeMode::Dark, TerminalThemeFilter::Dark, "terminal-dark-theme", "settings.terminal.theme.darkTheme"),
                        (ResolvedThemeMode::Light, TerminalThemeFilter::Light, "terminal-light-theme", "settings.terminal.theme.lightTheme"),
                    ] {
                        let selected = view.appearance.read(cx).manual_preview_theme(mode, cx);
                        content = content.child(div().flex().flex_col().gap(px(6.))
                            .child(div().px(px(4.)).text_size(px(12.)).text_color(tokens.muted_foreground).child(messages.text(label)))
                            .child(terminal_theme_preview_button(id, selected, filter, &tokens, messages, cx)));
                    }
                }
                    if !view.state.follow_app_terminal_theme {
                        let store = view.appearance.read(cx);
                        let current = store.manual_preview_theme(store.resolved_mode(), cx);
                        let is_custom = current.is_custom == Some(true);
                        let mut actions = div().flex().flex_wrap().gap(px(6.0))
                            .child(render_outline_button("terminal-new-custom", &tokens, messages.text("terminal.customTheme.new"), Some(IconName::Palette), |this, _, cx| {
                                this.open_settings_theme_editor(true, cx);
                            }, cx))
                            .child(render_outline_button("terminal-import-colors", &tokens, messages.text("terminal.customTheme.import"), Some(IconName::Upload), |this, window, cx| {
                                this.import_settings_terminal_theme(window, cx);
                            }, cx));
                        if is_custom {
                            let id = current.id.clone();
                            actions = actions
                                .child(render_outline_button("terminal-edit-custom", &tokens, messages.text("common.edit"), Some(IconName::Pencil), |this, _, cx| this.open_settings_theme_editor(false, cx), cx))
                                .child(render_outline_button("terminal-delete-custom", &tokens, messages.text("common.delete"), Some(IconName::Trash), move |this, _, cx| this.delete_settings_theme(&id, cx), cx));
                        }
                        content = content.child(actions);
                        if let Some(error) = view.state.theme_import_error.as_ref() {
                            content = content.child(div().text_size(px(12.0)).text_color(tokens.destructive).child(error.clone()));
                        }
                    }
                content
            },
        ))
        // Font (`04-terminal.png` exact labels)
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.font"),
            setting_card(
                &tokens,
                vec![
                    super::super::cjk_font::primary(view,&tokens,cx),
                    super::super::cjk_font::render(view, &tokens, cx).at_setting("terminal-font-cjk", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.font.size"),
                        Some(messages.text("settings.terminal.font.size.desc")),
                        super::super::font_controls::size(view, &tokens, cx),
                    ).at_setting("terminal-font-size", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.font.weight"),
                        Some(messages.text("settings.terminal.font.weight.desc")),
                        super::super::font_controls::weight(view, &tokens, messages, false, cx),
                    ).at_setting("terminal-font-weight", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.font.weightBold"),
                        Some(messages.text("settings.terminal.font.weightBold.desc")),
                        super::super::font_controls::weight(view, &tokens, messages, true, cx),
                    ).at_setting("terminal-font-weight-bold", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.font.smoothing"),
                        Some(messages.text("settings.terminal.font.smoothing.desc")),
                        render_toggle(
                            "term-font-smoothing",
                            &tokens,
                            view.state.terminal_font_smoothing,
                            |this, _, cx| {
                                this.state.terminal_font_smoothing =
                                    !this.state.terminal_font_smoothing;
                                this.publish_terminal_text_options(cx);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-font-smoothing", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.font.ligatures"),
                        Some(messages.text("settings.terminal.font.ligatures.desc")),
                        render_toggle(
                            "term-font-ligatures",
                            &tokens,
                            view.state.terminal_font_ligatures,
                            |this, _, cx| {
                                this.state.terminal_font_ligatures =
                                    !this.state.terminal_font_ligatures;
                                this.publish_terminal_text_options(cx);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-font-ligatures", view, cx),
                    setting_row(&tokens,messages.text("settings.terminal.font.linePadding"),Some(messages.text("settings.terminal.font.linePadding.desc")),
                        terminal_range("term-line-padding",&tokens,view.state.terminal_line_padding,0..=10,"",|state,v|state.terminal_line_padding=v,cx)).at_setting("terminal-font-line-padding", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.font.emulationType"),
                        None,
                        render_select_str_dropdown(
                            "term-emulation",
                            view,
                            &tokens,
                            view.state.terminal_emulation,
                            crate::runtime::terminal_runtime::environment::TERMINAL_TYPES,
                            176.0,
                            |this, chosen, _, cx| {
                                this.state.terminal_emulation = chosen;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-emulation-type", view, cx),
                ],
            ),
        ))
        // Cursor
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.cursor"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.cursor.style"),
                        None,
                        render_select_owned_dropdown("term-cursor-style",view,&tokens,view.state.terminal_cursor_style,
                            [("block","settings.terminal.cursor.style.block"),("bar","settings.terminal.cursor.style.bar"),("underline","settings.terminal.cursor.style.underline")].into_iter().map(|(id,key)|(id.to_owned(), messages.text(key).to_string())).collect(),128.,
                            |this,id,_,cx|{
                                this.state.terminal_cursor_style=match id.as_ref(){"bar"=>"bar","underline"=>"underline",_=>"block"};
                                this.publish_terminal_text_options(cx);
                                this.persist_settings(&*cx);
                            },cx),
                    ).at_setting("terminal-cursor-style", view, cx),
                    setting_row(&tokens,messages.text("settings.terminal.cursor.barWidth"),Some(messages.text("settings.terminal.cursor.barWidth.desc")),
                        terminal_range("term-cursor-width",&tokens,view.state.terminal_cursor_width,1..=4,"px",|state,v|state.terminal_cursor_width=v,cx)).at_setting("terminal-cursor-bar-width", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.cursor.blink"),
                        Some("Blink the terminal cursor while the pane is focused."),
                        render_toggle(
                            "term-cursor-blink",
                            &tokens,
                            view.state.terminal_cursor_blink,
                            |this, _, cx| {
                                this.state.terminal_cursor_blink =
                                    !this.state.terminal_cursor_blink;
                                this.publish_terminal_text_options(cx);
                            this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-cursor-blink", view, cx),
                    setting_row(
                        &tokens, messages.text("settings.terminal.cursor.highlightLine"),
                        Some(messages.text("settings.terminal.cursor.highlightLine.desc")),
                        render_toggle("term-cursor-highlight-line",&tokens,view.state.terminal_highlight_cursor_line,
                            |this,_,cx| {
                                this.state.terminal_highlight_cursor_line = !this.state.terminal_highlight_cursor_line;
                                this.publish_terminal_text_options(cx);
                                this.persist_settings(cx);
                            },cx),
                    ).at_setting("terminal-cursor-highlight-line", view, cx),
                ],
            ),
        ))
        )
        .when(topic.shows(Input), |page| page
        .child(section_block(&tokens,messages.text("settings.terminal.section.keyboard"),
            setting_card(&tokens,[super::super::keyboard::Row::Meta,super::super::keyboard::Row::WordJump,super::super::keyboard::Row::Kitty].into_iter().map(|row|row.render(view,&tokens,cx)).collect()),
        ))
        )
        .when(topic.shows(Display), |page| page
        .child(section_block(&tokens,messages.text("settings.terminal.section.accessibility"),
            setting_card(&tokens,vec![setting_row(&tokens,messages.text("settings.terminal.accessibility.minimumContrastRatio"),
                Some(messages.text("settings.terminal.accessibility.minimumContrastRatio.desc")),
                terminal_range("term-min-contrast",&tokens,view.state.terminal_minimum_contrast,1..=21,"",|state,v|state.terminal_minimum_contrast=v,cx)).at_setting("terminal-min-contrast", view, cx)])))
        )
        // Behavior & Keyboard
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.behavior"),
            setting_card(
                &tokens,
                {
                let mut rows = Vec::new();
                if topic.shows(Input) {
                    rows.extend([
                    Row::ContextChips.render(view, &tokens, cx),
                    Row::RightClick.render(view, &tokens, cx),
                    Row::LongPress.render(view, &tokens, cx),
                    Row::Fullscreen.render(view, &tokens, cx),
                    Row::Copy.render(view, &tokens, cx),
                    Row::Normalize.render(view, &tokens, cx),
                    Row::MiddleClick.render(view, &tokens, cx),
                    Row::WordSeparators.render(view, &tokens, cx),
                    Row::Bracketed.render(view, &tokens, cx),
                    Row::UploadImage.render(view, &tokens, cx),
                    Row::ConfirmPaste.render(view, &tokens, cx),
                    Row::PasteMinimum.render(view, &tokens, cx),
                    Row::ShiftEnter.render(view, &tokens, cx),
                    Row::ShiftText.render(view, &tokens, cx),
                    Row::ForceText.render(view, &tokens, cx),
                    Row::PreserveSelection.render(view, &tokens, cx),
                    Row::ForcePromptNewLine.render(view, &tokens, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.behavior.osc52Clipboard"),
                        Some(messages.text("settings.terminal.behavior.osc52Clipboard.desc")),
                        render_select_dropdown(
                            "term-osc52-clipboard",
                            view,
                            &tokens,
                            view.state.terminal_osc52_clipboard,
                            &[
                                ("off", messages.text("settings.terminal.behavior.osc52Clipboard.off")),
                                ("write-only", messages.text("settings.terminal.behavior.osc52Clipboard.writeOnly")),
                                ("read-write", messages.text("settings.terminal.behavior.osc52Clipboard.readWrite")),
                                ("prompt", messages.text("settings.terminal.behavior.osc52Clipboard.prompt")),
                            ],
                            160.0,
                            |this, chosen, _, cx| {
                                this.state.terminal_osc52_clipboard = match chosen.as_ref() {
                                    "off" => "off",
                                    "read-write" => "read-write",
                                    "prompt" => "prompt",
                                    _ => "write-only",
                                };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-osc52-clipboard", view, cx),
                    ]);
                }
                if topic.shows(Display) {
                    rows.extend([
                    Row::TabDoubleClick.render(view, &tokens, cx),
                    Row::DynamicTitle.render(view, &tokens, cx),
                    ]);
                }
                if topic.shows(Connection) {
                    rows.extend([
                    Row::AutoClose.render(view, &tokens, cx),
                    Row::DisconnectNotice.render(view, &tokens, cx),
                    Row::OscNotifications.render(view, &tokens, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.behavior.linkBrowser"),
                        Some(messages.text("settings.terminal.behavior.linkBrowser.desc")),
                        render_select_dropdown(
                            "term-link-browser",
                            view,
                            &tokens,
                            if view.state.terminal_panel.system_browser { "system" } else { "netcatty" },
                            &[
                                ("netcatty", messages.text("settings.terminal.behavior.linkBrowser.netcatty")),
                                ("system", messages.text("settings.terminal.behavior.linkBrowser.system")),
                            ],
                            192.0,
                            |this, chosen, _, cx| {
                                this.state.terminal_panel.system_browser = chosen.as_ref() == "system";
                                this.persist_settings(cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-link-browser", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.behavior.linkModifier"),
                        Some(messages.text("settings.terminal.behavior.linkModifier.desc")),
                        render_select_dropdown(
                            "term-link-modifier",
                            view,
                            &tokens,
                            view.state.terminal_link_modifier,
                            &[
                                ("none", messages.text("settings.terminal.behavior.linkModifier.none")),
                                ("ctrl", messages.text("settings.terminal.behavior.linkModifier.ctrl")),
                                ("alt", messages.text("settings.terminal.behavior.linkModifier.alt")),
                                ("meta", messages.text("settings.terminal.behavior.linkModifier.meta")),
                            ],
                            192.0,
                            |this, chosen, _, cx| {
                                this.state.terminal_link_modifier = match chosen.as_ref() {
                                    "none" => "none",
                                    "ctrl" => "ctrl",
                                    "alt" => "alt",
                                    _ => "meta",
                                };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-link-modifier", view, cx),
                    ]);
                }
                if topic.shows(Performance) {
                    rows.extend([
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.behavior.clearWipesScrollback"),
                        Some(messages.text("settings.terminal.behavior.clearWipesScrollback.desc")),
                        render_toggle(
                            "term-clear-wipes-scrollback",
                            &tokens,
                            view.state.terminal_clear_wipes_scrollback,
                            |this, _, cx| {
                                this.state.terminal_clear_wipes_scrollback =
                                    !this.state.terminal_clear_wipes_scrollback;
                                this.save_terminal_input_preferences(cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-clear-wipes-scrollback", view, cx),
                    Row::ScrollInput.render(view, &tokens, cx),
                    Row::ScrollOutput.render(view, &tokens, cx),
                    Row::ScrollKeyPress.render(view, &tokens, cx),
                    Row::ScrollPaste.render(view, &tokens, cx),
                    Row::SmoothScrolling.render(view, &tokens, cx),
                    ]);
                }
                rows
                },
            ),
        ))
        .when(topic.shows(Performance), |page| page
        .child(section_block(&tokens, messages.text("settings.terminal.section.scrollback"),
            super::super::terminal_scrollback::number_card(view, &tokens, TerminalNumber::Scrollback, cx)))
        )
        .when(topic.shows(Connection), |page| page
        .child(section_block(&tokens, messages.text("settings.terminal.section.startupCommand"),
            super::super::terminal_scrollback::number_card(view, &tokens, TerminalNumber::StartupDelay, cx)))
        );
    attach_terminal_tab_advanced_sections(
        root, view, &tokens, &ui, messages,

        &local_start_dir_state, &x11_display_state,
        proxy_profile_options, window, cx,
    )
}

/// Only IDs and display names cross into the open settings window.
impl SettingsWindowView {
    pub(crate) fn saved_proxy_choices(vault: Option<&crate::runtime::vault_runtime::VaultRuntime>) -> Vec<(String,String)> {
        vault.into_iter().flat_map(|v| &v.payload().proxy_profiles).map(|profile| {
            let label = if profile.label.trim().is_empty() {
                format!("{}:{}", profile.config.host, profile.config.port)
            } else {
                profile.label.clone()
            };
            (profile.id.clone(),label)
        }).collect()
    }

    pub(in crate::chrome::settings) fn update_proxy_choices(
        &mut self, _: Entity<crate::shell::NetcattyShell>,
        event: &crate::chrome::vault::proxies::ProxyPreferencesChanged, cx: &mut Context<Self>,
    ) {
        if self.proxy_choices != event.choices && self.open_select_id.as_deref()==Some("term-default-proxy-profile") {
            self.open_select_id=None;
        }
        self.proxy_choices.clone_from(&event.choices);
        self.state.default_proxy_profile_id.clone_from(&event.selected);
        if let Some(runtime)=&mut self.settings_runtime {
            runtime.adopt_proxy_selection(event.selected.clone());
        }
        cx.notify();
    }

    pub(crate) fn displayed_default_proxy(&self) -> String {
        self.state.default_proxy_profile_id.as_ref()
            .filter(|id| self.proxy_choices.iter().any(|(key,_)|key==*id))
            .cloned().unwrap_or_default()
    }
}
