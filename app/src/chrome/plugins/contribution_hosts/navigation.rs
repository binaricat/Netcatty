use super::*;

#[derive(Debug, Clone)]
pub struct ActivePluginContributionView {
    pub plugin_id: String,
    pub plugin_display_name: String,
    pub plugin_version: String,
    pub view_id: String,
    pub title: String,
    pub icon: Option<String>,
}

/// Clamp `PluginVaultAISidebar` width within `320..=680px` (`PluginVaultAISidebar.tsx`).
pub fn clamp_plugin_ai_sidebar_width(width: f32) -> f32 {
    if !width.is_finite() {
        return PLUGIN_AI_SIDEBAR_DEFAULT_WIDTH;
    }
    width.clamp(PLUGIN_AI_SIDEBAR_MIN_WIDTH, PLUGIN_AI_SIDEBAR_MAX_WIDTH)
}

pub fn render_plugin_vault_ai_sidebar(
    owner: WindowId,
    tokens: &UiTokens,
    body: AnyElement,
    cx: &App,
) -> impl IntoElement {
    use crate::ui_bridge::{resize_drag_handle, ResizeLayoutGlobal, ResizeTarget};
    let width =
        clamp_plugin_ai_sidebar_width(ResizeLayoutGlobal::snapshot(owner, cx).dims.plugin_ai_width);
    div()
        .id("plugin-vault-ai-sidebar")
        .relative()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .border_l_1()
        .border_color(tokens.border.alpha(0.35))
        .bg(tokens.background)
        .flex()
        .flex_col()
        .child(body)
        .child(
            resize_drag_handle("plugin-ai-resize", ResizeTarget::PluginAi, width, 0.)
                .absolute()
                .left_0()
                .top_0()
                .w(px(6.))
                .h_full()
                .hover(|s| s.bg(tokens.primary.alpha(0.25))),
        )
}

/// Terminal side-panel plugin tool launcher strip (`PluginTerminalSidebar.tsx`).
pub fn render_plugin_terminal_sidebar_launcher(
    views: &[ActivePluginContributionView],
    active_view_id: Option<&str>,
    badges: &std::collections::HashMap<String, PluginViewBadgeDisplay>,
    tokens: &UiTokens,
    on_select: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .children(views.iter().map(|v| {
            let active = active_view_id == Some(v.view_id.as_str());
            let badge = badges.get(&v.view_id);
            let title = format!("{} — {}", v.title, v.plugin_display_name);
            let label = badge
                .and_then(crate::chrome::plugins::format_plugin_view_badge_aria_text)
                .map(|detail| format!("{title} ({detail})"))
                .unwrap_or_else(|| title.clone());
            let tooltip = if let Some(tip) = badge.and_then(|b| b.tooltip.as_deref()) {
                format!("{title} · {tip}")
            } else if let Some(count) =
                badge.and_then(crate::chrome::plugins::format_plugin_view_badge_label)
            {
                format!("{title} ({count})")
            } else {
                title
            };
            let vid = v.view_id.clone();
            let cb = Rc::clone(&on_select);
            div()
                .id(SharedString::from(format!("plugin-term-sb-{}", v.view_id)))
                .debug_selector(|| format!("plugin-term-sb-{}", v.view_id))
                .role(gpui_kit::Role::Button)
                .aria_label(label)
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(tooltip, *tokens))
                .relative()
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(RADIUS_SM))
                .cursor_pointer()
                .when(active, |el| el.bg(tokens.primary.alpha(0.16)))
                .flex()
                .items_center()
                .justify_center()
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    cb(vid.clone(), w, cx)
                })
                .child(render_plugin_contribution_icon(
                    v.icon.as_deref(),
                    14.0,
                    if active {
                        tokens.primary
                    } else {
                        tokens.muted_foreground
                    },
                ))
                .when_some(
                    badge.and_then(|b| {
                        render_plugin_view_badge(b, PluginViewBadgeVariant::CompactOverlay, tokens)
                    }),
                    |el, b| el.child(b),
                )
        }))
}
