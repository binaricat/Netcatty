//! Installed plugins tab inside `PluginManagementDialog` matching Electron
//! `PluginPackageManager.tsx` 1:1:
//! - Grid view: source filter + search bar + responsive 3-col `.plugin-card` grid
//!   (32px brand icon, name, `Enabled`/`Disabled` pill button, `PluginAuthorRow`, 3-line description,
//!   version + optional emerald update pill + `View details`)
//! - Detail view: `<- Installed plugins` back button + centered `max-w-[920px]` article
//!   (48px brand icon, `text-xl font-semibold`, header Update + Enabled/Disabled pills,
//!   `PluginAuthorRow`, description, version, optional README, `Compatibility and permissions`,
//!   and `PluginPermissionPanel` with amber Revoke + destructive `Uninstall`).

use netcatty_domain::plugin_market::{
    ManifestInspection, ManifestPermissionSummary, describe_plugin_permission_localized,
};

use super::super::*;
use super::package_details::render_manifest_and_permissions;
use super::permissions_panel::render_plugin_permission_panel;
use super::readme::render_readme_content;
use super::shared::{
    clamp_three_lines, find_catalog_entry_for_installed, is_official_maintained,
    render_plugin_author_row, render_plugin_brand_icon, render_plugin_card_grid,
    render_state_pill_button, render_update_pill, short_source_badge,
    style_plugin_card,
};
use crate::chrome::settings::LocalPluginItem;
use crate::chrome::settings::plugin_market_actions::ReadmeFetchState;

