//! Third-party plugin sources browser & manager matching Electron `PluginThirdPartyMarket.tsx` 1:1:
//! - Top bar (`flex flex-wrap items-center gap-3`): source selector + `Manage sources` outline button
//! - Empty state (`py-8 text-center text-sm text-muted-foreground` + `Add source` outline button)
//! - Direct `render_marketplace_browser` (no redundant outer card wrapper)
//! - `Manage sources` `NcDialog` (`rounded-lg bg-muted/30 p-3` source cards + add HTTPS source form)

use netcatty_domain::plugin_market::{PluginSource, canonical_third_party_origin};

use super::super::*;
use super::marketplace::render_marketplace_browser;

pub(super) fn render_third_party_section(
    view: &SettingsWindowView,
    window: &mut Window,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let input_owner = window.window_handle().window_id();
    let enabled_sources: Vec<PluginSource> = view
        .state
        .plugin_sources
        .iter()
        .filter(|s| s.enabled)
        .cloned()
        .collect();
    let selected_source = view
        .state
        .plugin_market
        .selected_third_party_source_id
        .as_deref()
        .and_then(|sid| enabled_sources.iter().find(|s| s.source_id() == sid))
        .cloned();

    let managing = view.state.plugin_market.third_party_manager_open;

    // <div className="space-y-4">
    let mut root = div().w_full().flex().flex_col().gap(px(16.0));

    // Top bar: source selector + Manage sources outline button
    let selector_label = selected_source
        .as_ref()
        .map(PluginSource::selector_label)
        .unwrap_or_else(|| messages.text("settings.plugins.sources.select").to_owned());
    let enabled_cycle = enabled_sources.clone();

    root = root.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(12.0))
            .child(
                NcButton::new("plugins-thirdparty-source-select", ui)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm)
                    .disabled(enabled_sources.is_empty())
                    .label(selector_label)
                    .trailing_icon(IconName::ChevronDown)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if enabled_cycle.is_empty() {
                            return;
                        }
                        let cur = this
                            .state
                            .plugin_market
                            .selected_third_party_source_id
                            .as_deref();
                        let next_idx = match cur.and_then(|c| {
                            enabled_cycle.iter().position(|s| s.source_id() == c)
                        }) {
                            Some(pos) => (pos + 1) % enabled_cycle.len(),
                            None => 0,
                        };
                        let chosen = &enabled_cycle[next_idx];
                        let sid = chosen.source_id();
                        let origin = chosen.origin.clone();
                        this.state.plugin_source_index = next_idx;
                        this.state.plugin_market.selected_third_party_source_id =
                            Some(sid.clone());
                        this.state.plugin_catalog_selected = None;
                        this.ensure_catalog_loaded(&sid, &origin, false, false, cx);
                        cx.notify();
                    })),
            )
            .child(
                NcButton::new("plugins-sources-manage-toggle", ui)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm)
                    .label(messages.text("settings.plugins.sources.manage"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.plugin_market.third_party_manager_open = true;
                        cx.notify();
                    })),
            ),
    );

    // Either empty prompt or direct Marketplace browser (no outer card wrapper)
    if let Some(source) = selected_source.as_ref() {
        root = root.child(render_marketplace_browser(
            view,
            window,
            tokens,
            Some(source),
            cx,
        ));
    } else {
        root = root.child(
            div()
                .w_full()
                .py(px(32.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .text_size(px(14.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.sources.empty"))
                .child(
                    NcButton::new("plugins-sources-empty-add", ui)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Sm)
                        .label(messages.text("settings.plugins.sources.add"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.plugin_market.third_party_manager_open = true;
                            cx.notify();
                        })),
                ),
        );
    }

    // Manage sources modal dialog matching Electron `PluginThirdPartyMarket.tsx` lines 41-57
    if managing {
        let name_input = UiInputRegistry::ensure(
            "settings.plugins.source_name",
            "",
            messages.text("settings.plugins.sources.name"),
            window,
            &mut *cx,
        );
        let registry_input = UiInputRegistry::ensure(
            "settings.plugins.thirdparty_url",
            "",
            "https://plugins.example.com",
            window,
            &mut *cx,
        );
        let raw_addr = UiInputRegistry::value(input_owner, "settings.plugins.thirdparty_url", cx);
        let parsed_domain = canonical_third_party_origin(raw_addr.trim())
            .ok()
            .and_then(|o| o.strip_prefix("https://").map(str::to_owned));

        let mut dialog = NcDialog::new(
            "plugins-thirdparty-manage-dialog",
            messages.text("settings.plugins.sources.manage"),
            ui,
        )
        .shadcn_layout()
        .description(messages.text("settings.plugins.sources.risk"))
        .width(540.)
        .on_close(cx.listener(|this, _, _, cx| {
            this.state.plugin_market.third_party_manager_open = false;
            this.state.plugin_market.third_party_removing_idx = None;
            this.state.plugin_market.third_party_add_error = None;
            cx.notify();
        }));

        if let Some(err) = view.state.plugin_market.third_party_add_error.clone() {
            dialog = dialog.child(div().text_size(px(14.0)).text_color(tokens.destructive).child(err));
        }

        // Configured sources list (`rounded-lg bg-muted/30 p-3 space-y-2`)
        if !view.state.plugin_sources.is_empty() {
            let mut list = div().w_full().flex().flex_col().gap(px(12.0));
            for (idx, source) in view.state.plugin_sources.iter().enumerate() {
                let enabled = source.enabled;
                let origin = source.origin.clone();
                let sid = source.source_id();
                let removing_this = view.state.plugin_market.third_party_removing_idx == Some(idx);

                let mut card = div()
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(8.0))
                    .bg(tokens.muted.alpha(0.30))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.foreground)
                            .child(source.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.muted_foreground)
                            .child(origin),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                NcCheckbox::new(
                                    SharedString::from(format!("plugins-source-enabled-{idx}")),
                                    enabled,
                                    ui,
                                )
                                .label(messages.text("settings.plugins.manager.enabled"))
                                .on_change({
                                    let entity = cx.entity().downgrade();
                                    move |checked, _, cx| {
                                        let _ = entity.update(cx, |this, cx| {
                                            if let Some(src) = this.state.plugin_sources.get_mut(idx)
                                            {
                                                src.enabled = checked;
                                                this.persist_settings(&*cx);
                                            }
                                            cx.notify();
                                        });
                                    }
                                }),
                            )
                            .child(
                                NcButton::new(SharedString::from(format!("plugins-tp-rm-{idx}")), ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::Compact)
                                    .label(messages.text("settings.plugins.sources.remove"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.plugin_market.third_party_removing_idx =
                                            Some(idx);
                                        this.state.plugin_market.third_party_disable_on_remove =
                                            false;
                                        cx.notify();
                                    })),
                            ),
                    );

                if removing_this {
                    let disable_checked = view.state.plugin_market.third_party_disable_on_remove;
                    let sid_remove = sid.clone();
                    card = card.child(
                        div()
                            .w_full()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(tokens.border.alpha(0.50))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(tokens.foreground)
                                    .child(messages.text("settings.plugins.sources.removeNote")),
                            )
                            .child(
                                NcCheckbox::new(
                                    SharedString::from(format!("plugins-tp-disable-{idx}")),
                                    disable_checked,
                                    ui,
                                )
                                .label(messages.text("settings.plugins.sources.disablePlugins"))
                                .on_change({
                                    let entity = cx.entity().downgrade();
                                    move |checked, _, cx| {
                                        let _ = entity.update(cx, |this, cx| {
                                            this.state.plugin_market.third_party_disable_on_remove =
                                                checked;
                                            cx.notify();
                                        });
                                    }
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(8.0))
                                    .child(
                                        NcButton::new(
                                            SharedString::from(format!("plugins-tp-rm-cancel-{idx}")),
                                            ui,
                                        )
                                        .variant(NcButtonVariant::Outline)
                                        .size(NcButtonSize::Compact)
                                        .label(messages.text("common.cancel"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state.plugin_market.third_party_removing_idx =
                                                None;
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        NcButton::new(
                                            SharedString::from(format!(
                                                "plugins-tp-rm-confirm-{idx}"
                                            )),
                                            ui,
                                        )
                                        .variant(NcButtonVariant::Destructive)
                                        .size(NcButtonSize::Compact)
                                        .label(messages.text("settings.plugins.sources.remove"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if idx < this.state.plugin_sources.len() {
                                                let disable = this
                                                    .state
                                                    .plugin_market
                                                    .third_party_disable_on_remove;
                                                this.state.plugin_sources.remove(idx);
                                                this.state
                                                    .plugin_market
                                                    .third_party_catalogs
                                                    .remove(&sid_remove);
                                                if this.state.plugin_source_index
                                                    >= this.state.plugin_sources.len()
                                                {
                                                    this.state.plugin_source_index = 0;
                                                }
                                                if this
                                                    .state
                                                    .plugin_market
                                                    .selected_third_party_source_id
                                                    .as_deref()
                                                    == Some(sid_remove.as_str())
                                                {
                                                    this.state
                                                        .plugin_market
                                                        .selected_third_party_source_id = None;
                                                }
                                                this.state.plugin_market.third_party_removing_idx =
                                                    None;
                                                if disable {
                                                    this.disable_plugins_from_source(
                                                        &sid_remove,
                                                        cx,
                                                    );
                                                }
                                                this.persist_settings(&*cx);
                                            }
                                            cx.notify();
                                        })),
                                    ),
                            ),
                    );
                }
                list = list.child(card);
            }
            dialog = dialog.child(list);
        }

        // Add new source form (`space-y-3`)
        dialog = dialog.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(NcInput::new(&name_input, ui))
                .child(NcInput::new(&registry_input, ui).monospace(true))
                .when_some(parsed_domain, |el, domain| {
                    el.child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.foreground)
                            .child(domain),
                    )
                })
                .child(
                    NcCheckbox::new(
                        "plugins-source-consent",
                        view.state.plugin_source_consent,
                        ui,
                    )
                    .label(messages.text("settings.plugins.sources.accept"))
                    .on_change({
                        let entity = cx.entity().downgrade();
                        move |checked, _, cx| {
                            let _ = entity.update(cx, |this, cx| {
                                this.state.plugin_source_consent = checked;
                                cx.notify();
                            });
                        }
                    }),
                )
                .child(
                    div().child(
                        NcButton::new("plugins-thirdparty-add", ui)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Sm)
                            .disabled(!view.state.plugin_source_consent)
                            .label(messages.text("settings.plugins.sources.add"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if !this.state.plugin_source_consent {
                                    return;
                                }
                                let name = UiInputRegistry::value(
                                    input_owner,
                                    "settings.plugins.source_name",
                                    &*cx,
                                )
                                .trim()
                                .to_string();
                                let raw_url = UiInputRegistry::value(
                                    input_owner,
                                    "settings.plugins.thirdparty_url",
                                    &*cx,
                                )
                                .trim()
                                .to_string();
                                if name.is_empty() {
                                    this.state.plugin_market.third_party_add_error =
                                        Some("Enter a name for this plugin source.".into());
                                    cx.notify();
                                    return;
                                }
                                let origin = match canonical_third_party_origin(&raw_url) {
                                    Ok(o) => o,
                                    Err(err) => {
                                        this.state.plugin_market.third_party_add_error = Some(err);
                                        cx.notify();
                                        return;
                                    }
                                };
                                if this
                                    .state
                                    .plugin_sources
                                    .iter()
                                    .any(|source| source.origin.eq_ignore_ascii_case(&origin))
                                {
                                    this.state.plugin_market.third_party_add_error =
                                        Some("This source origin is already configured.".into());
                                    cx.notify();
                                    return;
                                }
                                let source = PluginSource {
                                    name,
                                    origin: origin.clone(),
                                    enabled: true,
                                };
                                let sid = source.source_id();
                                this.state.plugin_sources.push(source);
                                this.state.plugin_source_consent = false;
                                this.state.plugin_market.third_party_add_error = None;
                                this.state.plugin_market.selected_third_party_source_id =
                                    Some(sid.clone());
                                this.state.plugin_market.third_party_manager_open = false;
                                UiInputRegistry::set_value(
                                    "settings.plugins.source_name",
                                    "",
                                    window,
                                    &mut *cx,
                                );
                                UiInputRegistry::set_value(
                                    "settings.plugins.thirdparty_url",
                                    "",
                                    window,
                                    &mut *cx,
                                );
                                this.persist_settings(&*cx);
                                this.ensure_catalog_loaded(&sid, &origin, false, true, cx);
                                cx.notify();
                            })),
                    ),
                ),
        );

        root = root.child(dialog);
    }

    root.into_any_element()
}
