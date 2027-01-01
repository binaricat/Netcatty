use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;
use crate::ui_bridge::UiInputRegistry;
use netcatty_transport::local_pty::set_custom_temp_dir;

#[allow(clippy::too_many_arguments)]
pub(super) fn attach_system_tab_lower_sections(
    root: Div,
    view: &SettingsWindowView,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    temp_dir_display: &str,
    unregistered: bool,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let tokens = tokens.clone();
    let ui = *ui;
    let manual_input = UiInputRegistry::ensure(
        "settings.system.tempDirManual",
        if view.state.temp_dir_is_custom { temp_dir_display } else { "" },
        messages.text("settings.system.tempDirManual"),
        window,
        &mut *cx,
    );
    let draft = manual_input.read(cx).value().trim().to_owned();
    let path_error = view.state.temp_path_error.as_ref()
        .filter(|(failed, _)| *failed == draft)
        .map(|(_, error)| error.clone());
    use crate::chrome::settings::Topic::*;
    let topic = view.topic(SettingsTab::System);
    let root = root
        .when(topic.shows(Storage), |page| page
        .child(section_block(
            &tokens,
            messages.text("settings.system.tempDirectory"),
            super::diagnostics::storage_card(
                "sys-temp-card",
                &tokens,
                {
                    let mut rows = vec![
                        // Location: label + full-width path, with an icon-only open button.
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .text_color(tokens.muted_foreground)
                                            .child(messages.text("settings.system.location")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_family(MONO_FONT_FAMILY)
                                            .text_color(tokens.foreground)
                                            .child(temp_dir_display.to_string()),
                                    ),
                            )
                            .child(
                                super::diagnostics::open_folder_button(
                                    "sys-temp-open-folder",
                                    !temp_dir_display.is_empty(),
                                    {
                                        let path = view.state.temp_dir_path.clone();
                                        move || open_directory_in_os(&path)
                                    },
                                    &ui,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                        // Choose folder, plus reset when a custom folder is active.
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                NcButton::new("sys-temp-change", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .label(messages.text("settings.system.tempDirChoose"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.choose_custom_temp_dir(cx);
                                    })),
                            )
                            .when(view.state.temp_dir_is_custom, |el| {
                                el.child(
                                    NcButton::new("sys-temp-reset", &ui)
                                        .variant(NcButtonVariant::Outline)
                                        .size(NcButtonSize::Sm)
                                        .label(messages.text("settings.system.tempDirReset"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reset_custom_temp_dir_now(cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .into_any_element(),
                        // Manual absolute path entry.
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(NcInput::new(&manual_input, &ui)
                                        .size(NcInputSize::Sm)
                                        .font_size(px(14.))
                                        .padding_x(px(12.))
                                        .aria_label(messages.text("settings.system.tempDirManual"))
                                        .error(path_error.is_some())),
                            )
                            .child(
                                NcButton::new("sys-temp-apply", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .label(messages.text("settings.system.tempDirApply"))
                                    .disabled(draft.is_empty() || draft == temp_dir_display)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let field = "settings.system.tempDirManual";
                                        let owner = window.window_handle().window_id();
                                        let raw = UiInputRegistry::value(owner, field, cx);
                                        let path = std::path::Path::new(raw.trim());
                                        this.state.temp_dir_notice = None;
                                        this.state.temp_path_error = None;
                                        if !path.is_absolute() {
                                            let hint = messages.text(field).to_owned();
                                            this.state.temp_path_error = Some((raw.trim().to_owned(), hint));
                                        } else {
                                            match set_custom_temp_dir(path) {
                                                Ok(dir) => {
                                                    this.refresh_temp_dir_metrics();
                                                    UiInputRegistry::set_value(field, &dir.to_string_lossy(), window, cx);
                                                }
                                                Err(err) => {
                                                    let hint = messages.text("settings.system.tempDirError");
                                                    this.state.temp_path_error = Some((
                                                        raw.trim().to_owned(), format!("{hint} {err}"),
                                                    ));
                                                }
                                            }
                                        }
                                        cx.notify();
                                    })),
                            )
                            .into_any_element(),
                    ];
                    if let Some(error) = path_error {
                        rows.push(div().debug_selector(|| "sys-temp-path-error".into())
                            .text_size(px(12.)).line_height(px(16.)).text_color(tokens.destructive)
                            .child(error).into_any_element());
                    }
                    rows.extend([
                        // File count and total size.
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(24.0))
                            .text_size(px(14.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_color(tokens.muted_foreground)
                                            .child(format!(
                                                "{}:",
                                                messages.text("settings.system.fileCount")
                                            )),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.foreground)
                                            .child(view.state.temp_dir_file_count.to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_color(tokens.muted_foreground)
                                            .child(format!(
                                                "{}:",
                                                messages.text("settings.system.totalSize")
                                            )),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.foreground)
                                            .child(format_bytes_human(
                                                view.state.temp_dir_size_bytes,
                                            )),
                                    ),
                            )
                            .into_any_element(),
                        // Refresh and clear.
                        div()
                            .w_full()
                            .pt(px(8.0))
                            .flex()
                            .flex_wrap()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                NcButton::new("sys-temp-refresh", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .icon(IconName::RefreshCw)
                                    .icon_size(px(14.))
                                    .gap_px(px(6.))
                                    .label(messages.text("settings.system.refresh"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_temp_dir_metrics();
                                        this.state.temp_dir_notice = None;
                                        this.state.temp_path_error = None;
                                        UiInputRegistry::remove_inputs(this.input_owner, ["settings.system.tempDirManual".into()], cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                NcButton::new("sys-temp-clear", &ui)
                                    .variant(NcButtonVariant::OutlineDestructive)
                                    .size(NcButtonSize::Sm)
                                    .icon(IconName::Trash)
                                    .icon_size(px(14.))
                                    .gap_px(px(6.))
                                    .label(messages.text("settings.system.clearTempFiles"))
                                    .disabled(view.state.temp_dir_file_count == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_temp_dir_now(cx);
                                        cx.notify();
                                    })),
                            )
                            .into_any_element(),
                    ]);
                    if let Some(ref notice) = view.state.temp_dir_notice {
                        rows.push(
                            div()
                                .w_full()
                                .py(px(8.0))
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(notice.clone())
                                .into_any_element(),
                        );
                    }
                    rows
                },
            ),
        ).child(super::diagnostics::hint(&tokens, messages.text("settings.system.tempDirectoryHint")))
        .at_setting("system-temp-directory", view, cx))
        )
        .when(topic.shows(General), |page| page
        // Session Restore
        .child(section_block(
            &tokens,
            messages.text("settings.sessionRestore.title"),
            super::super::sections::spaced_setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.sessionRestore.startupLanding"),
                        Some(messages.text("settings.sessionRestore.startupLandingDesc")),
                        render_select_dropdown(
                            "sys-startup-landing",
                            view,
                            &tokens,
                            view.state.startup_landing,
                            &[
                                ("vault", messages.text("settings.sessionRestore.startupLanding.vault")),
                                ("local-terminal", messages.text("settings.sessionRestore.startupLanding.localTerminal")),
                            ],
                            134.0,
                            |this, chosen, _, cx| {
                                this.state.startup_landing = if chosen == "local-terminal" { "local-terminal" } else { "vault" };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("system-startup-landing", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.sessionRestore.restorePreviousSession"),
                        Some(messages.text("settings.sessionRestore.restorePreviousSessionDesc")),
                        render_toggle(
                            "sys-restore-session",
                            &tokens,
                            view.state.restore_previous_session,
                            |this, _, cx| {
                                this.state.restore_previous_session =
                                    !this.state.restore_previous_session;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("system-session-restore", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.sessionRestore.restoreTerminalCwd"),
                        Some(messages.text("settings.sessionRestore.restoreTerminalCwdDesc")),
                        render_toggle(
                            "sys-restore-cwd",
                            &tokens,
                            view.state.restore_terminal_cwd,
                            |this, _, cx| {
                                this.state.restore_terminal_cwd = !this.state.restore_terminal_cwd;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("system-restore-terminal-cwd", view, cx),
                ],
            ),
        ))
        )
        .when(topic.shows(Storage), |page| page
        .child(super::super::session_log_preferences::render(view, cx))
        .child(super::super::desktop_recording_preferences::render(view,cx))
        )
        .when(topic.shows(Security), |page| page
        // Protocol handlers
        .child(section_block(
            &tokens,
            messages.text("settings.sshDeepLink.title"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.sshDeepLink.enable"),
                        Some(messages.text("settings.sshDeepLink.enableDesc")),
                        render_toggle(
                            "sys-ssh-deeplink",
                            &tokens,
                            #[cfg(target_os = "linux")]
                            view.state.ssh_handler_registered,
                            #[cfg(not(target_os = "linux"))]
                            view.state.ssh_deep_link_enabled,
                            |this, _, cx| {
                                #[cfg(target_os = "linux")]
                                let enabled = {
                                    let enable = !this.state.ssh_handler_registered;
                                    #[cfg(not(test))]
                                    if let Err(error) = crate::linux_ssh::register(enable) {
                                        crate::chrome::overlays::toast_error(format!("SSH handler: {error}"), None);
                                        return;
                                    }
                                    this.state.ssh_handler_registered = enable;
                                    enable
                                };
                                #[cfg(not(target_os = "linux"))]
                                let enabled = !this.state.ssh_deep_link_enabled;
                                this.state.ssh_deep_link_enabled = enabled;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("system-ssh-deep-link", view, cx),
                ],
            ),
        ))
        .child(section_block(
            &tokens,
            messages.text("settings.jmsDeepLink.title"),
            setting_card(&tokens, vec![
                    // JumpServer deep links with emerald 36x36 icon header + 2-column RDP launch mode cards (`settings-316`/`317`)
                    div()
                        .w_full()
                        .py(px(12.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .id("sys-jms-icon-header")
                                        .w(px(36.0))
                                        .h(px(36.0))
                                        .rounded(px(12.0))
                                        .bg(ui.emerald().alpha(0.12))
                                        .border_1()
                                        .border_color(ui.emerald().alpha(0.20))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(
                                            gpui_kit::svg().path("icons/jumpserver.svg")
                                                .size(px(18.0))
                                                .text_color(ui.emerald()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .line_height(px(20.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(tokens.foreground)
                                                .child(messages.text("settings.jmsDeepLink.enable")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .line_height(px(16.))
                                                .text_color(tokens.muted_foreground)
                                                .child(messages.text("settings.jmsDeepLink.enableDesc")),
                                        ),
                                ),
                        )
                        .child(render_toggle(
                            "sys-jms-deeplink",
                            &tokens,
                            view.state.jms_deep_link_enabled,
                            |this, _, cx| {
                                this.state.jms_deep_link_enabled = !this.state.jms_deep_link_enabled;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ))
                        .at_setting("system-jms-deep-link", view, cx),
                    div()
                        .id("sys-jms-rdp-launch-mode")
                        .w_full()
                        .py(px(14.0))
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(0.0))
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .line_height(px(20.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tokens.foreground)
                                        .child(messages.text("settings.jmsDeepLink.rdpLaunchMode")),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .line_height(px(16.))
                                        .text_color(tokens.muted_foreground)
                                        .child(messages.text("settings.jmsDeepLink.rdpLaunchModeDesc")),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .gap(px(10.0))
                                .children(
                                    [
                                        (
                                            "builtin",
                                            "sys-jms-rdp-builtin",
                                            messages.text("settings.jmsDeepLink.rdpLaunchMode.builtin"),
                                            "IronRDP tab inside Netcatty",
                                            "icons/rdp-protocol.svg",
                                            Hsla::from(gpui_kit::rgb(0x3b82f6)),
                                        ),
                                        (
                                            "system",
                                            "sys-jms-rdp-system",
                                            messages.text("settings.jmsDeepLink.rdpLaunchMode.system"),
                                            if cfg!(target_os = "macos") {
                                                "Windows App / Microsoft Remote Desktop"
                                            } else {
                                                "mstsc.exe / OS default handler"
                                            },
                                            "icons/system-rdp-client.svg",
                                            ui.sky(),
                                        ),
                                    ]
                                    .into_iter()
                                    .map(|(mode_val, id, title, hint, icon_name, tint)| {
                                        let selected = view.state.jms_rdp_launch_mode == mode_val;
                                        div()
                                            .id(id)
                                            .flex_1()
                                            .min_w_0()
                                            .p(px(12.0))
                                            .rounded(px(12.0))
                                            .border_1()
                                            .border_color(if selected {
                                                tokens.primary.alpha(0.70)
                                            } else {
                                                tokens.border.alpha(0.60)
                                            })
                                            .bg(if selected {
                                                tokens.primary.alpha(0.08)
                                            } else {
                                                tokens.background.alpha(0.60)
                                            })
                                            .cursor_pointer()
                                            .hover(|s| {
                                                if selected {
                                                    s
                                                } else {
                                                    s.border_color(tokens.border)
                                                        .bg(tokens.secondary.alpha(0.50))
                                                }
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.jms_rdp_launch_mode = mode_val;
                                                this.persist_settings(&*cx);
                                                cx.notify();
                                            }))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(
                                                div()
                                                    .w(px(36.0))
                                                    .h(px(36.0))
                                                    .rounded(px(8.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .flex_shrink_0()
                                                    .bg(if selected {
                                                        tint
                                                    } else {
                                                        tint.alpha(0.12)
                                                    })
                                                    .child(
                                                        gpui_kit::svg().path(icon_name)
                                                            .size(px(18.0))
                                                            .text_color(if selected {
                                                                Hsla::from(gpui_kit::rgb(0xffffff))
                                                            } else {
                                                                tint
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .text_size(px(14.0))
                                                            .line_height(px(20.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(tokens.foreground)
                                                            .truncate()
                                                            .child(title),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .line_height(px(16.))
                                                            .text_color(tokens.muted_foreground)
                                                            .truncate()
                                                            .child(hint),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(16.0))
                                                    .h(px(16.0))
                                                    .rounded(px(999.0))
                                                    .border_1()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .flex_shrink_0()
                                                    .border_color(if selected {
                                                        tokens.primary
                                                    } else {
                                                        tokens.border.alpha(0.80)
                                                    })
                                                    .bg(if selected {
                                                        tokens.primary
                                                    } else {
                                                        Hsla::transparent_black()
                                                    })
                                                    .when(selected, |el| {
                                                        el.child(
                                                            Icon::new(IconName::Check)
                                                                .size(px(10.0))
                                                                .text_color(
                                                                    Hsla::from(gpui_kit::rgb(0xffffff)),
                                                                ),
                                                        )
                                                    }),
                                            )
                                    }),
                                ),
                        )
                        .at_setting("system-jms-rdp-launch-mode", view, cx),
                ],
            ),
        )));
    #[cfg(any(windows, test))]
    let explorer = topic.shows(Security).then(|| crate::explorer::enabled(cx)).flatten();
    #[cfg(not(any(windows, test)))]
    let explorer: Option<bool> = None;
    // SettingsSystemTab retains a search anchor when Explorer is unavailable.
    // Keep it out of the flex layout unless a search is navigating here.
    let root = root.when(topic.shows(Security) && explorer.is_none() && view.settings_focus.active == Some("system-explorer-context-menu"), |root| {
        root.child(div().h(px(0.)).at_setting("system-explorer-context-menu", view, cx))
    });
    #[cfg(any(windows, test))]
    let root = root.when_some(explorer, |root, enabled| {
        root.child(section_block(
            &tokens,
            messages.text("settings.explorerContextMenu.title"),
            setting_card(&tokens, vec![
                setting_row(
                    &tokens,
                    messages.text("settings.explorerContextMenu.enable"),
                    Some(messages.text("settings.explorerContextMenu.enableDesc")),
                    render_toggle("sys-explorer-context-menu", &tokens, enabled, |_, _, cx| {
                        crate::explorer::toggle(cx);
                        cx.notify();
                    }, cx),
                ).at_setting("system-explorer-context-menu", view, cx),
            ]),
        ))
    });
    let root = root.when(topic.shows(Storage), |page| page
        .child(super::diagnostics::section(view, &tokens, &ui, cx))
        .child(setting_card(&tokens, vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.system.diagnostics"),
                        Some(messages.text("settings.system.diagnostics.desc")),
                        render_outline_button(
                            "sys-verify-settings",
                            &tokens,
                            messages.text("settings.system.diagnostics.export"),
                            Some(IconName::Download),
                            move |this, _, _cx| {
                                this.refresh_temp_dir_metrics();
                                this.refresh_crash_logs();
                                let out_dir = this.state.temp_dir_path.clone();
                                let _ = std::fs::create_dir_all(&out_dir);
                                let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
                                let out_path = out_dir.join(format!("netcatty-diagnostics-{ts}.json"));
                                let bundle = serde_json::json!({
                                    "exportedAt": chrono::Utc::now().to_rfc3339(),
                                    "appVersion": env!("CARGO_PKG_VERSION"),
                                    "os": std::env::consts::OS,
                                    "arch": std::env::consts::ARCH,
                                    "crashLogFiles": this.state.crash_logs.len(),
                                    "sshDebugLogsEnabled": this.state.ssh_debug_logs_enabled,
                                    "autoLaunchEnabled": this.state.auto_launch_enabled,
                                    "sftpTransferConcurrency": this.state.sftp_transfer_concurrency,
                                    "tempDirFileCount": this.state.temp_dir_file_count,
                                });
                                match serde_json::to_string_pretty(&bundle)
                                    .ok()
                                    .and_then(|json| std::fs::write(&out_path, json).ok())
                                {
                                    Some(()) => {
                                        crate::chrome::overlays::toast_success(out_path.display().to_string(), None);
                                    }
                                    None => {
                                        crate::chrome::overlays::toast_error(messages.text("settings.system.diagnostics.failed"), None);
                                    }
                                }
                            },
                            cx,
                        ),
                    ),
                ],
        ))
        )
        .when(topic.shows(General), |page| page
        .child(section_block(
            &tokens,
            messages.text("settings.globalHotkey.title"),
            super::super::sections::spaced_setting_card(&tokens, vec![div().flex().flex_col().gap(px(16.)).children([
                    setting_row(
                        &tokens,
                        messages.text("settings.globalHotkey.enabled"),
                        Some(messages.text("settings.globalHotkey.enabledDesc")),
                        render_toggle(
                            "sys-global-hotkey",
                            &tokens,
                            view.state.global_hotkey_enabled,
                            |this, _, cx| {
                                this.apply_global_hotkey(!this.state.global_hotkey_enabled, this.state.global_hotkey.clone(), cx);
                            },
                            cx,
                        ),
                    ).at_setting("system-global-hotkey-enabled", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.globalHotkey.toggleWindow"),
                        Some(messages.text("settings.globalHotkey.toggleWindowDesc")),
                        div().flex().flex_col().gap_1().child(div().flex().gap_2().items_center()
                            .child(NcButton::new("sys-record-global", &ui)
                                .variant(NcButtonVariant::Outline).size(NcButtonSize::Sm)
                                .min_width(px(100.)).height(px(34.)).font_size(px(14.))

                                .disabled(!view.state.global_hotkey_enabled)
                                .label(if view.state.recording_shortcut.as_ref().is_some_and(|r| r.id == "toggle-window") {
                                    messages.text("settings.shortcuts.recording").to_owned()
                                } else { view.state.global_hotkey.clone() })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.state.global_hotkey_error = None;
                                    this.start_shortcut_recording("toggle-window", super::super::ShortcutRecordingTarget::Primary, window, cx);
                                })))
                            .child(div().id("sys-reset-global-tip")
                                .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(
                                    messages.text("settings.globalHotkey.reset")
                                ).build(w, cx))
                                .child(NcButton::new("sys-reset-global", &ui)
                                .variant(NcButtonVariant::Ghost).size(NcButtonSize::IconSm)
                                .icon(IconName::RotateCcw).width(px(22.)).icon_size(px(14.))
                                .disabled(!view.state.global_hotkey_enabled)
                                .accessibility_label(messages.text("settings.globalHotkey.reset"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.apply_global_hotkey(true, crate::shell::global_hotkey::DEFAULT_GLOBAL_HOTKEY.into(), cx);
                                })))))
                            .when(unregistered, |row| {
                                row.child(div().flex().items_center().gap_2()
                                    .child(div().debug_selector(|| "sys-global-unregistered".into())
                                        .text_color(tokens.destructive).text_sm()
                                        .child(messages.text("settings.globalHotkey.unregistered")))
                                    .child(NcButton::new("sys-global-retry", &ui)
                                        .variant(NcButtonVariant::Outline).size(NcButtonSize::Sm)
                                        .label(messages.text("settings.globalHotkey.retry"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cancel_shortcut_recording();
                                            this.state.global_hotkey_error = crate::shell::global_hotkey::sync_from_settings(
                                                true, Some(&this.state.global_hotkey), cx,
                                            ).error;
                                            cx.notify();
                                        }))))
                            })
                            .when_some(view.state.global_hotkey_error.clone(), |row, error| {
                                row.child(div().debug_selector(|| "sys-global-error".into())
                                    .max_w(px(300.)).text_color(tokens.destructive).text_xs().child(error))
                            }),
                    ).at_setting("system-global-hotkey-toggle", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.globalHotkey.closeToTray"),
                        Some(messages.text("settings.globalHotkey.closeToTrayDesc")),
                        render_toggle(
                            "sys-close-to-tray",
                            &tokens,
                            view.state.close_to_tray,
                            |this, _, cx| {
                                this.state.close_to_tray = !this.state.close_to_tray;
                                crate::shell::tray::set_close_to_tray(this.state.close_to_tray, cx);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("system-close-to-tray", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.globalHotkey.showTrayIcon"),
                        Some(messages.text("settings.globalHotkey.showTrayIconDesc")),
                        render_toggle(
                            "sys-show-tray",
                            &tokens,
                            view.state.show_tray_icon,
                            |this, _, cx| {
                                this.state.show_tray_icon = !this.state.show_tray_icon;
                                crate::shell::tray::set_visible(this.state.show_tray_icon, cx);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("system-show-tray-icon", view, cx),
                ]).when(!view.state.show_tray_icon, |card| card.child(
                    div().text_sm().text_color(tokens.muted_foreground)
                        .child(messages.text("settings.globalHotkey.showTrayIconHiddenHint"))
                )).into_any_element()]),
        ))
        .child(super::diagnostics::hint(&tokens, messages.text("settings.globalHotkey.hint")))
        );
    root
}
