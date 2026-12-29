//! Host-only `PluginPermissionPanel` matching Electron `PluginPermissionPanel.tsx` 1:1:
//! - Header row (`Permissions` + `Refresh` ghost sm)
//! - Explanatory note
//! - Per-permission `SettingRow` with localized description + `Allow` / `Ask` / `Deny` control (`w-28`)
//! - Remembered grants (`rounded-md bg-muted/40 p-3 text-xs`) or localized empty text
//! - Expandable persisted 100-entry security audit log (`Recent security events (up to 100)`)
//! - Revoke note + action footer with amber `Disable and revoke all grants` button and optional trailing actions (e.g. `Uninstall`).

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::plugin_market::describe_plugin_permission_localized;
use netcatty_ui::prelude::*;

use super::super::super::{SettingsWindowView, plugin_market_actions::format_unix_millis};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::to_ui_tokens;

pub(crate) fn render_plugin_permission_panel(
    view: &SettingsWindowView,
    plugin_id: &str,
    tokens: &NetcattyTokens,
    actions: Option<AnyElement>,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let ui = to_ui_tokens(tokens);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let locale = messages.locale();
    let version = view
        .state
        .plugins
        .iter()
        .find(|plugin| plugin.id == plugin_id)
        .map(|plugin| plugin.version.clone())
        .unwrap_or_default();

    let snapshot = view.sidepanel_controller.as_ref().and_then(|controller| {
        controller
            .plugin_host_service()
            .permission_snapshot(plugin_id, &version)
            .ok()
    });

    let plugin_id_owned = plugin_id.to_owned();
    let audit_expanded = view
        .state
        .plugin_market
        .expanded_audit_plugins
        .contains(plugin_id);

    // <section className="space-y-3 border-t border-border/60 pt-4 text-sm">
    let mut panel = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .pt(px(16.0))
        .border_t_1()
        .border_color(tokens.border.alpha(0.60));

    // Header row: Permissions + Refresh ghost button
    panel = panel.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.foreground)
                    .child(messages.text("settings.plugins.permissions.title")),
            )
            .child(
                NcButton::new(
                    SharedString::from(format!("plugin-perm-refresh-{plugin_id_owned}")),
                    &ui,
                )
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Compact)
                .label(messages.text("settings.plugins.permissions.refresh"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.refresh_installed_plugins(cx);
                })),
            ),
    );

    // Explanatory note
    panel = panel.child(
        div()
            .text_size(px(12.0))
            .line_height(px(16.0))
            .text_color(tokens.muted_foreground)
            .child(messages.text("settings.plugins.permissions.note")),
    );

    if let Some(snapshot) = snapshot {
        let revision = snapshot.policy_revision.clone();
        let audit_count = snapshot.audit.len();

        // Policy rows (`SettingRow` py-3 gap-4 with w-28 mode selector)
        if !snapshot.policies.is_empty() {
            panel = panel.children(snapshot.policies.iter().map(|policy| {
                let permission = policy.permission.clone();
                let id = plugin_id_owned.clone();
                let rev = revision.clone();
                let desc = describe_plugin_permission_localized(&permission, locale);
                let next = match policy.mode.as_str() {
                    "allow" => "ask",
                    "ask" => "deny",
                    _ => "allow",
                };
                let mode_label = match policy.mode.as_str() {
                    "allow" => messages.text("settings.plugins.permissions.allow"),
                    "deny" => messages.text("settings.plugins.permissions.deny"),
                    _ => messages.text("settings.plugins.permissions.ask"),
                };
                let description_line = if policy.resources.is_empty() {
                    desc.description.to_owned()
                } else {
                    format!("{} · {}", desc.description, policy.resources.join(", "))
                };

                div()
                    .w_full()
                    .py(px(10.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.foreground)
                                    .child(desc.label),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(tokens.muted_foreground)
                                    .child(description_line),
                            ),
                    )
                    .child(
                        div().w(px(112.0)).flex_shrink_0().child(
                            NcButton::new(
                                SharedString::from(format!("plugin-perm-{id}-{permission}")),
                                &ui,
                            )
                            .full_width()
                            .size(NcButtonSize::Compact)
                            .variant(NcButtonVariant::Outline)
                            .label(mode_label)
                            .trailing_icon(IconName::ChevronDown)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.sidepanel_controller.as_ref().is_some_and(|c| {
                                    c.plugin_host_service()
                                        .set_permission_mode(&id, &permission, next, &rev)
                                        .is_ok()
                                }) {
                                    crate::runtime::plugin_host_views::invalidate_plugin(&id, cx);
                                    let key = format!("{id}:{permission}");
                                    this.state
                                        .plugin_permission_modes
                                        .insert(key.clone(), next.to_owned());
                                    this.persist_plugin_permission_mode(&key, next);
                                } else {
                                    this.state.plugin_import_status = Some(
                                        "Plugin permissions changed; refresh before editing".into(),
                                    );
                                }
                                cx.notify();
                            })),
                        ),
                    )
            }));
        }

        // Remembered grants (`rounded-md bg-muted/40 p-3 text-xs`)
        panel = panel.child(if snapshot.grants.is_empty() {
            div()
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.permissions.empty"))
                .into_any_element()
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(snapshot.grants.iter().map(|grant| {
                    let desc = describe_plugin_permission_localized(&grant.permission, locale);
                    let activation_label = messages.text(if grant.matches_current_activation {
                        "settings.plugins.permissions.current"
                    } else {
                        "settings.plugins.permissions.inactive"
                    });
                    let scope_label = match grant.scope.as_str() {
                        "always" => messages.text("settings.plugins.permissions.always"),
                        "application" => messages.text("settings.plugins.permissions.application"),
                        "session" => messages.text("settings.plugins.permissions.session"),
                        other => other,
                    };
                    div()
                        .w_full()
                        .p(px(12.0))
                        .rounded(px(6.0))
                        .bg(tokens.muted.alpha(0.40))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.foreground)
                                .child(desc.label),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT_FAMILY)
                                .text_color(tokens.foreground)
                                .child(grant.resource.clone()),
                        )
                        .child(div().text_color(tokens.muted_foreground).child(activation_label))
                        .child(div().text_color(tokens.muted_foreground).child(format!(
                            "{scope_label}{}",
                            grant
                                .session_id
                                .as_deref()
                                .map(|s| format!(" · {s}"))
                                .unwrap_or_default()
                        )))
                        .child(
                            div()
                                .text_color(tokens.muted_foreground)
                                .child(format_unix_millis(grant.granted_at)),
                        )
                }))
                .into_any_element()
        });

        // Collapsible 100-entry persisted audit log (`<details className="text-xs">`)
        let toggle_audit_id = plugin_id_owned.clone();
        panel = panel.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .debug_selector({
                            let sel = format!("plugin-perm-audit-toggle-{plugin_id_owned}");
                            move || sel.clone()
                        })
                        .id(SharedString::from(format!(
                            "plugin-perm-audit-toggle-{plugin_id_owned}"
                        )))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(tokens.foreground)
                        .hover(|s| s.text_color(tokens.primary))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let set = &mut this.state.plugin_market.expanded_audit_plugins;
                            if !set.remove(&toggle_audit_id) {
                                set.insert(toggle_audit_id.clone());
                            }
                            cx.notify();
                        }))
                        .child(
                            Icon::new(if audit_expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(12.0)),
                        )
                        .child(format!(
                            "{} ({audit_count})",
                            messages.text("settings.plugins.permissions.audit")
                        )),
                )
                .when(audit_expanded, |el| {
                    el.child(if snapshot.audit.is_empty() {
                        div()
                            .pl(px(18.0))
                            .text_size(px(12.0))
                            .text_color(tokens.muted_foreground)
                            .child("No security audit events recorded yet.")
                            .into_any_element()
                    } else {
                        div()
                            .id(SharedString::from(format!(
                                "plugin-perm-audit-scroll-{plugin_id_owned}"
                            )))
                            .pl(px(12.0))
                            .py(px(8.0))
                            .pr(px(10.0))
                            .max_h(px(220.0))
                            .overflow_y_scroll()
                            .rounded(px(6.0))
                            .bg(tokens.muted.alpha(0.30))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .children(snapshot.audit.iter().rev().take(100).map(|entry| {
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(tokens.foreground.alpha(0.88))
                                    .child(format!(
                                        "{} · {}{}{}{}{}",
                                        format_unix_millis(entry.created_at),
                                        entry.event,
                                        entry
                                            .permission
                                            .as_deref()
                                            .map(|v| format!(" · {v}"))
                                            .unwrap_or_default(),
                                        entry
                                            .scope
                                            .as_deref()
                                            .map(|v| format!(" · {v}"))
                                            .unwrap_or_default(),
                                        entry
                                            .mode
                                            .as_deref()
                                            .map(|v| format!(" · {v}"))
                                            .unwrap_or_default(),
                                        entry
                                            .action
                                            .as_deref()
                                            .map(|v| format!(" · {v}"))
                                            .unwrap_or_default(),
                                    ))
                            }))
                            .into_any_element()
                    })
                }),
        );

        // Revoke note
        panel = panel.child(
            div()
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.plugins.permissions.revokeNote")),
        );

        // Bottom actions row: amber Revoke all + optional trailing actions (e.g. Uninstall)
        let revoke_id = plugin_id_owned.clone();
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .debug_selector({
                            let sel = format!("plugin-perm-revoke-{revoke_id}");
                            move || sel.clone()
                        })
                        .id(SharedString::from(format!("plugin-perm-revoke-{revoke_id}")))
                        .cursor_pointer()
                        .flex_shrink_0()
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(RADIUS_MD))
                        .bg(rgb(0xf59e0b))
                        .hover(|s| s.bg(rgb(0xfbbf24)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0x451a03))
                        .child(messages.text("settings.plugins.permissions.revoke"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(c) = &this.sidepanel_controller {
                                match c.plugin_host_service().revoke_grants(&revoke_id) {
                                    Ok(()) => {
                                        crate::runtime::plugin_host_views::invalidate_plugin(
                                            &revoke_id, cx,
                                        );
                                        if let Some(plugin) = this
                                            .state
                                            .plugins
                                            .iter_mut()
                                            .find(|plugin| plugin.id == revoke_id)
                                        {
                                            plugin.enabled = false;
                                        }
                                        // Persist disabled state so re-opening a view/command
                                        // does not re-activate the plugin after revocation.
                                        this.change_installed_plugin(
                                            revoke_id.clone(),
                                            Some(false),
                                            cx,
                                        );
                                        this.state.plugin_import_status = Some(format!(
                                            "Disabled and revoked all grants for {revoke_id}."
                                        ));
                                    }
                                    Err(err) => {
                                        this.state.plugin_import_status =
                                            Some(format!("Failed to revoke grants: {err}"));
                                    }
                                }
                            }
                            cx.notify();
                        })),
                )
                .when_some(actions, |el, extra| el.child(extra)),
        );
    } else if let Some(extra) = actions {
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(extra),
        );
    }

    panel.into_any_element()
}
