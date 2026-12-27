//! Marketplace plugin detail view matching Electron `PluginMarketplace.tsx` 1:1:
//! - Centered `max-w-[920px]` article (`space-y-6`)
//! - `<- All plugins` ghost button (`plugins-market-back`)
//! - 48px `PluginBrandIcon` + `text-xl font-semibold` heading + `PluginAuthorRow` + `version · license`
//! - Installed status line (`Installed · {version} · {Enabled/Disabled}`)
//! - Description (`text-sm leading-6 text-muted-foreground`) + `repository @ commit` link
//! - Install / emerald Update button + Enabled/Enable button with Check icon
//! - Seamless `README` section (`border-t border-border/60 pt-4`)
//! - `Compatibility and permissions` section (`border-t border-border/60 pt-4`)
//! - Third-party risk confirmation dialog (`PluginPackageDetails` + Confirm install/update)

use netcatty_domain::plugin_market::{
    CatalogEntry, CatalogInstallAction, InstalledPluginSource, PluginSource, resolve_catalog_action,
};

use super::super::*;
use super::catalog_icon::render_catalog_icon;
use super::package_details::render_manifest_and_permissions;
use super::readme::render_readme_content;
use super::shared::render_plugin_author_row;
use crate::chrome::settings::plugin_market_actions::{PendingThirdPartyInstall, ReadmeFetchState};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_detail_view(
    view: &SettingsWindowView,
    entry: &CatalogEntry,
    source_id: &str,
    origin: &str,
    third_party: Option<&PluginSource>,
    offline_error: Option<&str>,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: &crate::chrome::i18n::Messages,
    dark: usize,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let locale = messages.locale();
    let is_official = third_party.is_none();
    let installed_item = view.state.plugins.iter().find(|p| p.id == entry.id);
    let installed_source = installed_item.map(|plugin| &plugin.source);
    let action = resolve_catalog_action(
        entry,
        source_id,
        installed_item.map(|p| p.version.as_str()),
        installed_source,
    );
    let busy = view.state.plugin_market.installing_plugin_id.is_some();
    let this_busy =
        view.state.plugin_market.installing_plugin_id.as_deref() == Some(entry.id.as_str());
    let is_update = matches!(action, CatalogInstallAction::Update { .. });
    let is_same_version = matches!(action, CatalogInstallAction::InstalledCurrent);
    let conflict_origin = match &action {
        CatalogInstallAction::SourceConflict {
            existing_source_label,
        } => Some(existing_source_label.clone()),
        _ => None,
    };

    let readme_key = crate::chrome::settings::plugin_market_actions::readme_key(source_id, entry);
    let readme_state = view.state.plugin_market.readme_cache.get(&readme_key);
    let inspected = entry.inspect_manifest();
    let official_badge = is_official && entry.officially_maintained(source_id, origin);
    let commit_short = &entry.commit[..entry.commit.len().min(12)];

    // <article className="plugin-marketplace-detail mx-auto w-full max-w-[920px] min-w-0 space-y-6">
    let mut root = div()
        .w_full()
        .max_w(px(920.0))
        .mx_auto()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(24.0));

    // Back button (`All plugins`) — flush-left matching Electron `PluginMarketplace.tsx:98`
    root = root.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_start()
            .child(
                NcButton::new("plugins-market-back", ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Compact)
                    .icon(IconName::ArrowLeft)
                    .label(messages.text("settings.plugins.market.back"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.plugin_catalog_selected = None;
                        this.state.plugin_catalog_scroll = this.state.plugin_catalog_saved_scroll;
                        this.state.plugin_market.confirm_third_party_install = None;
                        cx.notify();
                    })),
            ),
    );

    // Header block (`space-y-2`)
    root = root.child(
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(render_catalog_icon(
                        view, entry, source_id, origin, dark, 48.0, tokens,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(20.0))
                            .line_height(px(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.foreground)
                            .child(entry.name.clone()),
                    ),
            )
            .child(render_plugin_author_row(
                &entry.author,
                official_badge,
                None,
                tokens,
            ))
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .text_color(tokens.muted_foreground)
                    .child(format!("{} · {}", entry.version, entry.license)),
            )
            .when_some(installed_item.filter(|_| conflict_origin.is_none()), |el, inst| {
                let state_word = messages.text(if inst.enabled {
                    "settings.plugins.manager.enabled"
                } else {
                    "settings.plugins.manager.disabled"
                });
                el.child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(tokens.muted_foreground)
                        .child(format!(
                            "{} · {} · {state_word}",
                            messages.text("settings.plugins.market.installed"),
                            inst.version,
                        )),
                )
            }),
    );

    // Description (`text-sm leading-6 text-muted-foreground`)
    root = root.child(
        div()
            .text_size(px(14.0))
            .line_height(px(24.0))
            .text_color(tokens.muted_foreground)
            .child(entry.description.clone()),
    );

    // Repository link (`text-xs text-primary underline underline-offset-4`)
    if !entry.repository.is_empty() {
        let repo_label = if commit_short.is_empty() {
            entry.repository.clone()
        } else {
            format!("{} @ {commit_short}", entry.repository)
        };
        let repo_url = entry.tree_url();
        root = root.child(
            div()
                .id("plugins-market-repo-link")
                .cursor_pointer()
                .text_size(px(12.0))
                .text_color(tokens.primary)
                .underline()
                .child(repo_label)
                .on_click(move |_, _, cx| {
                    cx.open_url(&repo_url);
                }),
        );
    }

    // Cross-source conflict notice (`text-xs text-muted-foreground`)
    if let Some(existing) = &conflict_origin {
        root = root.child(
            div()
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(tokens.muted_foreground)
                .child(format!(
                    "{} {existing}",
                    messages.text("settings.plugins.sources.conflict")
                )),
        );
    }

    // Action block (`space-y-2`)
    if entry.artifact.is_some() {
        let mut action_section = div().flex().flex_col().gap(px(8.0));
        if is_update {
            action_section = action_section.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("settings.plugins.market.installNote")),
            );
        }
        if !is_same_version && offline_error.is_some() {
            action_section = action_section.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("settings.plugins.market.offlineShort")),
            );
        }

        let mut btn_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0));

        if !is_same_version {
            let entry_for_click = entry.clone();
            let tp_info = third_party.cloned();
            let was_enabled = installed_item.is_some_and(|p| p.enabled);
            let disabled = busy || offline_error.is_some() || conflict_origin.is_some();
            let label = messages.text(if is_update {
                if this_busy {
                    "settings.plugins.market.updating"
                } else {
                    "settings.plugins.market.update"
                }
            } else if this_busy {
                "settings.plugins.market.installing"
            } else {
                "settings.plugins.market.install"
            });

            if is_update {
                btn_row = btn_row.child(
                    div()
                        .debug_selector(|| "plugins-market-install".to_owned())
                        .id("plugins-market-install")
                        .cursor(if disabled {
                            CursorStyle::Arrow
                        } else {
                            CursorStyle::PointingHand
                        })
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(RADIUS_MD))
                        .bg(if disabled {
                            Hsla::from(rgb(0x059669)).opacity(0.45)
                        } else {
                            Hsla::from(rgb(0x059669))
                        })
                        .hover(move |s| if disabled { s } else { s.bg(rgb(0x10b981)) })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xffffff))
                        .child(
                            Icon::new(if this_busy {
                                IconName::LoaderCircle
                            } else {
                                IconName::ArrowUp
                            })
                            .size(px(14.0))
                            .text_color(rgb(0xffffff)),
                        )
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if disabled {
                                return;
                            }
                            if let Some(tp) = &tp_info {
                                this.state.plugin_market.confirm_third_party_install =
                                    Some(PendingThirdPartyInstall {
                                        entry: Box::new(entry_for_click.clone()),
                                        source_id: tp.source_id(),
                                        source_name: tp.name.clone(),
                                        source_origin: tp.origin.clone(),
                                        is_update: true,
                                    });
                                cx.notify();
                            } else {
                                this.install_catalog_entry(
                                    entry_for_click.clone(),
                                    InstalledPluginSource::official(),
                                    was_enabled,
                                    cx,
                                );
                            }
                        })),
                );
            } else {
                btn_row = btn_row.child(
                    NcButton::new("plugins-market-install", ui)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Sm)
                        .disabled(disabled)
                        .loading(this_busy)
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(tp) = &tp_info {
                                this.state.plugin_market.confirm_third_party_install =
                                    Some(PendingThirdPartyInstall {
                                        entry: Box::new(entry_for_click.clone()),
                                        source_id: tp.source_id(),
                                        source_name: tp.name.clone(),
                                        source_origin: tp.origin.clone(),
                                        is_update: false,
                                    });
                                cx.notify();
                            } else {
                                this.install_catalog_entry(
                                    entry_for_click.clone(),
                                    InstalledPluginSource::official(),
                                    false,
                                    cx,
                                );
                            }
                        })),
                );
            }
        }

        if let Some(inst) = installed_item.filter(|_| conflict_origin.is_none()) {
            let tid = inst.id.clone();
            let next_enabled = !inst.enabled;
            let toggle_label = messages.text(if inst.enabled {
                "settings.plugins.manager.enabled"
            } else {
                "settings.plugins.manager.enable"
            });
            if inst.enabled {
                btn_row = btn_row.child(
                    div()
                        .debug_selector(|| "plugins-market-toggle-enabled".to_owned())
                        .id("plugins-market-toggle-enabled")
                        .cursor(if busy {
                            CursorStyle::Arrow
                        } else {
                            CursorStyle::PointingHand
                        })
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(RADIUS_MD))
                        .bg(tokens.primary.alpha(0.15))
                        .hover(|s| s.bg(tokens.primary.alpha(0.20)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.primary)
                        .child(Icon::new(IconName::Check).size(px(14.0)).text_color(tokens.primary))
                        .child(toggle_label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !busy {
                                this.change_installed_plugin(tid.clone(), Some(next_enabled), cx);
                            }
                        })),
                );
            } else {
                btn_row = btn_row.child(
                    NcButton::new("plugins-market-toggle-enabled", ui)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Sm)
                        .disabled(busy)
                        .label(toggle_label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change_installed_plugin(tid.clone(), Some(next_enabled), cx);
                        })),
                );
            }
        }

        action_section = action_section.child(btn_row);
        root = root.child(action_section);
    } else {
        let note_key = if is_official {
            "settings.plugins.market.sourceOnly"
        } else {
            "settings.plugins.sources.sourceOnly"
        };
        root = root.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .text_size(px(12.0))
                .text_color(tokens.muted_foreground)
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("settings.plugins.market.sourceBadge")),
                )
                .child(messages.text(note_key)),
        );
    }

    // README section (`border-t border-border/60 pt-4`)
    let entry_retry = entry.clone();
    let sid_retry = source_id.to_owned();
    let origin_retry = origin.to_owned();
    root = root.child(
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
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.foreground)
                            .child("README"),
                    )
                    .child(
                        Icon::new(IconName::Info)
                            .size(px(14.0))
                            .text_color(tokens.muted_foreground),
                    ),
            )
            .child(match readme_state {
                Some(ReadmeFetchState::Loaded(md)) if !md.trim().is_empty() => {
                    render_readme_content(md, tokens, entry, source_id, origin, dark)
                }
                Some(ReadmeFetchState::Loaded(_)) => div()
                    .text_size(px(12.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("settings.plugins.market.emptyReadme"))
                    .into_any_element(),
                Some(ReadmeFetchState::Error(err)) => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.destructive)
                            .child(err.clone()),
                    )
                    .child(
                        div().child(
                            NcButton::new("plugins-readme-retry", ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Compact)
                                .label(messages.text("settings.plugins.market.retry"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.fetch_readme_for_entry(
                                        entry_retry.clone(),
                                        sid_retry.clone(),
                                        origin_retry.clone(),
                                        is_official,
                                        true,
                                        cx,
                                    );
                                })),
                        ),
                    )
                    .into_any_element(),
                _ => div()
                    .text_size(px(12.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("settings.plugins.loading"))
                    .into_any_element(),
            }),
    );

    // Compatibility and permissions section (`border-t border-border/60 pt-4`)
    root = root.child(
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
                &inspected,
                entry.artifact.as_ref().map(|a| a.sha256.as_str()),
                locale,
                tokens,
            )),
    );

    // Third-party confirmation dialog if active
    if let Some(pending) = view.state.plugin_market.confirm_third_party_install.clone() {
        if pending.source_id == source_id && pending.entry.as_ref() == entry {
            let entry_confirm = entry.clone();
            let tp_source = PluginSource {
                name: pending.source_name.clone(),
                origin: pending.source_origin.clone(),
                enabled: true,
            };
            let was_enabled = installed_item.is_some_and(|p| p.enabled);
            root = root.child(
                NcDialog::new(
                    "plugins-thirdparty-confirm",
                    messages.text("settings.plugins.sources.installConfirm"),
                    ui,
                )
                .shadcn_layout()
                .description(messages.text("settings.plugins.sources.risk"))
                .width(560.)
                .on_close(cx.listener(|this, _, _, cx| {
                    this.state.plugin_market.confirm_third_party_install = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .child(pending.source_origin.clone()),
                )
                .child(render_manifest_and_permissions(
                    &inspected,
                    entry.artifact.as_ref().map(|a| a.sha256.as_str()),
                    locale,
                    tokens,
                ))
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            NcButton::new("plugins-tp-confirm-cancel", ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Sm)
                                .label(messages.text("common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.plugin_market.confirm_third_party_install = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            NcButton::new("plugins-tp-confirm-install", ui)
                                .size(NcButtonSize::Sm)
                                .disabled(busy)
                                .label(messages.text(if pending.is_update {
                                    "settings.plugins.market.update"
                                } else {
                                    "settings.plugins.market.install"
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.install_catalog_entry(
                                        entry_confirm.clone(),
                                        InstalledPluginSource::third_party(&tp_source),
                                        was_enabled,
                                        cx,
                                    );
                                })),
                        ),
                ),
            );
        }
    }

    root.into_any_element()
}