pub(super) fn render_installed_manager(
    view: &SettingsWindowView,
    window: &mut Window,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: &crate::chrome::i18n::Messages,
    dark: usize,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let is_dark = dark == 1;
    let selected_plugin = view
        .state
        .plugin_market
        .selected_installed_plugin_id
        .as_deref()
        .and_then(|id| view.state.plugins.iter().find(|p| p.id == id));

    if let Some(plugin) = selected_plugin {
        return render_installed_detail(view, plugin, tokens, ui, messages, dark, cx);
    }

    let input_owner = window.window_handle().window_id();
    let market = &view.state.plugin_market;
    let search_key = "settings.plugins.manager.installed.search";
    let search_input = UiInputRegistry::ensure(
        search_key,
        "",
        messages.text("settings.plugins.market.search"),
        window,
        cx,
    );
    let query = UiInputRegistry::value(input_owner, search_key, cx)
        .trim()
        .to_lowercase();

    // Collect distinct sources for the Electron source filter `<select>`
    let mut source_options: Vec<(String, String)> = vec![(
        String::new(),
        messages.text("settings.plugins.sources.all").to_owned(),
    )];
    for plugin in &view.state.plugins {
        let src = &plugin.source;
        if !source_options
            .iter()
            .any(|(existing, _)| existing == &src.id)
        {
            source_options.push((
                src.id.clone(),
                src.origin.clone().unwrap_or_else(|| src.label.clone()),
            ));
        }
    }

    let active_source_filter = &view.state.plugin_market.installed_source_filter;
    let visible: Vec<&LocalPluginItem> = view
        .state
        .plugins
        .iter()
        .filter(|plugin| {
            if !active_source_filter.is_empty() && plugin.source.id != *active_source_filter {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            [
                plugin.name.as_str(),
                plugin.publisher.as_str(),
                plugin.description.as_str(),
                plugin.id.as_str(),
            ]
            .iter()
            .any(|v| v.to_lowercase().contains(&query))
        })
        .collect();

    let mut root = div().w_full().flex().flex_col().gap(px(16.0));

    if !view.state.plugins.is_empty() {
        // Source filter `<select>` (Electron PluginPackageManager.tsx line 94)
        let selected_label = source_options
            .iter()
            .find(|(id, _)| id == active_source_filter)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| messages.text("settings.plugins.sources.all").to_owned());
        let option_pairs: Vec<(String, String)> = source_options;
        root = root.child(
            div().flex().flex_row().items_center().gap(px(12.0)).child(
                NcButton::new("plugins-installed-source-filter", ui)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Compact)
                    .label(selected_label)
                    .trailing_icon(IconName::ChevronDown)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let cur = &this.state.plugin_market.installed_source_filter;
                        let pos = option_pairs
                            .iter()
                            .position(|(id, _)| id == cur)
                            .unwrap_or(0);
                        let next = (pos + 1) % option_pairs.len();
                        this.state.plugin_market.installed_source_filter =
                            option_pairs[next].0.clone();
                        cx.notify();
                    })),
            ),
        );

        // Search `<Input>` (Electron PluginPackageManager.tsx line 95)
        root = root.child(NcInput::new(&search_input, ui));
    }

    if let Some(err) = &market.update_check_error {
        root = root.child(
            div()
                .text_size(px(14.0))
                .text_color(tokens.destructive)
                .child(err.clone()),
        );
    }

    if view.state.plugins.is_empty() {
        root = root.child(
            div()
                .w_full()
                .p(px(32.0))
                .rounded(px(12.0))
                .border_1()
                .border_dashed()
                .border_color(tokens.border)
                .text_center()
                .text_size(px(14.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.manager.empty")),
        );
    } else if visible.is_empty() {
        root = root.child(
            div()
                .w_full()
                .p(px(24.0))
                .text_center()
                .text_size(px(14.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.market.noResults")),
        );
    } else {
        let cards: Vec<AnyElement> = visible
            .into_iter()
            .map(|plugin| {
                render_installed_card(view, plugin, tokens, messages, dark, is_dark, cx)
            })
            .collect();
        root = root.child(render_plugin_card_grid(cards, window, 12.0));
    }

    root.into_any_element()
}

fn render_installed_card(
    view: &SettingsWindowView,
    plugin: &LocalPluginItem,
    tokens: &NetcattyTokens,
    messages: &crate::chrome::i18n::Messages,
    dark: usize,
    is_dark: bool,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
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

    let toggle_id = plugin.id.clone();
    let next_enabled = !plugin.enabled;
    let was_enabled = plugin.enabled;
    let open_id_icon = plugin.id.clone();
    let open_id_name = plugin.id.clone();
    let open_id_details = plugin.id.clone();

    let description_text = if plugin.description.trim().is_empty() {
        messages
            .text("settings.plugins.manager.noDescription")
            .to_owned()
    } else {
        clamp_three_lines(&plugin.description)
    };
    let pill_label = messages
        .text(if plugin.enabled {
            "settings.plugins.manager.enabled"
        } else {
            "settings.plugins.manager.disabled"
        })
        .to_owned();

    let card = style_plugin_card(
        div().id(SharedString::from(format!("installed-card-{}", plugin.id))),
        tokens,
        is_dark,
    );

    card
        // Header: 32px icon + name + ml-auto state pill button
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "installed-card-icon-{}",
                            plugin.id
                        )))
                        .cursor_pointer()
                        .rounded(px(8.0))
                        .hover(|s| s.opacity(0.85))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            open_detail(this, &open_id_icon, cx);
                        }))
                        .child(render_plugin_brand_icon(
                            Some(&plugin.icons),
                            plugin.brand_icon.as_ref(),
                            dark,
                            32.0,
                            tokens,
                        )),
                )
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "installed-card-name-{}",
                            plugin.id
                        )))
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .child(plugin.name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            open_detail(this, &open_id_name, cx);
                        })),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex_shrink_0()
                        .debug_selector({
                            let sel = format!("plugin-actions-{}-{}", plugin.id, plugin.enabled);
                            move || sel.clone()
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(render_state_pill_button(
                            SharedString::from(format!("plugin-toggle-{}", plugin.id)),
                            format!("plugin-toggle-{}", plugin.id),
                            plugin.enabled,
                            pill_label,
                            tokens,
                            cx.listener(move |this, _, _, cx| {
                                this.change_installed_plugin(
                                    toggle_id.clone(),
                                    Some(next_enabled),
                                    cx,
                                );
                            }),
                        )),
                ),
        )
        // Author + source row
        .child(render_plugin_author_row(
            &plugin.publisher,
            official,
            Some(source_badge),
            tokens,
        ))
        // Description (3-line preview)
        .child(
            div()
                .flex_1()
                .text_size(px(14.0))
                .line_height(px(20.0))
                .text_color(tokens.muted_foreground)
                .child(description_text),
        )
        // Footer: version + optional update pill | View details ghost button
        .child(
            div()
                .mt_auto()
                .pt(px(4.0))
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(plugin.version.clone()),
                        )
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
                                SharedString::from(format!("plugin-update-{pid}")),
                                format!("plugin-update-{pid}"),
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
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "installed-card-details-{}",
                            plugin.id
                        )))
                        .h(px(28.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(tokens.muted.alpha(0.60)))
                        .flex()
                        .items_center()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .child(messages.text("settings.plugins.manager.details"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            open_detail(this, &open_id_details, cx);
                        })),
                ),
        )
        .into_any_element()
}

