use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn attach_terminal_tab_advanced_sections(
    root: Div,
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: crate::chrome::i18n::Messages,
    local_start_dir_state: &Entity<gpui_kit::component::input::InputState>,
    x11_display_state: &Entity<gpui_kit::component::input::InputState>,
    proxy_profile_options: Vec<(String, String)>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let tokens = tokens.clone();
    let ui = *ui;
    let local_start_dir_state = local_start_dir_state.clone();
    let x11_display_state = x11_display_state.clone();
    use crate::chrome::side_panel::state::SidePanelTool;
    let panel_options = SidePanelTool::ALL.iter().map(|tool| {
        let id = tool.id();
        let label = messages.lookup(&format!("settings.terminal.sidePanel.pane.{id}")).unwrap_or(id);
        (id, label)
    }).collect::<Vec<_>>();
    let pane_select = |local: bool, cx: &mut Context<SettingsWindowView>| {
        let (id, tab, enabled) = if local {
            ("term-local-side-panel-tab", view.state.local_shell_side_panel_tab, view.state.local_shell_side_panel_auto_open)
        } else {
            ("term-side-panel-tab", view.state.terminal_side_panel_tab, view.state.terminal_side_panel_auto_open)
        };
        let label = panel_options.iter().find(|(value, _)| *value == tab)
            .map_or(tab, |(_, label)| *label);
        let options = panel_options.iter().map(|&(value, label)| NcSelectOption::new(value, label)).collect();
        render_settings_select(
            id, view, &tokens, tab.into(), label.into(), options,
            SelectLayout::Fixed { width: 144., disabled: !enabled }, None,
            move |this, chosen, _, cx| {
                let tab = SidePanelTool::from_id(&chosen).unwrap_or(SidePanelTool::Scripts).id();
                if !local {
                    this.state.terminal_side_panel_tab = tab;
                } else {
                    this.state.local_shell_side_panel_tab = tab;
                }
                this.persist_settings(&*cx);
            }, cx,
        ).into_any_element()
    };
    use crate::chrome::settings::Topic::*;
    let topic = view.topic(SettingsTab::Terminal);
    root
        .when(topic.shows(Connection), |page| page
        // Side Panel, Local Shell & Connection
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.sidePanel"),
            setting_card(
                &tokens,
                {
                    let mut rows = vec![
                        setting_row(
                            &tokens,
                            messages.text("settings.terminal.sidePanel.autoOpen"),
                            Some(messages.text("settings.terminal.sidePanel.autoOpen.desc")),
                            render_toggle(
                                "term-side-panel-auto",
                                &tokens,
                                view.state.terminal_side_panel_auto_open,
                                |this, _, cx| {
                                    this.state.terminal_side_panel_auto_open =
                                        !this.state.terminal_side_panel_auto_open;
                                    this.persist_settings(&*cx);
                                },
                                cx,
                            ),
                        ).at_setting("terminal-side-panel-auto-open", view, cx),
                        setting_row(
                            &tokens,
                            messages.text("settings.terminal.sidePanel.autoOpenPane"),
                            Some(messages.text("settings.terminal.sidePanel.autoOpenPane.desc")),
                            pane_select(false, cx),
                        ).at_setting("terminal-side-panel-auto-open-pane", view, cx),
                    ];
                    if view.state.has_panel_preset {
                        rows.push(setting_row(
                                &tokens,
                                messages.text("settings.terminal.sidePanel.defaultLayout"),
                                Some(messages.text("settings.terminal.sidePanel.defaultLayout.desc")),
                                NcButton::new("term-clear-default-layout", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .label(messages.text("settings.terminal.sidePanel.clearDefaultLayout"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let Some(runtime) = this.settings_runtime.as_mut() else { return };
                                        if let Err(error) = runtime.save_panel_preset(None) {
                                            crate::chrome::overlays::toast_error(error.to_string(), None);
                                            return;
                                        }
                                        this.state.has_panel_preset = false;
                                        cx.notify();
                                    })),
                        ));
                    }
                    rows
                },
            ),
        ))
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.localShellSidePanel"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.localShellSidePanel.autoOpen"),
                        Some(messages.text("settings.terminal.localShellSidePanel.autoOpen.desc")),
                        render_toggle(
                            "term-local-side-panel-auto",
                            &tokens,
                            view.state.local_shell_side_panel_auto_open,
                            |this, _, cx| {
                                this.state.local_shell_side_panel_auto_open =
                                    !this.state.local_shell_side_panel_auto_open;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-local-shell-side-panel-auto-open", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.localShellSidePanel.autoOpenPane"),
                        Some(messages.text("settings.terminal.localShellSidePanel.autoOpenPane.desc")),
                        pane_select(true, cx),
                    ).at_setting("terminal-local-shell-side-panel-auto-open-pane", view, cx),
                ],
            ),
        ))
        )
        .when(topic.shows(Display), |page| page
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.keywordHighlight"),
            keyword::card(view, &tokens, window, cx),
        ))
        )
        .when(topic.shows(Connection), |page| page
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.localShell"),
            setting_card(
                &tokens,
                super::super::local_shell::rows(view, &tokens, &local_start_dir_state, cx),
            ),
        ))
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.connection"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.connection.defaultProxy"),
                        Some(messages.text("settings.terminal.connection.defaultProxy.desc")),
                        render_select_owned_dropdown(
                            "term-default-proxy-profile",
                            view,
                            &tokens,
                            view.displayed_default_proxy(),
                            proxy_profile_options,
                            224.0,
                            |this, chosen, _, cx| {
                                let id = chosen.to_string();
                                this.state.default_proxy_profile_id = if id.is_empty() { None } else { Some(id) };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-default-proxy", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.connection.verifyHostKeys"),
                        Some(messages.text("settings.terminal.connection.verifyHostKeys.desc")),
                        render_toggle(
                            "term-verify-host-keys",
                            &tokens,
                            view.state.terminal_verify_host_keys,
                            |this, _, cx| {
                                this.state.terminal_verify_host_keys =
                                    !this.state.terminal_verify_host_keys;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-verify-host-keys", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.connection.temporaryLegacyAlgorithms"),
                        Some(messages.text("settings.terminal.connection.temporaryLegacyAlgorithms.desc")),
                        render_toggle(
                            "term-temp-legacy-algos",
                            &tokens,
                            view.state.terminal_temp_allow_legacy_algorithms,
                            |this, _, cx| {
                                this.state.terminal_temp_allow_legacy_algorithms =
                                    !this.state.terminal_temp_allow_legacy_algorithms;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-temporary-legacy-algorithms", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.connection.temporaryNetworkDeviceMode"),
                        Some(messages.text("settings.terminal.connection.temporaryNetworkDeviceMode.desc")),
                        render_toggle(
                            "term-temp-network-device",
                            &tokens,
                            view.state.terminal_temp_network_device_mode,
                            |this, _, cx| {
                                this.state.terminal_temp_network_device_mode =
                                    !this.state.terminal_temp_network_device_mode;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-temporary-network-device-mode", view, cx),
                    super::super::keyboard::Row::ReconnectEnabled.render(view, &tokens, cx),
                    super::super::keyboard::Row::ReconnectSeconds.render(view, &tokens, cx),
                    keepalive_setting(view, &tokens, true, cx),
                    keepalive_setting(view, &tokens, false, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.connection.x11Display"),
                        Some(messages.text("settings.terminal.connection.x11Display.desc")),
                        div()
                            .id("term-x11-display")
                            .debug_selector(|| "term-x11-display".into())
                            .w(px(192.0))
                            .child(
                                NcInput::new(&x11_display_state, &ui)
                                    .size(NcInputSize::HostField)
                                    .aria_label(messages.text("settings.terminal.connection.x11Display")),
                            ),
                    ).at_setting("terminal-x11-display", view, cx),
                ],
            ),
        ))
        )
        .when(topic.shows(Performance), |page| page
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.serverStats"),
            setting_card(
                &tokens,
                { let mut rows = vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.hostInfoBar.show"),
                        Some(messages.text("settings.terminal.hostInfoBar.show.desc")),
                        render_toggle(
                            "term-show-host-info-bar",
                            &tokens,
                            view.state.terminal_show_host_info_bar,
                            |this, _, cx| {
                                this.state.terminal_show_host_info_bar =
                                    !this.state.terminal_show_host_info_bar;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-host-info-bar-show", view, cx),
                ];
                if view.state.terminal_show_host_info_bar {
                    rows.push(
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.hostInfoBar.titleMode"),
                        Some(messages.text("settings.terminal.hostInfoBar.titleMode.desc")),
                        render_select_dropdown(
                            "term-host-info-bar-title-mode",
                            view,
                            &tokens,
                            view.state.terminal_host_info_bar_title_mode,
                            &[("address", messages.text("settings.terminal.hostInfoBar.titleMode.address")), ("label", messages.text("settings.terminal.hostInfoBar.titleMode.label"))],
                            176.0,
                            |this, chosen, _, cx| {
                                this.state.terminal_host_info_bar_title_mode =
                                    if chosen.as_ref() == "label" { "label" } else { "address" };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-host-info-bar-title-mode", view, cx),
                    );
                }
                rows.push(
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.serverStats.show"),
                        Some(messages.text("settings.terminal.serverStats.show.desc")),
                        render_toggle(
                            "term-server-stats",
                            &tokens,
                            view.state.terminal_server_stats,
                            |this, _, cx| {
                                this.state.terminal_server_stats = !this.state.terminal_server_stats;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-server-stats-show", view, cx),
                );
                if view.state.terminal_server_stats {
                    rows.push(super::super::terminal_limits::stats_row(view, &tokens, cx));
                }
                rows
                },
            ),
        ))
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.systemManager"),
            setting_card(&tokens, super::super::terminal_limits::manager_rows(view, &tokens, cx)),
        ))
        // Rendering, Inline Images & Assist
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.rendering"),
            setting_card(
                &tokens,
                { let mut rows = vec![
                    // Terminal Renderer (`settings-983` paired non-blocked contract: disabled official Select + native GPU hint)
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.rendering.renderer"),
                        Some(messages.text("settings.terminal.rendering.nativeRenderer.desc")),
                        div().min_w(px(128.0)).child(
                            NcSelectTrigger::new(
                                "term-renderer",
                                match view.state.terminal_renderer_type {
                                    "webgl" => "WebGL",
                                    "dom" => "DOM",
                                    _ => messages.text("settings.terminal.rendering.auto"),
                                },
                                &ui,
                            )
                            .settings_style().h(36.0)
                            .disabled(true),
                        ),
                    ).at_setting("terminal-renderer", view, cx),
                    super::super::keyboard::Row::HibernateHiddenTabs.render(view, &tokens, cx),
                ];
                if view.state.hibernate_hidden_tabs {
                    rows.extend(super::super::terminal_limits::rows(view, &tokens, cx));
                }
                rows
                },
            ),
        ))
        .child(section_block(
            &tokens,
            messages.text("settings.terminal.section.inlineImages"),
            setting_card(
                &tokens,
                { let mut rows=vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.inlineImages.enabled"),
                        Some(messages.text("settings.terminal.inlineImages.enabled.desc")),
                        render_toggle("term-inline-images", &tokens, view.state.terminal_inline_images.enabled,
                            |this, _, cx| {
                                let options = &mut this.state.terminal_inline_images;
                                options.enabled = !options.enabled;
                                this.persist_settings(&*cx);
                            }, cx),
                    ).at_setting("terminal-inline-images-enabled", view, cx),
                ];
                if view.state.terminal_inline_images.enabled {
                    rows.extend([
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.inlineImages.kitty"),
                        Some(messages.text("settings.terminal.inlineImages.kitty.desc")),
                        render_toggle("term-inline-kitty", &tokens, view.state.terminal_inline_images.kitty,
                            |this, _, cx| {
                                let options = &mut this.state.terminal_inline_images;
                                options.kitty = !options.kitty;
                                this.persist_settings(&*cx);
                            }, cx),
                    ).at_setting("terminal-inline-images-kitty", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.inlineImages.sixel"),
                        Some(messages.text("settings.terminal.inlineImages.sixel.desc")),
                        render_toggle("term-inline-sixel", &tokens, view.state.terminal_inline_images.sixel,
                            |this, _, cx| {
                                let options = &mut this.state.terminal_inline_images;
                                options.sixel = !options.sixel;
                                this.persist_settings(&*cx);
                            }, cx),
                    ).at_setting("terminal-inline-images-sixel", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.inlineImages.iip"),
                        Some(messages.text("settings.terminal.inlineImages.iip.desc")),
                        render_toggle("term-inline-iip", &tokens, view.state.terminal_inline_images.iip,
                            |this, _, cx| {
                                let options = &mut this.state.terminal_inline_images;
                                options.iip = !options.iip;
                                this.persist_settings(&*cx);
                            }, cx),
                    ).at_setting("terminal-inline-images-iip", view, cx),
                    ]);
                    rows.extend(super::super::terminal_limits::image_rows(view, &tokens, cx));
                    if view.state.hibernate_hidden_tabs {
                        rows.push(div().py(px(12.)).text_size(px(12.)).line_height(px(16.))
                            .text_color(tokens.muted_foreground)
                            .child(messages.text("settings.terminal.inlineImages.hibernateNote")).into_any_element());
                    }
                }
                rows
                },
            ),
        ))
        )
        .when(topic.shows(Display), |page| page
        .child(section_block(
            &tokens, messages.text("settings.terminal.section.workspaceFocus"), setting_card(
                &tokens, vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.workspaceFocus.style"),
                        Some(messages.text("settings.terminal.workspaceFocus.style.desc")),
                        render_select_dropdown(
                            "term-workspace-focus",
                            view,
                            &tokens,
                            view.state.terminal_workspace_focus_style,
                            &[("dim",messages.text("settings.terminal.workspaceFocus.dim")),
                              ("border",messages.text("settings.terminal.workspaceFocus.border"))],
                            160.0,
                            |this, chosen, _, cx| {
                                let value = if chosen.as_ref()=="border" { "border" } else { "dim" };
                                this.state.terminal_workspace_focus_style = value;
                                this.persist_settings(&*cx);
                                netcatty_terminal::WorkspaceFocusStyle::publish(value,cx);
                            },
                            cx,
                        ),
                    ).at_setting("terminal-workspace-focus-style", view, cx),
                ],
            ),
        ))
        )
        .when(topic.shows(Input), |page| page
        .child(section_block(&tokens,messages.text("settings.terminal.section.autocomplete"),setting_card(&tokens,completion_setting_rows(view,&tokens,cx))))
        .child(section_block(&tokens,messages.text("settings.terminal.section.passwordPromptAssist"),setting_card(&tokens,vec![
                    super::super::keyboard::Row::PasswordAssist.render(view,&tokens,cx),
                ])))
        )
        .when(topic.shows(Display), |page| page
        .child(section_block(&tokens,messages.text("settings.terminal.section.additional"),setting_card(&tokens,vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.lineTimes"),
                        None,
                        render_toggle(
                            "term-show-line-timestamps",
                            &tokens,
                            view.state.terminal_show_line_timestamps,
                            |this, _, cx| {
                                this.state.terminal_show_line_timestamps =
                                    !this.state.terminal_show_line_timestamps;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.bell"),
                        None,
                        render_select_dropdown(
                            "term-bell",
                            view,
                            &tokens,
                            view.state.terminal_bell,
                            &[
                                ("Off", messages.text("settings.terminal.bell.off")),
                                ("Visual flash", messages.text("settings.terminal.bell.flash")),
                                ("System beep", messages.text("settings.terminal.bell.beep")),
                            ],
                            135.0,
                            |this, chosen, _, cx| {
                                this.state.terminal_bell = match chosen.as_ref() {
                                    "Visual flash" => "Visual flash",
                                    "System beep" => "System beep",
                                    _ => "Off",
                                };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ),
                    setting_row(
                        &tokens,
                        messages.text("settings.terminal.boldBright"),
                        Some(messages.text("settings.terminal.boldBright.desc")),
                        render_toggle(
                            "term-bold-as-bright",
                            &tokens,
                            view.state.terminal_bold_as_bright,
                            |this, _, cx| {
                                this.state.terminal_bold_as_bright =
                                    !this.state.terminal_bold_as_bright;
                                this.publish_terminal_text_options(cx);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ),
                ],
            ),
        ))
        )
}
