//! Settings -> Plugins landing view matching Electron `PluginSettingsLanding.tsx`
//! and `PluginLogSettings.tsx` 1:1:
//! - Options section: Plugin manager (`Browse`) + Local plugin logs (`Configure` + inline rows)
//! - Installed plugins · N section: `Check for updates` + Refresh icon button, search input,
//!   and compact divided `SettingCard` rows (40px brand icon, clickable name + version + optional
//!   emerald update pill, `PluginAuthorRow` with source, right-side Toggle).

use super::super::*;
use super::shared::{
    find_catalog_entry_for_installed, is_official_maintained, render_plugin_author_row,
    render_plugin_brand_icon, render_update_pill, short_source_badge,
};
use crate::chrome::settings::plugin_market_actions::format_bytes_short;

pub(super) fn render_landing_section(
    view: &SettingsWindowView,
    window: &mut Window,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: &crate::chrome::i18n::Messages,
    dark: usize,
    dialog_open: bool,
    cx: &mut Context<SettingsWindowView>,
) -> Vec<AnyElement> {
    let installed_count = view.state.plugins.len();
    let market = &view.state.plugin_market;
    let log_status = market.log_status.as_ref();
    let zh = messages.locale().starts_with("zh");
    let input_owner = window.window_handle().window_id();

    let log_title = if zh {
        "本地插件日志"
    } else {
        "Local plugin logs"
    };
    let log_desc = if zh {
        "选择是否在此设备保存审计记录和诊断日志。"
    } else {
        "Choose whether to keep audit records and diagnostics on this device."
    };
    let log_status_label = if view.state.plugin_debug_logs {
        messages.text("common.enabled").to_owned()
    } else {
        messages.text("common.disabled").to_owned()
    };
    let log_configure_label = if view.state.plugins_log_config_open {
        messages.text("common.close")
    } else if zh {
        "配置"
    } else {
        "Configure"
    };

    let mut option_rows = vec![
        setting_row(
            tokens,
            messages.text("settings.plugins.landing.manager"),
            Some(messages.text("settings.plugins.landing.managerDescription")),
            render_outline_button(
                "plugins-browse-btn",
                tokens,
                messages.text("settings.plugins.landing.browse"),
                None,
                |this, _, cx| {
                    this.state.plugin_market.selected_installed_plugin_id = None;
                    this.state.plugin_catalog_selected = None;
                    this.state.plugins_view = PluginsSubView::Installed;
                    this.ensure_catalog_loaded(
                        netcatty_domain::plugin_market::OFFICIAL_SOURCE_ID,
                        netcatty_domain::plugin_market::DISTRIBUTION_ORIGIN,
                        true,
                        false,
                        cx,
                    );
                },
                cx,
            ),
        ),
        setting_row(
            tokens,
            log_title,
            Some(log_desc),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(log_status_label),
                )
                .child(render_outline_button(
                    "plugins-logs-configure",
                    tokens,
                    log_configure_label,
                    None,
                    |this, _, cx| {
                        this.state.plugins_log_config_open = !this.state.plugins_log_config_open;
                        this.refresh_plugin_logs();
                        cx.notify();
                    },
                    cx,
                )),
        ),
    ];

    if view.state.plugins_log_config_open {
        let save_label = if zh {
            "将宿主审计日志保存到本地"
        } else {
            "Save host audit logs locally"
        };
        let save_desc = if zh {
            "保存宿主确认的操作和授权结果，不保存敏感正文。"
        } else {
            "Save host-observed operations and authorization outcomes without sensitive bodies."
        };
        option_rows.push(setting_row(
            tokens,
            save_label,
            Some(save_desc),
            render_toggle(
                "plugins-debug-logs",
                tokens,
                view.state.plugin_debug_logs,
                |this, _, cx| {
                    this.state.plugin_debug_logs = !this.state.plugin_debug_logs;
                    this.apply_plugin_logging_config(cx);
                },
                cx,
            ),
        ));
        option_rows.push(setting_row(
            tokens,
            if zh { "日志级别" } else { "Log level" },
            Some(if zh {
                "记录插件运行时消息的最低级别。"
            } else {
                "Minimum severity recorded for plugin runtime messages."
            }),
            render_select_str_dropdown(
                "plugins-log-level",
                view,
                tokens,
                view.state.plugin_log_level,
                &["Error", "Warn", "Info", "Debug"],
                130.0,
                |this, chosen, _, cx| {
                    this.state.plugin_log_level = chosen;
                    this.apply_plugin_logging_config(cx);
                },
                cx,
            ),
        ));
        let stats_text = if let Some(st) = log_status {
            if zh {
                format!(
                    "已用 {}（{} 个文件，最多 {} MiB）。丢弃 {} 条，写入错误 {} 次。",
                    format_bytes_short(st.bytes_on_disk),
                    st.file_count,
                    st.max_bytes / (1024 * 1024),
                    st.dropped_records,
                    st.write_errors
                )
            } else {
                format!(
                    "{} across {} file{} (up to {} MiB). Dropped: {}. Write errors: {}.",
                    format_bytes_short(st.bytes_on_disk),
                    st.file_count,
                    if st.file_count == 1 { "" } else { "s" },
                    st.max_bytes / (1024 * 1024),
                    st.dropped_records,
                    st.write_errors
                )
            }
        } else if zh {
            "仅保存在此设备，不上传或同步。".to_owned()
        } else {
            "Files stay on this device with no upload or sync.".to_owned()
        };
        option_rows.push(
            div()
                .w_full()
                .py(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(stats_text),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            NcButton::new("plugins-logs-open-folder", ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Compact)
                                .label(if zh { "打开文件夹" } else { "Open folder" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_plugin_logs_folder(cx);
                                })),
                        )
                        .child(
                            NcButton::new("plugins-logs-clear", ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Compact)
                                .label(if zh { "清除日志…" } else { "Clear logs…" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_plugin_logs(cx);
                                })),
                        )
                        .child(
                            NcButton::new("plugins-logs-refresh", ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Compact)
                                .label(if zh { "刷新" } else { "Refresh" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_plugin_logs();
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        );
    }

    // Update banner matching PluginSettingsLanding.tsx lines 52-54
    let update_banner = if let Some(err) = &market.update_check_error {
        Some(
            div()
                .text_size(px(14.0))
                .text_color(tokens.destructive)
                .child(err.clone())
                .into_any_element(),
        )
    } else if let Some(summary) = &market.update_check_summary {
        let checked_s = summary.checked.to_string();
        let updates_s = view
            .state
            .plugins
            .iter()
            .filter(|p| view.current_plugin_update(p).is_some())
            .count()
            .to_string();
        let skipped_s = summary.skipped.to_string();
        let mut msg = messages.format(
            "settings.plugins.landing.updateSummary",
            &[
                ("checked", checked_s.as_str()),
                ("updates", updates_s.as_str()),
                ("skipped", skipped_s.as_str()),
            ],
        );
        if summary.failed_sources > 0 {
            let failed_s = summary.failed_sources.to_string();
            msg.push(' ');
            msg.push_str(&messages.format(
                "settings.plugins.landing.updateSourcesFailed",
                &[("count", failed_s.as_str())],
            ));
        }
        msg.push(' ');
        msg.push_str(messages.text("settings.plugins.landing.updateReview"));
        Some(
            div()
                .text_size(px(12.0))
                .text_color(tokens.muted_foreground)
                .child(msg)
                .into_any_element(),
        )
    } else {
        None
    };

    // Landing search input (matching PluginSettingsLanding.tsx line 61)
    let search_key = "settings.plugins.landing.search";
    let search_input = UiInputRegistry::ensure(
        search_key,
        "",
        messages.text("settings.plugins.landing.search"),
        window,
        cx,
    );
    let needle = UiInputRegistry::value(input_owner, search_key, cx)
        .trim()
        .to_lowercase();
    let visible: Vec<&crate::chrome::settings::LocalPluginItem> = view
        .state
        .plugins
        .iter()
        .filter(|plugin| {
            if needle.is_empty() {
                return true;
            }
            [
                plugin.name.as_str(),
                plugin.id.as_str(),
                plugin.publisher.as_str(),
                plugin.description.as_str(),
                plugin.source.label.as_str(),
            ]
            .iter()
            .any(|v| v.to_lowercase().contains(&needle))
        })
        .collect();

    let installed_title = format!(
        "{} · {installed_count}",
        messages.text("settings.plugins.manager.installed")
    );
    let check_label = messages.text(if market.update_check_busy {
        "settings.plugins.landing.checkingUpdates"
    } else {
        "settings.plugins.landing.checkUpdates"
    });

    let mut installed_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .min_h(px(32.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(section_header(tokens, installed_title))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            NcButton::new("plugins-check-updates", ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Compact)
                                .disabled(installed_count == 0 || market.update_check_busy)
                                .label(check_label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.check_for_plugin_updates(cx);
                                })),
                        )
                        .child(
                            NcButton::new("plugins-refresh", ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconSm)
                                .icon(IconName::RefreshCw)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_installed_plugins(cx);
                                })),
                        ),
                ),
        )
        .when_some(update_banner, |el, banner| el.child(banner));

    if view.state.plugins.is_empty() {
        installed_section = installed_section.child(
            div()
                .text_size(px(14.0))
                .line_height(px(20.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.landing.empty")),
        );
    } else {
        installed_section = installed_section.child(NcInput::new(&search_input, ui));
        if visible.is_empty() {
            installed_section = installed_section.child(
                div()
                    .text_size(px(14.0))
                    .line_height(px(20.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("settings.plugins.market.noResults")),
            );
        } else {
            installed_section = installed_section.child(setting_card(
                tokens,
                visible
                    .into_iter()
                    .map(|plugin| {
                        render_landing_plugin_row(
                            view,
                            plugin,
                            tokens,
                            messages,
                            dark,
                            dialog_open,
                            cx,
                        )
                    })
                    .collect(),
            ));
        }
    }

    vec![
        section_block(
            tokens,
            messages.text("settings.plugins.landing.options"),
            setting_card(tokens, option_rows),
        )
        .into_any_element(),
        installed_section.into_any_element(),
    ]
}

fn render_landing_plugin_row(
    view: &SettingsWindowView,
    plugin: &crate::chrome::settings::LocalPluginItem,
    tokens: &NetcattyTokens,
    messages: &crate::chrome::i18n::Messages,
    dark: usize,
    dialog_open: bool,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let toggle_id = plugin.id.clone();
    let detail_id_icon = plugin.id.clone();
    let detail_id_name = plugin.id.clone();
    let next_enabled = !plugin.enabled;
    let catalog_entry = find_catalog_entry_for_installed(view, plugin);
    let official = is_official_maintained(&plugin.source, catalog_entry);
    let source_badge = short_source_badge(&plugin.source, messages);

    let update_candidate = view.current_plugin_update(plugin).cloned();
    let is_updating = view
        .state
        .plugin_market
        .installing_plugin_id
        .as_deref()
        == Some(plugin.id.as_str());
    let busy_updating = view.state.plugin_market.installing_plugin_id.is_some();
    let was_enabled = plugin.enabled;

    let toggle_dom_id = if dialog_open {
        format!("landing-plugin-toggle-{}", plugin.id)
    } else {
        format!("plugin-toggle-{}", plugin.id)
    };

    // Exact Electron SettingRow: `flex justify-between items-center py-3 gap-4`
    div()
        .w_full()
        .py(px(12.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        // Leading: 40x40 clickable brand icon
        .child(
            div()
                .id(SharedString::from(format!(
                    "landing-plugin-icon-{}",
                    plugin.id
                )))
                .flex_shrink_0()
                .rounded(px(8.0))
                .cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.plugin_market.selected_installed_plugin_id =
                        Some(detail_id_icon.clone());
                    this.state.plugins_view = PluginsSubView::Installed;
                    cx.notify();
                }))
                .child(render_plugin_brand_icon(
                    Some(&plugin.icons),
                    plugin.brand_icon.as_ref(),
                    dark,
                    40.0,
                    tokens,
                )),
        )
        // Center: name + version + optional emerald update pill, then PluginAuthorRow
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "landing-plugin-name-{}",
                                    plugin.id
                                )))
                                .min_w_0()
                                .truncate()
                                .cursor_pointer()
                                .text_size(px(14.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.foreground)
                                .hover(|s| s.underline())
                                .child(plugin.name.clone())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.plugin_market.selected_installed_plugin_id =
                                        Some(detail_id_name.clone());
                                    this.state.plugins_view = PluginsSubView::Installed;
                                    cx.notify();
                                })),
                        )
                        .when(!plugin.version.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(tokens.muted_foreground)
                                    .child(plugin.version.clone()),
                            )
                        })
                        .when_some(update_candidate, |el, candidate| {
                            let pid = candidate.plugin_id.clone();
                            let label = if is_updating {
                                messages.text("settings.plugins.market.updating").to_owned()
                            } else {
                                format!(
                                    "{} {}",
                                    messages.text("settings.plugins.market.update"),
                                    candidate.available_version
                                )
                            };
                            el.child(render_update_pill(
                                SharedString::from(format!("landing-plugin-update-{pid}")),
                                format!("landing-plugin-update-{pid}"),
                                label,
                                is_updating,
                                busy_updating,
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    if this.state.plugin_market.installing_plugin_id.is_none() {
                                        this.install_plugin_update(
                                            candidate.clone(),
                                            was_enabled,
                                            cx,
                                        );
                                    }
                                }),
                            ))
                        }),
                )
                .child(render_plugin_author_row(
                    &plugin.publisher,
                    official,
                    Some(source_badge),
                    tokens,
                )),
        )
        // Right: Toggle (`h-5 w-9`)
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .when(plugin.has_settings && plugin.enabled && !dialog_open, |el| {
                    let id = plugin.id.clone();
                    let title = plugin.name.clone();
                    let digest = plugin.archive_sha256.clone();
                    el.child(NcButton::new(SharedString::from(format!("plugin-preferences-{id}")), &to_ui_tokens(tokens))
                        .size(NcButtonSize::Sm)
                        .variant(NcButtonVariant::Outline)
                        .icon(IconName::Settings)
                        .on_click(cx.listener(move |v,_,w,cx| {
                            v.open_plugin_preferences(&id,&digest,title.clone(),w,cx)
                        })))
                })
                .child(render_toggle(
                    SharedString::from(toggle_dom_id),
                    tokens,
                    plugin.enabled,
                    move |this, _, cx| {
                        this.change_installed_plugin(toggle_id.clone(), Some(next_enabled), cx);
                    },
                    cx,
                )),
        )
        .into_any_element()
}
