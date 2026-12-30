//! Thin facade for the Settings Plugins tab matching Electron `SettingsPluginsTab.tsx`
//! and `PluginManagementDialog.tsx` 1:1:
//! - Landing page (`PluginSettingsLanding` + `PluginLogSettings`)
//! - `PluginManagementDialog` (`max-w-[1180px]`, `h-[min(88dvh,900px)]`) with unified top toolbar:
//!   - Left: `TabsList` (`Installed plugins N`, `Official marketplace`, `Third-party marketplace`)
//!   - Right: `PluginStatus` info button, contextual `Check for updates` / `Refresh`,
//!     `Install from GitHub`, and `Import .ncpkg`
//! - Direct tab content without redundant nested card wrappers.

mod catalog_icon;
mod installed;
mod installed_manager;
mod marketplace;
mod marketplace_detail;
pub(crate) mod package_details;
mod permissions_panel;
mod readme;
mod shared;
mod third_party;

use super::*;
use netcatty_domain::plugin_market::{DISTRIBUTION_ORIGIN, OFFICIAL_SOURCE_ID};

pub(super) fn render_plugins_tab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let active_view = view.state.plugins_view;
    let dialog_open = active_view != PluginsSubView::Landing;
    let landing = render_landing_view(view, window, dialog_open, cx);
    if !dialog_open {
        return landing.into_any_element();
    }

    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let dialog_width = (f32::from(window.viewport_size().width) - 32.0).clamp(640.0, 1180.0);
    let page = render_manager_dialog_content(view, window, active_view, cx);

    div()
        .w_full()
        .child(landing)
        .child(
            NcDialog::new(
                "plugins-manager",
                messages.text("settings.plugins.title"),
                &ui,
            )
            .width(dialog_width)
            .list_viewport(0.88, 900.0, 14.0)
            .title_font_size(18.0)
            .on_close(cx.listener(|this, _, _, cx| {
                this.state.plugins_view = PluginsSubView::Landing;
                this.state.plugin_market.selected_installed_plugin_id = None;
                this.state.plugin_catalog_selected = None;
                this.state.plugin_market.confirm_third_party_install = None;
                this.state.plugin_market.status_info_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("plugins-manager-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .pt(px(16.0))
                    .pb(px(24.0))
                    .px(px(24.0))
                    .child(page),
            ),
        )
        .into_any_element()
}

fn render_landing_view(
    view: &SettingsWindowView,
    window: &mut Window,
    dialog_open: bool,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let dark = usize::from(view.appearance.read(cx).resolved_mode() == ResolvedThemeMode::Dark);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(24.0))
        .children(installed::render_landing_section(
            view,
            window,
            &tokens,
            &ui,
            &messages,
            dark,
            dialog_open,
            cx,
        ))
}

fn render_manager_dialog_content(
    view: &SettingsWindowView,
    window: &mut Window,
    active_view: PluginsSubView,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let dark = usize::from(view.appearance.read(cx).resolved_mode() == ResolvedThemeMode::Dark);
    let market = &view.state.plugin_market;

    let installed_count = view.state.plugins.len();
    let active_tp_source = market
        .selected_third_party_source_id
        .as_deref()
        .and_then(|sid| {
            view.state
                .plugin_sources
                .iter()
                .find(|s| s.enabled && s.source_id() == sid)
        })
        .cloned();

    // Determine contextual offline error + refresh target for the active catalog tab
    let (offline_error, refresh_target) = match active_view {
        PluginsSubView::Marketplace => {
            let in_detail = market.detail_source_id == OFFICIAL_SOURCE_ID
                && view.state.plugin_catalog_selected.is_some();
            let err = market.official_catalog.error.clone();
            let target = (!in_detail).then(|| {
                (
                    OFFICIAL_SOURCE_ID.to_owned(),
                    DISTRIBUTION_ORIGIN.to_owned(),
                    true,
                    market.official_catalog.loading,
                )
            });
            (err, target)
        }
        PluginsSubView::ThirdParty => {
            if let Some(src) = active_tp_source.as_ref() {
                let sid = src.source_id();
                let in_detail = market.detail_source_id == sid
                    && view.state.plugin_catalog_selected.is_some();
                let cat = market.third_party_catalogs.get(&sid);
                let err = cat.and_then(|c| c.error.clone());
                let loading = cat.is_some_and(|c| c.loading);
                let target = (!in_detail).then(|| (sid, src.origin.clone(), false, loading));
                (err, target)
            } else {
                (None, None)
            }
        }
        _ => (None, None),
    };
    let notice_count = usize::from(offline_error.is_some());

    let mut root = div().w_full().flex().flex_col().gap(px(16.0));

    // Top toolbar row matching Electron `SettingsPluginsTab.tsx:32-45`
    let mut right_actions = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0));

    // PluginStatus info icon button (`h-8 w-8 text-muted-foreground` + optional count dot)
    right_actions = right_actions.child(
        div()
            .id("plugins-status-info")
            .relative()
            .w(px(32.0))
            .h(px(32.0))
            .flex_shrink_0()
            .rounded(px(6.0))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .text_color(tokens.muted_foreground)
            .hover(|s| s.bg(tokens.muted.alpha(0.60)).text_color(tokens.foreground))
            .child(Icon::new(IconName::Info).size(px(15.0)))
            .when(notice_count > 0, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(1.0))
                        .right(px(1.0))
                        .h(px(14.0))
                        .min_w(px(14.0))
                        .px(px(2.0))
                        .rounded_full()
                        .bg(tokens.muted)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .child(notice_count.to_string()),
                )
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.plugin_market.status_info_open =
                    !this.state.plugin_market.status_info_open;
                cx.notify();
            })),
    );

    // Installed tab -> Check for updates button (when plugins.len() > 0)
    if active_view == PluginsSubView::Installed && installed_count > 0 {
        let check_label = messages.text(if market.update_check_busy {
            "settings.plugins.landing.checkingUpdates"
        } else {
            "settings.plugins.landing.checkUpdates"
        });
        right_actions = right_actions.child(
            NcButton::new("plugins-manager-check-updates", &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Compact)
                .disabled(
                    market.update_check_busy || market.installing_plugin_id.is_some(),
                )
                .label(check_label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.check_for_plugin_updates(cx);
                })),
        );
    }

    // Marketplace / ThirdParty tab -> Refresh button in top toolbar (matching Electron portal)
    if let Some((sid, origin, is_official, loading)) = refresh_target {
        right_actions = right_actions.child(
            NcButton::new(
                SharedString::from(format!("plugins-market-refresh-{sid}")),
                &ui,
            )
            .variant(NcButtonVariant::Outline)
            .size(NcButtonSize::Compact)
            .disabled(loading)
            .label(messages.text("common.refresh"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ensure_catalog_loaded(&sid, &origin, is_official, true, cx);
            })),
        );
    }

    // Always on right: Install from GitHub + Import .ncpkg (matching Electron SettingsPluginsTab.tsx:42-43)
    right_actions = right_actions
        .child(
            NcButton::new("plugins-market-github", &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Compact)
                .icon(IconName::Github)
                .label(messages.text("settings.plugins.github.install"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.discard_github_review_file_only();
                    this.state.github_install_open = true;
                    this.state.github_install_error = None;
                    this.state.github_install_accepted = false;
                    cx.notify();
                })),
        )
        .child(
            NcButton::new("plugins-import-pkg", &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Compact)
                .icon(IconName::FolderOpen)
                .label(messages.text("settings.plugins.manager.import"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.choose_plugin_package(cx);
                })),
        );

    root = root.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(render_manager_tabs(
                active_view,
                installed_count,
                &tokens,
                &ui,
                &messages,
                cx,
            ))
            .child(right_actions),
    );

    // Optional toggled PluginStatus info callout
    if market.status_info_open {
        let note_key = if active_view == PluginsSubView::ThirdParty {
            "settings.plugins.sources.note"
        } else {
            "settings.plugins.market.note"
        };
        let offline_key = if active_view == PluginsSubView::ThirdParty {
            "settings.plugins.sources.offline"
        } else {
            "settings.plugins.market.offline"
        };
        root = root.child(
            div()
                .w_full()
                .p(px(12.0))
                .rounded(px(8.0))
                .bg(tokens.popover)
                .border_1()
                .border_color(tokens.border)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(tokens.muted_foreground)
                .when_some(offline_error.clone(), |el, err| {
                    el.child(
                        div()
                            .text_color(tokens.foreground)
                            .child(messages.text(offline_key)),
                    )
                    .child(div().text_color(tokens.destructive).child(err))
                    .child(div().h(px(1.0)).w_full().bg(tokens.border.alpha(0.60)))
                })
                .child(messages.text("settings.plugins.manager.preview"))
                .child(messages.text(note_key)),
        );
    }

    if let Some(message) = view.state.plugin_import_status.clone() {
        root = root.child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.muted_foreground)
                .child(message),
        );
    }

    // Active tab content (direct, no redundant nested SettingCard wrapper)
    match active_view {
        PluginsSubView::Installed | PluginsSubView::Landing => {
            root = root.child(installed_manager::render_installed_manager(
                view, window, &tokens, &ui, &messages, dark, cx,
            ));
        }
        PluginsSubView::Marketplace => {
            root = root.child(marketplace::render_marketplace_browser(
                view, window, &tokens, None, cx,
            ));
        }
        PluginsSubView::ThirdParty => {
            root = root.child(third_party::render_third_party_section(
                view, window, &tokens, &ui, cx,
            ));
        }
    }

    root
}

