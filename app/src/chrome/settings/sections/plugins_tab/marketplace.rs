//! Official & Third-party Marketplace catalog browser matching Electron `PluginMarketplace.tsx` 1:1:
//! - Search input + `{count} plugins` result counter
//! - Clean loading / offline error / empty / no-results states
//! - Responsive `.plugin-marketplace-grid` (`repeat(auto-fill, minmax(280px, 1fr))`, 16px gap)
//! - `.plugin-card` (`min-h-[200px] p-4 rounded-lg gap-3`, light shadow / dark `bg-muted/20`)
//! - 32px `PluginBrandIcon`, semibold title, `PluginAuthorRow` (with `BadgeCheck`), 3-line description,
//!   `version · license` + `View details`, and `Installed`/`Update`/`Source example` badges.

use netcatty_domain::plugin_market::{
    CatalogEntry, CatalogInstallAction, DISTRIBUTION_ORIGIN,
    OFFICIAL_SOURCE_ID, PluginSource, filter_catalog, resolve_catalog_action,
};

use super::super::*;
use super::catalog_icon::render_catalog_icon;
use super::marketplace_detail::render_detail_view;
use super::shared::{
    clamp_three_lines, render_plugin_author_row,
    render_plugin_card_grid, style_plugin_card,
};

pub(super) fn render_marketplace_browser(
    view: &SettingsWindowView,
    window: &mut Window,
    tokens: &NetcattyTokens,
    third_party: Option<&PluginSource>,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let ui = to_ui_tokens(tokens);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let dark = usize::from(view.appearance.read(cx).resolved_mode() == ResolvedThemeMode::Dark);
    let is_dark = dark == 1;
    let input_owner = window.window_handle().window_id();
    let is_official = third_party.is_none();
    let source_id = third_party
        .map(PluginSource::source_id)
        .unwrap_or_else(|| OFFICIAL_SOURCE_ID.to_owned());
    let origin = third_party
        .map(|s| s.origin.clone())
        .unwrap_or_else(|| DISTRIBUTION_ORIGIN.to_owned());

    let entries: &[CatalogEntry] = if is_official {
        &view.state.plugin_market.official_catalog.entries
    } else {
        view.state
            .plugin_market
            .third_party_catalogs
            .get(&source_id)
            .map(|c| c.entries.as_slice())
            .unwrap_or(&[])
    };
    let loading = if is_official {
        view.state.plugin_market.official_catalog.loading
    } else {
        view.state
            .plugin_market
            .third_party_catalogs
            .get(&source_id)
            .is_some_and(|c| c.loading)
    };
    let offline_error = if is_official {
        view.state.plugin_market.official_catalog.error.clone()
    } else {
        view.state
            .plugin_market
            .third_party_catalogs
            .get(&source_id)
            .and_then(|c| c.error.clone())
    };

    // Detail view if an entry is selected for this source
    if view.state.plugin_market.detail_source_id == source_id {
        if let Some(entry) = view
            .state
            .plugin_catalog_selected
            .as_ref()
            .and_then(|id| entries.iter().find(|item| &item.id == id))
            .cloned()
        {
            return render_detail_view(
                view,
                &entry,
                &source_id,
                &origin,
                third_party,
                offline_error.as_deref(),
                tokens,
                &ui,
                &messages,
                dark,
                cx,
            );
        }
    }

    let search_key = format!("settings.plugins.market.search.{source_id}");
    let search_input = UiInputRegistry::ensure(
        &search_key,
        "",
        messages.text("settings.plugins.market.search"),
        window,
        cx,
    );
    let query = UiInputRegistry::value(input_owner, &search_key, cx);
    let filtered = filter_catalog(entries, &query);
    let count_str = filtered.len().to_string();
    let results_label = messages.format(
        "settings.plugins.market.results",
        &[("count", count_str.as_str())],
    );

    let sid_retry = source_id.clone();
    let origin_retry = origin.clone();

    // <div className="plugin-marketplace-catalog space-y-3">
    let mut container = div().w_full().min_w_0().flex().flex_col().gap(px(12.0));

    // Search row + result count (`flex items-center gap-3`)
    container = container.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .child(div().flex_1().min_w_0().child(NcInput::new(&search_input, &ui)))
            .when(!loading, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(results_label),
                )
            }),
    );

    // Subtle catalog error banner with Retry (only when empty or fatal)
    if let Some(err) = offline_error {
        if entries.is_empty() {
            container = container.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .text_size(px(12.0))
                    .text_color(tokens.destructive)
                    .child(err)
                    .child(
                        div().child(
                            NcButton::new(
                                SharedString::from(format!("plugins-market-retry-{source_id}")),
                                &ui,
                            )
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Compact)
                            .label(messages.text("settings.plugins.market.retry"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ensure_catalog_loaded(
                                    &sid_retry,
                                    &origin_retry,
                                    is_official,
                                    true,
                                    cx,
                                );
                            })),
                        ),
                    ),
            );
        }
    }

    // Loading / Empty / No results / Responsive 3-col Card Grid
    if loading && entries.is_empty() {
        container = container.child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.loading")),
        );
    } else if entries.is_empty() {
        container = container.child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.market.empty")),
        );
    } else if filtered.is_empty() {
        container = container.child(
            div()
                .w_full()
                .p(px(24.0))
                .rounded(px(8.0))
                .border_1()
                .border_dashed()
                .border_color(tokens.border)
                .text_center()
                .text_size(px(14.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.market.noResults")),
        );
    } else {
        let cards: Vec<AnyElement> = filtered
            .into_iter()
            .map(|entry| {
                render_catalog_card(
                    view,
                    entry,
                    &source_id,
                    &origin,
                    is_official,
                    tokens,
                    &messages,
                    dark,
                    is_dark,
                    cx,
                )
            })
            .collect();
        container = container.child(render_plugin_card_grid(cards, window, 16.0));
    }

    container.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_catalog_card(
    view: &SettingsWindowView,
    entry: &CatalogEntry,
    source_id: &str,
    origin: &str,
    is_official: bool,
    tokens: &NetcattyTokens,
    messages: &crate::chrome::i18n::Messages,
    dark: usize,
    is_dark: bool,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let installed_item = view.state.plugins.iter().find(|p| p.id == entry.id);
    let installed_source = installed_item.map(|plugin| &plugin.source);
    let action = resolve_catalog_action(
        entry,
        source_id,
        installed_item.map(|p| p.version.as_str()),
        installed_source,
    );

    let is_installed_here = matches!(
        action,
        CatalogInstallAction::InstalledCurrent | CatalogInstallAction::Update { .. }
    );
    let is_update = matches!(action, CatalogInstallAction::Update { .. });
    let is_conflict = matches!(action, CatalogInstallAction::SourceConflict { .. });
    let has_badges = is_installed_here || is_conflict || entry.source_example();
    let official_badge = is_official && entry.officially_maintained(source_id, origin);

    let entry_clone = entry.clone();
    let sid_open = source_id.to_owned();
    let origin_open = origin.to_owned();
    let desc_preview = clamp_three_lines(&entry.description);

    let card = style_plugin_card(
        div()
            .debug_selector({
                let sel = format!("plugins-market-card-{}", entry.id);
                move || sel.clone()
            })
            .id(SharedString::from(format!("plugins-market-card-{}", entry.id)))
            .cursor_pointer(),
        tokens,
        is_dark,
    );

    card.on_click(cx.listener(move |this, _, _, cx| {
        this.state.plugin_catalog_saved_scroll = this.state.plugin_catalog_scroll;
        this.state.plugin_catalog_scroll = 0.0;
        this.state.plugin_catalog_selected = Some(entry_clone.id.clone());
        this.state.plugin_market.detail_source_id = sid_open.clone();
        this.fetch_readme_for_entry(
            entry_clone.clone(),
            sid_open.clone(),
            origin_open.clone(),
            is_official,
            false,
            cx,
        );
        cx.notify();
    }))
    // Icon (32px) + Name (`text-sm font-semibold leading-5`)
    .child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .child(render_catalog_icon(
                view, entry, source_id, origin, dark, 32.0, tokens,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.0))
                    .line_height(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.foreground)
                    .child(entry.name.clone()),
            ),
    )
    // Author row (`PluginAuthorRow`: author + optional BadgeCheck)
    .child(render_plugin_author_row(
        &entry.author,
        official_badge,
        None,
        tokens,
    ))
    // 3-line description (`line-clamp-3 text-sm leading-5 text-muted-foreground`)
    .child(
        div()
            .flex_1()
            .text_size(px(14.0))
            .line_height(px(20.0))
            .text_color(tokens.muted_foreground)
            .child(desc_preview),
    )
    // Footer: `{version} · {license}` | `View details`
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
            .text_size(px(12.0))
            .line_height(px(16.0))
            .child(
                div()
                    .text_color(tokens.muted_foreground)
                    .child(format!("{} · {}", entry.version, entry.license)),
            )
            .child(
                div()
                    .text_color(tokens.foreground)
                    .child(messages.text("settings.plugins.manager.details")),
            ),
    )
    // Bottom badges (`rounded bg-muted px-2 py-0.5 text-xs`)
    .when(has_badges, |el| {
        el.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .text_size(px(12.0))
                .line_height(px(16.0))
                .when(is_installed_here, |row| {
                    row.child(
                        div()
                            .rounded(px(4.0))
                            .bg(tokens.muted)
                            .px(px(8.0))
                            .py(px(2.0))
                            .text_color(tokens.foreground)
                            .child(messages.text("settings.plugins.market.installed")),
                    )
                })
                .when(is_update, |row| {
                    row.child(
                        div()
                            .rounded(px(4.0))
                            .bg(Hsla::from(rgb(0x059669)).opacity(0.15))
                            .px(px(8.0))
                            .py(px(2.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if is_dark {
                                rgb(0x34d399)
                            } else {
                                rgb(0x047857)
                            })
                            .child(messages.text("settings.plugins.market.update")),
                    )
                })
                .when(is_conflict, |row| {
                    row.child(
                        div()
                            .rounded(px(4.0))
                            .bg(Hsla::from(rgb(0xf59e0b)).opacity(0.15))
                            .px(px(8.0))
                            .py(px(2.0))
                            .text_color(if is_dark {
                                rgb(0xfbbf24)
                            } else {
                                rgb(0xb45309)
                            })
                            .child("Other source"),
                    )
                })
                .when(entry.source_example(), |row| {
                    row.child(
                        div()
                            .rounded(px(4.0))
                            .bg(tokens.muted.alpha(0.40))
                            .px(px(8.0))
                            .py(px(2.0))
                            .text_color(tokens.muted_foreground)
                            .child(messages.text("settings.plugins.market.sourceBadge")),
                    )
                }),
        )
    })
    .into_any_element()
}
