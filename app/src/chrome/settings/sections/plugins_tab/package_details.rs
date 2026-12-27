//! Shared Manifest & Permissions detail block matching Electron `PluginPackageDetails`
//! (`components/settings/tabs/PluginPackageManager.tsx:17-56`), used by:
//! - Installed plugin detail view
//! - Official & Third-party Marketplace detail view
//! - Third-party installation confirmation dialog
//! - GitHub two-step download-and-review dialog

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::plugin_market::{ManifestInspection, describe_plugin_permission_localized};

use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};

/// 1:1 `PluginPackageDetails` (`space-y-4 border-t border-border/60 pt-4 text-sm`).
pub(crate) fn render_manifest_and_permissions(
    inspection: &ManifestInspection,
    archive_sha256: Option<&str>,
    locale: &str,
    tokens: &NetcattyTokens,
) -> AnyElement {
    let messages = netcatty_ui::i18n::Messages::for_locale(locale);
    let mut root = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .pt(px(16.0))
        .border_t_1()
        .border_color(tokens.border.alpha(0.60));

    // <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-xs">
    let engines_netcatty = if inspection.engines_netcatty.is_empty() {
        "*".to_owned()
    } else {
        inspection.engines_netcatty.clone()
    };
    let engines_api = if inspection.engines_api.is_empty() {
        "*".to_owned()
    } else {
        inspection.engines_api.clone()
    };
    let sha_display = archive_sha256
        .filter(|s| !s.is_empty())
        .unwrap_or("-")
        .to_owned();

    let dl_rows: Vec<(&str, String, bool)> = vec![
        ("ID", inspection.id.clone(), true),
        ("Netcatty", engines_netcatty, false),
        ("API", engines_api, false),
        ("SHA-256", sha_display, true),
    ];

    root = root.child(
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(dl_rows.into_iter().map(|(label, val, mono)| {
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(16.0))
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .child(
                        div()
                            .w(px(72.0))
                            .flex_shrink_0()
                            .text_color(tokens.muted_foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(tokens.foreground)
                            .when(mono, |el| el.font_family(MONO_FONT_FAMILY))
                            .child(val),
                    )
            })),
    );

    // Runtime policy description
    let runtime_lower = inspection.runtime.to_ascii_lowercase();
    let is_data_only = runtime_lower.contains("theme") || runtime_lower.contains("data");
    let is_advanced = runtime_lower.contains("node") || runtime_lower.contains("utility");
    let runtime_text = if is_data_only {
        messages.text("settings.plugins.manager.dataTheme")
    } else if is_advanced {
        messages.text("settings.plugins.manager.advanced")
    } else {
        messages.text("settings.plugins.manager.browser")
    };
    root = root.child(
        div()
            .text_size(px(14.0))
            .line_height(px(20.0))
            .text_color(if is_advanced {
                tokens.destructive
            } else {
                tokens.muted_foreground
            })
            .child(runtime_text),
    );

    // Declared permissions block (`space-y-2`)
    let mut perms_col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.foreground)
                .child(messages.text("settings.plugins.manager.permissions")),
        )
        .child(
            div()
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.manager.permissionNote")),
        );

    if inspection.permissions.is_empty() {
        perms_col = perms_col.child(
            div()
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.manager.noPermissions")),
        );
    } else {
        perms_col = perms_col.children(inspection.permissions.iter().map(|perm| {
            let desc = describe_plugin_permission_localized(&perm.permission, locale);
            let req_label = messages.text(if perm.required {
                "settings.plugins.manager.required"
            } else {
                "settings.plugins.manager.optional"
            });

            // <div className="rounded-md bg-muted/40 p-3">
            div()
                .w_full()
                .p(px(12.0))
                .rounded(px(6.0))
                .bg(tokens.muted.alpha(0.40))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.foreground)
                                .child(desc.label),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(req_label),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(tokens.muted_foreground)
                        .child(desc.description),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_family(MONO_FONT_FAMILY)
                        .text_color(tokens.muted_foreground)
                        .child(perm.permission.clone()),
                )
                .when(desc.sensitive, |el| {
                    el.child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.destructive)
                            .child(messages.text("settings.plugins.manager.sensitive")),
                    )
                })
                .child(if perm.resources.is_empty() {
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.foreground)
                        .child(messages.text("settings.plugins.manager.unbounded"))
                } else {
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.foreground)
                        .child(perm.resources.join("\n"))
                })
                .when_some(perm.reason.clone(), |el, reason| {
                    el.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.muted_foreground)
                            .child(reason),
                    )
                })
        }));
    }

    root = root.child(perms_col);

    // Local KV / sync footer note
    root = root.child(
        div()
            .text_size(px(12.0))
            .line_height(px(16.0))
            .text_color(tokens.muted_foreground)
            .child(messages.text("settings.plugins.manager.data")),
    );

    root.into_any_element()
}