/// 1:1 Electron `TabsList` (`bg-muted/50 rounded-md p-1`) + `TabsTrigger` (`px-3 py-1.5 text-sm font-medium`).
/// Preserves exact debug selectors: `plugins-subtabs-installed`, `plugins-subtabs-marketplace`, `plugins-subtabs-thirdparty`.
fn render_manager_tabs(
    active_view: PluginsSubView,
    installed_count: usize,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: &crate::chrome::i18n::Messages,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let items: [(&'static str, &str, Option<usize>, PluginsSubView); 3] = [
        (
            "installed",
            messages.text("settings.plugins.manager.installed"),
            Some(installed_count),
            PluginsSubView::Installed,
        ),
        (
            "marketplace",
            messages.text("settings.plugins.sources.official"),
            None,
            PluginsSubView::Marketplace,
        ),
        (
            "thirdparty",
            messages.text("settings.plugins.sources.thirdparty"),
            None,
            PluginsSubView::ThirdParty,
        ),
    ];

    div()
        .id("plugins-subtabs")
        .p(px(4.0))
        .rounded(px(6.0))
        .bg(tokens.muted.alpha(0.50))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .children(items.into_iter().map(|(id, label, count, target_view)| {
            let active = active_view == target_view;
            let bg_active = tokens.background;
            let fg_active = tokens.foreground;
            let fg_muted = tokens.muted_foreground;
            let shadow = ui.card_shadow();

            div()
                .id(SharedString::from(format!("plugins-subtabs-{id}")))
                .debug_selector(move || format!("plugins-subtabs-{id}"))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .text_size(px(13.0))
                .line_height(px(18.0))
                .font_weight(FontWeight::MEDIUM)
                .when(active, |el| {
                    el.bg(bg_active).text_color(fg_active).shadow(shadow)
                })
                .when(!active, |el| {
                    el.text_color(fg_muted)
                        .hover(move |s| s.text_color(fg_active))
                })
                .child(label.to_owned())
                .when_some(count, |el, n| {
                    el.child(
                        div()
                            .ml(px(6.0))
                            .text_color(fg_muted)
                            .child(n.to_string()),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.plugin_market.selected_installed_plugin_id = None;
                    this.state.plugin_market.status_info_open = false;
                    this.state.plugins_view = match target_view {
                        PluginsSubView::Marketplace => {
                            this.ensure_catalog_loaded(
                                OFFICIAL_SOURCE_ID,
                                DISTRIBUTION_ORIGIN,
                                true,
                                false,
                                cx,
                            );
                            PluginsSubView::Marketplace
                        }
                        PluginsSubView::ThirdParty => {
                            if this
                                .state
                                .plugin_market
                                .selected_third_party_source_id
                                .is_none()
                            {
                                if let Some(first) = this
                                    .state
                                    .plugin_sources
                                    .iter()
                                    .find(|s| s.enabled)
                                    .cloned()
                                {
                                    let sid = first.source_id();
                                    let origin = first.origin.clone();
                                    this.state.plugin_market.selected_third_party_source_id =
                                        Some(sid.clone());
                                    this.ensure_catalog_loaded(&sid, &origin, false, false, cx);
                                }
                            }
                            PluginsSubView::ThirdParty
                        }
                        other => other,
                    };
                    cx.notify();
                }))
        }))
        .into_any_element()
}
