use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;
use gpui_kit::component::scroll::Scrollbar;

#[path = "update_card.rs"]
pub(crate) mod update_card;

pub(in crate::chrome::settings) fn render_system_tab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    crate::chrome::settings::view_init::ensure_temp_dir_metrics_loaded(
        window.window_handle().window_id(),
    );
    let messages = crate::chrome::i18n::Messages::current(cx);
    let checked=cx.try_global::<crate::shell::LastReleaseCheck>().map(|t|t.0)
        .or_else(||view.settings_runtime.as_ref()?.last_release_check());
    let mut update_hint=String::new();
    if let Some(checked)=checked{
        let minutes=crate::runtime::settings_runtime::release_cache::now_ms().saturating_sub(checked)/60_000;
        let age=match minutes {
            0=>messages.text("settings.update.lastCheckedJustNow").to_owned(),
            1..=59=>messages.text("settings.update.lastCheckedMinutesAgo").replace("{n}",&minutes.to_string()),
            _=>messages.text("settings.update.lastCheckedHoursAgo").replace("{n}",&(minutes/60).to_string()),
        };
        update_hint.push_str(messages.text("settings.update.lastCheckedPrefix"));
        update_hint.push_str(&age);
        update_hint.push('　');
    }
    update_hint.push_str(messages.text("settings.update.hint"));
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);

    let unregistered = view.state.global_hotkey_enabled && cx
        .try_global::<crate::shell::global_hotkey::GlobalHotkeyManager>()
        .is_some_and(|manager| {
            let status = manager.status();
            !status.enabled || status.hotkey.as_deref() != Some(view.state.global_hotkey.as_str())
        });

    let proxy_url_state = UiInputRegistry::ensure(
        "settings.system.proxy.url",
        &view.state.network_proxy_url,
        "http://127.0.0.1:7890",
        window,
        &mut *cx,
    );
    let proxy_bypass_state = UiInputRegistry::ensure(
        "settings.system.proxy.bypass",
        &view.state.network_proxy_bypass,
        messages.text("settings.system.networkProxy.bypass.placeholder"),
        window,
        &mut *cx,
    );

    let temp_dir_display = view.state.temp_dir_path.display().to_string();
    let app_lock_active = view.state.app_lock_enabled;
    let app_lock_timeout_str = view.state.app_lock_timeout_minutes.to_string();

    let root = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(24.0))
        .child(update_card::render_software_update_section(
            view,
            &tokens,
            &ui,
            messages,
            update_hint,
            cx,
        ))
        // Launch at Login
        .child(section_block(
            &tokens,
            messages.text("settings.autoLaunch.title"),
            setting_card(&tokens,vec![div().py(px(16.)).child(setting_row(
                &tokens,
                messages.text("settings.autoLaunch.enabled"),
                Some(messages.text(if view.state.auto_launch_supported{
                    "settings.autoLaunch.enabledDesc"
                }else{"settings.autoLaunch.unsupportedDesc"})),
                render_toggle("sys-auto-launch",&tokens,view.state.auto_launch_supported && view.state.auto_launch_enabled,
                    |this,_,cx| this.toggle_login_start(cx),cx)
                    .disabled(!view.state.auto_launch_supported),
            ).at_setting("system-auto-launch", view, cx)).into_any_element()]),
        ))
        // Network Proxy (live-updating HTTP Proxy URL + Bypass NcInputs + official SettingHint)
        .child(section_block(
            &tokens,
            messages.text("settings.system.networkProxy.title"),
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(22.0))
                .child(setting_card(
                    &tokens,
                    {
                        let mut rows = vec![div().py(px(16.)).child(setting_row(
                            &tokens,
                            messages.text("settings.system.networkProxy.mode"),
                            Some(messages.text("settings.system.networkProxy.description")),
                            render_select_dropdown(
                                "sys-network-proxy",
                                view,
                                &tokens,
                                view.state.network_proxy_mode,
                                &[("Use system proxy", messages.text("settings.system.networkProxy.mode.system")),
                                    ("Direct connection",messages.text("settings.system.networkProxy.mode.direct")),
                                    ("Custom proxy",messages.text("settings.system.networkProxy.mode.custom"))],
                                106.0,
                                |this, chosen, _, cx| {
                                    this.state.network_proxy_mode = match chosen.as_ref(){
                                        "Custom proxy"=>"Custom proxy",
                                        "Direct connection"=>"Direct connection",
                                        _=>"Use system proxy",
                                    };
                                    this.persist_settings(&*cx);
                                },
                                cx,
                            ),
                        ).at_setting("system-network-proxy-mode", view, cx)).into_any_element()];
                        if view.state.network_proxy_mode == "Custom proxy" {
                            rows.push(setting_row(
                                &tokens,
                                messages.text("settings.system.networkProxy.url"),
                                Some(messages.text("settings.system.networkProxy.url.desc")),
                                div().w(px(256.0)).child(
                                    NcInput::new(&proxy_url_state, &ui)
                                        .size(NcInputSize::Sm)
                                        .monospace(true),
                                ),
                            ).at_setting("system-network-proxy-url", view, cx));
                            rows.push(setting_row(
                                &tokens,
                                messages.text("settings.system.networkProxy.bypass"),
                                Some(messages.text("settings.system.networkProxy.bypass.desc")),
                                div().w(px(256.0)).child(
                                    NcInput::new(&proxy_bypass_state, &ui)
                                        .size(NcInputSize::Sm)
                                        .monospace(true),
                                ),
                            ).at_setting("system-network-proxy-bypass", view, cx));
                        }
                        rows
                    },
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("settings.system.networkProxy.hint")),
                ),
        ))
        // App Lock (`AppLockSettingsSection.tsx`)
        .child(section_block(
            &tokens,
            messages.text("settings.appLock.title"),
            setting_card(
                &tokens,
                {
                    let mut rows = vec![
                        setting_row(
                            &tokens,
                            messages.text("settings.appLock.enable"),
                            Some(if app_lock_active {
                                messages.text("settings.appLock.enabledStatus")
                            } else {
                                messages.text("settings.appLock.description")
                            }),
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    NcBadge::new(
                                        messages.text(if app_lock_active { "common.enabled" } else { "common.disabled" }),
                                        &ui,
                                    )
                                    .variant(if app_lock_active {
                                        NcBadgeVariant::Success
                                    } else {
                                        NcBadgeVariant::Secondary
                                    }),
                                )
                                .when(!app_lock_active, |el| {
                                    el.child(
                                        NcButton::new("sys-applock-setup-btn", &ui)
                                            .variant(NcButtonVariant::Default)
                                            .size(NcButtonSize::Compact)
                                            .icon(IconName::Lock)
                                            .label(messages.text("settings.appLock.setupTitle"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                open_app_lock_dialog(
                                                    this,
                                                    AppLockDialogMode::Setup,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .when(app_lock_active, |el| {
                                    el.child(
                                        NcButton::new("sys-applock-change-btn", &ui)
                                            .variant(NcButtonVariant::Outline)
                                            .size(NcButtonSize::Compact)
                                            .label(messages.text("settings.appLock.changePasswordTitle"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                open_app_lock_dialog(
                                                    this,
                                                    AppLockDialogMode::Change,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        NcButton::new("sys-applock-disable-btn", &ui)
                                            .variant(NcButtonVariant::Destructive)
                                            .size(NcButtonSize::Compact)
                                            .label(messages.text("settings.appLock.disable"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                open_app_lock_dialog(
                                                    this,
                                                    AppLockDialogMode::Disable,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                }),
                        ).at_setting("system-app-lock", view, cx),
                        setting_row(
                            &tokens,
                            messages.text("settings.appLock.timeout"),
                            Some(messages.text("settings.appLock.timeoutDesc")),
                            render_select_dropdown(
                                "sys-app-lock-timeout",
                                view,
                                &tokens,
                                app_lock_timeout_str,
                                &[
                                    ("0", messages.text("settings.appLock.timeout.0")),
                                    ("1", messages.text("settings.appLock.timeout.1")),
                                    ("5", messages.text("settings.appLock.timeout.5")),
                                    ("15", messages.text("settings.appLock.timeout.15")),
                                    ("30", messages.text("settings.appLock.timeout.30")),
                                    ("60", messages.text("settings.appLock.timeout.60")),
                                ],
                                150.0,
                                |this, chosen, _, cx| {
                                    if let Some(mins) =
                                        app_lock_timeout_minutes_from_str(chosen.as_ref())
                                    {
                                        let Some(sr) = this.settings_runtime.as_mut() else { return };
                                        if let Err(error) = sr.set_lock_timeout(mins) {
                                            crate::chrome::overlays::toast_error(error.to_string(), None);
                                            return;
                                        }
                                        this.state.app_lock_timeout_minutes = mins;
                                        cx.set_global(crate::runtime::settings_runtime::LockSettingsChanged(sr.root_dir().into()));
                                    }
                                },
                                cx,
                            ),
                        ).at_setting("system-app-lock-timeout", view, cx),
                    ];
                    let bio_label = view
                        .state
                        .system_unlock_label
                        .as_deref()
                        .unwrap_or("Biometric unlock");
                    if view.state.system_unlock_supported && view.state.system_unlock_available {
                        let title=messages.format("settings.appLock.systemUnlock.label",&[("label",bio_label)]);
                        let desc = if app_lock_active {
                            messages.format("settings.appLock.systemUnlock.desc",&[("label",bio_label)])
                        } else {
                            messages.text("settings.appLock.enableAfterPassword").to_string()
                        };
                        rows.push(setting_row(
                            &tokens,
                            title,
                            Some(desc.as_str()),
                            div()
                                .id("sys-system-unlock-wrap")
                                .debug_selector(|| "sys-system-unlock-wrap".into())
                                .when(!app_lock_active || view.state.system_unlock_busy, |el| el.opacity(0.5))
                                .child(render_toggle(
                                    "sys-system-unlock",
                                    &tokens,
                                    app_lock_active && view.state.system_unlock_enabled,
                                    |this, _, cx| {
                                        if this.state.app_lock_enabled {
                                            this.toggle_system_unlock(cx);
                                        }
                                    },
                                    cx,
                                )),
                        ));
                        if app_lock_active && view.state.system_unlock_enabled {
                            let auto_desc = messages.format("settings.appLock.systemUnlock.autoPrompt.desc",&[("label",bio_label)]);
                            rows.push(setting_row(
                                &tokens,
                                messages.format("settings.appLock.systemUnlock.autoPrompt.label",&[("label",bio_label)]),
                                Some(auto_desc.as_str()),
                                render_toggle(
                                    "sys-system-unlock-auto-prompt",
                                    &tokens,
                                    view.state.system_unlock_auto_prompt_enabled,
                                    |this, _, cx| {
                                        this.toggle_system_unlock_auto_prompt(cx);
                                    },
                                    cx,
                                ),
                            ));
                        }
                    } else {
                        let status_text = if view.state.system_unlock_supported {
                            "Unavailable"
                        } else {
                            "Not supported"
                        };
                        rows.push(setting_row(
                            &tokens,
                            "Biometric unlock",
                            Some("Touch ID or Windows Hello is not available on this platform."),
                            div()
                                .id("sys-system-unlock-unsupported")
                                .debug_selector(|| "sys-system-unlock-unsupported".into())
                                .child(
                                    NcBadge::new(status_text, &ui)
                                        .variant(NcBadgeVariant::Secondary),
                                ),
                        ));
                    }
                    if let Some(ref err) = view.state.system_unlock_error {
                        rows.push(
                            div()
                                .w_full()
                                .py(px(6.0))
                                .text_size(px(12.0))
                                .text_color(tokens.destructive)
                                .child(format!("Biometric unlock error: {err}"))
                                .into_any_element(),
                        );
                    }
                    if let Some(ref notice) = view.state.app_lock_status_notice {
                        rows.push(
                            div()
                                .w_full()
                                .py(px(8.0))
                                .text_size(px(12.0))
                                .text_color(tokens.primary)
                                .child(notice.clone())
                                .into_any_element(),
                        );
                    }
                    rows
                },
            ),
        ))
        .child(super::protection::section(view,cx).at_setting("system-credentials", view, cx))
        // Crash Logs (Electron SettingsSystemTab.tsx:996-1112, settings-307..309)
        .child(section_block(
            &tokens,
            messages.text("settings.system.crashLogs.title"),
            super::diagnostics::storage_card(
                "sys-crash-card",
                &tokens,
                {
                    let mut rows = vec![
                        div().text_size(px(14.)).line_height(px(20.)).text_color(tokens.muted_foreground)
                            .child(messages.text("settings.system.crashLogs.description"))
                            .into_any_element()
                    ];
                    if view.state.crash_logs.is_empty() {
                        rows.push(
                            div()
                                .id("sys-crash-logs-empty")
                                .text_size(px(14.0))
                                .line_height(px(20.))
                                .italic()
                                .text_color(tokens.muted_foreground)
                                .child(messages.text("settings.system.crashLogs.noLogs"))
                                .into_any_element(),
                        );
                    } else {
                        for log in &view.state.crash_logs {
                            let file_name = log.file_name.clone();
                            let expanded =
                                view.state.expanded_crash_log.as_deref() == Some(file_name.as_str());
                            let header_id = format!("sys-crash-log-{file_name}");
                            let click_name = file_name.clone();
                            let mut card = div()
                                .w_full()
                                .my(px(4.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(tokens.border.alpha(0.60))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id(SharedString::from(header_id))
                                        .w_full()
                                        .px(px(12.0))
                                        .py(px(8.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(13.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(tokens.muted.alpha(0.50)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_crash_log(&click_name);
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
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
                                                        .font_family(MONO_FONT_FAMILY)
                                                        .text_color(tokens.foreground)
                                                        .child(log.date.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(tokens.muted_foreground)
                                                        .child(format!("({})", messages.format("settings.system.crashLogs.entries", &[("count", &log.entry_count.to_string())]))),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(tokens.muted_foreground)
                                                .child(format_bytes_human(log.size)),
                                        ),
                                );
                            if expanded && !view.state.expanded_crash_entries.is_empty() {
                                let scroll_state = window.use_keyed_state(
                                    "settings.system.crash_log_entries_scroll",
                                    cx,
                                    |_, _| (String::new(), UniformListScrollHandle::new()),
                                );
                                let scroll_handle = {
                                    let needs_reset = scroll_state.read(cx).0 != file_name;
                                    if needs_reset {
                                        scroll_state.update(cx, |state, _| {
                                            state.0 = file_name.clone();
                                            state.1.scroll_to_item(0, ScrollStrategy::Top);
                                        });
                                    }
                                    scroll_state.read(cx).1.clone()
                                };
                                let entries_len = view.state.expanded_crash_entries.len();
                                let has_stack = view
                                    .state
                                    .expanded_crash_entries
                                    .iter()
                                    .any(|entry| entry.stack.is_some());
                                let row_height = if has_stack { 104.0 } else { 58.0 };
                                let list_height = (entries_len as f32 * row_height).min(256.0);
                                let entity = cx.entity();
                                let border_subtle = tokens.border.alpha(0.30);
                                let muted_fg = tokens.muted_foreground;
                                let fg = tokens.foreground;
                                let destructive = tokens.destructive;
                                let destructive_bg = tokens.destructive.alpha(0.10);
                                let muted_bg = tokens.muted;

                                let list = div()
                                    .id("sys-crash-log-entries")
                                    .relative()
                                    .w_full()
                                    .h(px(list_height))
                                    .border_t_1()
                                    .border_color(tokens.border.alpha(0.60))
                                    .child(
                                        uniform_list(
                                            "sys-crash-log-entries-list",
                                            entries_len,
                                            move |range, _, cx| {
                                                let entries =
                                                    &entity.read(cx).state.expanded_crash_entries;
                                                range
                                                    .filter_map(|idx| {
                                                        let entry = entries.get(idx)?;
                                                        let mut row = div()
                                                            .w_full()
                                                            .h(px(row_height))
                                                            .overflow_hidden()
                                                            .px(px(12.0))
                                                            .py(px(8.0))
                                                            .flex()
                                                            .flex_col()
                                                            .gap(px(4.0))
                                                            .text_size(px(12.0))
                                                            .when(idx > 0, |el| {
                                                                el.border_t_1()
                                                                    .border_color(border_subtle)
                                                            })
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap(px(10.0))
                                                                    .flex_shrink_0()
                                                                    .child(
                                                                        div()
                                                                            .font_family(
                                                                                MONO_FONT_FAMILY,
                                                                            )
                                                                            .text_color(muted_fg)
                                                                            .child(
                                                                                entry
                                                                                    .timestamp
                                                                                    .clone(),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .px(px(6.0))
                                                                            .py(px(2.0))
                                                                            .rounded(px(4.0))
                                                                            .bg(destructive_bg)
                                                                            .text_color(destructive)
                                                                            .font_weight(
                                                                                FontWeight::MEDIUM,
                                                                            )
                                                                            .child(
                                                                                entry.source.clone(),
                                                                            ),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .truncate()
                                                                    .font_family(MONO_FONT_FAMILY)
                                                                    .text_color(fg)
                                                                    .child(entry.message.clone()),
                                                            );
                                                        if let Some(ref stack) = entry.stack {
                                                            row = row.child(
                                                                div()
                                                                    .mt(px(4.0))
                                                                    .max_h(px(40.0))
                                                                    .overflow_hidden()
                                                                    .p(px(6.0))
                                                                    .rounded(px(4.0))
                                                                    .bg(muted_bg)
                                                                    .font_family(MONO_FONT_FAMILY)
                                                                    .text_size(px(11.0))
                                                                    .text_color(muted_fg)
                                                                    .child(stack.clone()),
                                                            );
                                                        }
                                                        Some(row)
                                                    })
                                                    .collect()
                                            },
                                        )
                                        .track_scroll(&scroll_handle)
                                        .size_full(),
                                    )
                                    .child(
                                        Scrollbar::vertical(&scroll_handle)
                                            .id("sys-crash-log-entries-scrollbar"),
                                    );
                                card = card.child(list);
                            }
                            rows.push(card.into_any_element());
                        }
                    }

                    let has_logs = !view.state.crash_logs.is_empty();
                    rows.push(
                        div()
                            .w_full()
                            .flex_wrap()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                NcButton::new("sys-crash-logs-refresh", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .icon(IconName::RefreshCw)
                                    .icon_size(px(14.))
                                    .gap_px(px(6.))
                                    .label(messages.text("settings.system.refresh"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_crash_logs();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                NcButton::new("sys-crash-logs-clear", &ui)
                                    .variant(NcButtonVariant::OutlineDestructive)
                                    .size(NcButtonSize::Sm)
                                    .icon(IconName::Trash)
                                    .icon_size(px(14.))
                                    .gap_px(px(6.))
                                    .label(messages.text("settings.system.crashLogs.clear"))
                                    .disabled(!has_logs)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_crash_logs(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                super::diagnostics::open_folder_button(
                                    "sys-crash-logs-open-dir",
                                    true,
                                    {
                                        let path = view.crash_logs_dir();
                                        move || {
                                            std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
                                            open_directory_in_os(&path)
                                        }
                                    },
                                    &ui,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                    );
                    if let Some(ref notice) = view.state.crash_log_notice {
                        rows.push(
                            div()
                                .pb(px(6.0))
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(notice.clone())
                                .into_any_element(),
                        );
                    }
                    rows
                },
            ),
        ).child(super::diagnostics::hint(&tokens, messages.text("settings.system.crashLogs.hint")))
        .at_setting("system-crash-logs", view, cx))
        // Temporary Files & Cache (live netcatty_temp_dir + temp_dir_size_bytes + clear_temp_dir)
    ;
    attach_system_tab_lower_sections(root, view, &tokens, &ui, messages, window, &temp_dir_display, unregistered, cx)
}