fn open_detail(view: &mut SettingsWindowView, id: &str, cx: &mut Context<SettingsWindowView>) {
    view.state.plugin_market.selected_installed_plugin_id = Some(id.to_owned());
    let selected = view.state.plugins.iter().find(|p| p.id == id).and_then(|plugin| {
        let entry = find_catalog_entry_for_installed(view, plugin)?;
        Some((entry.clone(), plugin.source.id.clone(), plugin.source.origin.clone()?))
    });
    if let Some((entry, source_id, origin)) = selected {
        let official = source_id == netcatty_domain::plugin_market::OFFICIAL_SOURCE_ID;
        view.fetch_readme_for_entry(entry, source_id, origin, official, false, cx);
    }
    cx.notify();
}

fn render_installed_detail(
    view: &SettingsWindowView,
    plugin: &LocalPluginItem,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: &crate::chrome::i18n::Messages,
    dark: usize,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let locale = messages.locale();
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

    let toggle_id = plugin.id.clone();
    let next_enabled = !plugin.enabled;
    let was_enabled = plugin.enabled;
    let remove_id = plugin.id.clone();
    let remove_name = plugin.name.clone();

    let pill_label = messages
        .text(if plugin.enabled {
            "settings.plugins.manager.enabled"
        } else {
            "settings.plugins.manager.disabled"
        })
        .to_owned();

    // Check if there is a matching catalog entry for manifest inspection & README
    let (inspection, archive_sha) = if let Some(entry) = catalog_entry.as_ref() {
        (
            entry.inspect_manifest(),
            entry.artifact.as_ref().map(|a| a.sha256.clone()),
        )
    } else {
        (
            ManifestInspection {
                id: plugin.id.clone(),
                name: plugin.name.clone(),
                version: plugin.version.clone(),
                publisher: plugin.publisher.clone(),
                description: plugin.description.clone(),
                runtime: if plugin.permissions.is_empty() {
                    "theme".to_owned()
                } else {
                    "browser".to_owned()
                },
                engines_netcatty: "*".to_owned(),
                engines_api: "*".to_owned(),
                permissions: plugin
                    .permissions
                    .iter()
                    .map(|p| {
                        let desc = describe_plugin_permission_localized(p, locale);
                        ManifestPermissionSummary {
                            permission: p.clone(),
                            required: true,
                            sensitive: desc.sensitive,
                            resources: Vec::new(),
                            reason: None,
                        }
                    })
                    .collect(),
                ..Default::default()
            },
            None,
        )
    };

    let description_text = if plugin.description.trim().is_empty() {
        messages
            .text("settings.plugins.manager.noDescription")
            .to_owned()
    } else {
        plugin.description.clone()
    };

    let uninstall_btn = NcButton::new(
        SharedString::from(format!("plugin-uninstall-{}", plugin.id)),
        ui,
    )
    .variant(NcButtonVariant::Destructive)
    .size(NcButtonSize::Compact)
    .label(messages.text("settings.plugins.manager.remove"))
    .on_click(cx.listener(move |this, _, _, cx| {
        this.plugin_removal = Some(crate::chrome::settings::plugin_removal::Confirmation::new(
            remove_id.clone(),
            remove_name.clone(),
        ));
        cx.notify();
    }))
    .into_any_element();

    let mut article = div()
        .w_full()
        .max_w(px(920.0))
        .mx_auto()
        .flex()
        .flex_col()
        .gap(px(24.0))
        // Grouped header block (`space-y-2`): 48px icon + 20px semibold name + actions, then author + description + version
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .child(render_plugin_brand_icon(
                            Some(&plugin.icons),
                            plugin.brand_icon.as_ref(),
                            dark,
                            48.0,
                            tokens,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(20.0))
                                .line_height(px(26.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.foreground)
                                .child(plugin.name.clone()),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex_shrink_0()
                                .debug_selector({
                                    let sel = format!("plugin-actions-{}-{}", plugin.id, plugin.enabled);
                                    move || sel.clone()
                                })
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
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
                                        SharedString::from(format!("plugin-update-{pid}")),
                                        format!("plugin-update-{pid}"),
                                        label,
                                        is_updating,
                                        busy_updating,
                                        true,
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
                                })
                                .child(render_state_pill_button(
                                    SharedString::from(format!("plugin-toggle-{}", plugin.id)),
                                    format!("plugin-toggle-{}", plugin.id),
                                    plugin.enabled,
                                    pill_label,
                                    tokens,
                                    cx.listener(move |this, _, _, cx| {
                                        this.change_installed_plugin(
                                            toggle_id.clone(),
                                            Some(next_enabled),
                                            cx,
                                        );
                                    }),
                                )),
                        ),
                )
                .child(render_plugin_author_row(
                    &plugin.publisher,
                    official,
                    Some(source_badge),
                    tokens,
                ))
                .child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(19.0))
                        .text_color(tokens.muted_foreground)
                        .child(description_text),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(plugin.version.clone()),
                ),
        );

    // Optional README when catalog entry has cached README
    if let Some(entry) = catalog_entry {
        let src = &plugin.source;
        let readme_key = crate::chrome::settings::plugin_market_actions::readme_key(&src.id, entry);
        if let Some(ReadmeFetchState::Loaded(md)) =
            view.state.plugin_market.readme_cache.get(&readme_key)
        {
            article = article.child(
                div()
                    .w_full()
                    .pt(px(16.0))
                    .border_t_1()
                    .border_color(tokens.border.alpha(0.60))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.foreground)
                            .child("README"),
                    )
                    .child(render_readme_content(md, tokens, entry, &src.id, src.origin.as_deref().unwrap_or_default(), dark)),
            );
        }
    }

    // Single-column stack matching Electron `PluginPackageManager.tsx`:
    // README -> Compatibility and permissions (`PluginPackageDetails`) -> Permissions (`PluginPermissionPanel` + `Uninstall`).
    article = article
        .child(
            div()
                .w_full()
                .pt(px(16.0))
                .border_t_1()
                .border_color(tokens.border.alpha(0.60))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.foreground)
                        .child(messages.text("settings.plugins.market.manifest")),
                )
                .child(render_manifest_and_permissions(
                    &inspection,
                    archive_sha.as_deref(),
                    locale,
                    tokens,
                )),
        )
        .child(render_plugin_permission_panel(
            view,
            &plugin.id,
            tokens,
            Some(uninstall_btn),
            cx,
        ));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_start()
                .child(
                    NcButton::new("plugins-installed-back", ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::Compact)
                        .icon(IconName::ArrowLeft)
                        .label(messages.text("settings.plugins.manager.installed"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.plugin_market.selected_installed_plugin_id = None;
                            cx.notify();
                        })),
                ),
        )
        .child(article)
        .into_any_element()
}
