//! Host-rendered Plugin UI surfaces (`components/plugins/**`,
//! `docs/plugin-platform/host-rendered-ui.md`).
//!
//! Architecture contract:
//! - Plugin code executes strictly inside an isolated runtime and NEVER executes in
//!   the host UI process.
//! - All remote-DOM trees, CSS stylesheets, `asset:` images, and events pass strict
//!   host validation and quota enforcement before rendering.
//! - Trusted security dialogs (`PluginPermissionHost`, `PluginAuthenticationHost`,
//!   `PluginHostActionHost`, `PluginHostInteractionHost`, `PluginAIContextHost`,
//!   `PluginAgentHost`) always stack above plugin custom views and popovers
//!   (`Z_PLUGIN_VIEW < Z_PLUGIN_POPOVER < Z_HOST_SECURITY_DIALOG`).

pub(crate) mod assistant;
pub mod contribution_hosts;
pub mod remote_surface;
pub mod semantic_renderer;
pub mod shortcuts;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;
use netcatty_ui::prelude::{RADIUS_FULL, UiTokens, Z_DIALOG, Z_POPOVER};

use crate::chrome::protocol_visuals::{AMBER_500, ROSE_500, SKY_500};

// ============================================================================
// Host-Rendered UI Policy Limits (`docs/plugin-platform/host-rendered-ui.md`)
// ============================================================================

/// Maximum total nodes allowed in a single validated plugin remote-DOM tree.
pub const PLUGIN_UI_MAX_NODES: usize = 4_096;
/// Maximum nesting depth of a plugin remote-DOM tree.
pub const PLUGIN_UI_MAX_DEPTH: usize = 32;
/// Maximum text + attributes payload size per tree or mutation batch (1 MiB).
pub const PLUGIN_UI_MAX_PAYLOAD_BYTES: usize = 1024 * 1024;
/// Maximum mutations per single batch.
pub const PLUGIN_UI_MAX_MUTATIONS_PER_BATCH: usize = 4_096;
/// Maximum sanitized CSS stylesheet size per surface (128 KiB).
pub const PLUGIN_UI_MAX_CSS_BYTES: usize = 128 * 1024;
/// Maximum remote-DOM tree updates accepted per second per instance.
pub const PLUGIN_UI_MAX_UPDATES_PER_SEC: usize = 120;
/// Maximum retained host-drawn view instances per window.
pub const PLUGIN_UI_MAX_RETAINED_INSTANCES: usize = 16;
/// Idle eviction TTL for hidden retained plugin view instances (5 minutes).
pub const PLUGIN_UI_IDLE_TTL_SECS: u64 = 300;
/// Maximum serialized UTF-8 size of `context.views.open({ params })` (16 KiB).
pub const PLUGIN_UI_MAX_ACTIVATE_PARAMS_BYTES: usize = 16 * 1024;
/// `asset:` image decoder source limit (512 KiB).
pub const PLUGIN_ASSET_MAX_SOURCE_BYTES: usize = 512 * 1024;
/// `asset:` image decoder max output edge (2048 px).
pub const PLUGIN_ASSET_MAX_EDGE_PX: u32 = 2_048;
/// `asset:` image decoder max single output size (4 MiB).
pub const PLUGIN_ASSET_MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// `asset:` max distinct resource paths cached per view instance.
pub const PLUGIN_ASSET_MAX_PATHS_PER_INSTANCE: usize = 256;
/// `asset:` max cumulative decoded bytes per view instance (24 MiB).
pub const PLUGIN_ASSET_MAX_TOTAL_BYTES_PER_INSTANCE: usize = 24 * 1024 * 1024;
/// Official layering hierarchy (`PluginProviderLayering.test.ts`):
/// plugin views < plugin popovers < trusted host security dialogs.
pub const Z_PLUGIN_VIEW: usize = 5;
pub const Z_PLUGIN_POPOVER: usize = Z_POPOVER;
pub const Z_HOST_SECURITY_DIALOG: usize = Z_DIALOG + 5;

/// Semantic host CSS custom properties forwarded to plugin surfaces
/// (`docs/plugin-platform/host-rendered-ui.md:40-42`).
pub const PLUGIN_THEME_TOKEN_NAMES: [&str; 7] = [
    "--background",
    "--foreground",
    "--muted",
    "--muted-foreground",
    "--border",
    "--primary",
    "--primary-foreground",
];

/// The six supported custom-page host locations (`docs/plugin-platform/host-rendered-ui.md:11-12`).
/// Note: `settings` is explicitly NOT a custom view location (settings use `PluginSettingsForm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginViewLocation {
    VaultPage,
    TerminalSidebar,
    Tab,
    Aside,
    Panel,
    Modal,
}

impl PluginViewLocation {
    pub const ALL: [Self; 6] = [
        Self::VaultPage,
        Self::TerminalSidebar,
        Self::Tab,
        Self::Aside,
        Self::Panel,
        Self::Modal,
    ];

    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "vault-page" => Some(Self::VaultPage),
            "terminal-sidebar" => Some(Self::TerminalSidebar),
            "tab" => Some(Self::Tab),
            "aside" => Some(Self::Aside),
            "panel" => Some(Self::Panel),
            "modal" => Some(Self::Modal),
            _ => None,
        }
    }

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::VaultPage => "vault-page",
            Self::TerminalSidebar => "terminal-sidebar",
            Self::Tab => "tab",
            Self::Aside => "aside",
            Self::Panel => "panel",
            Self::Modal => "modal",
        }
    }

    /// Permission scope gating `context.views.open({ viewId })`.
    pub const fn required_permission(self) -> &'static str {
        match self {
            Self::VaultPage => "views.vault-pages",
            Self::TerminalSidebar => "views.terminal-sidebar",
            Self::Tab | Self::Aside | Self::Panel | Self::Modal => "views.host-drawn",
        }
    }
}

/// View state scope isolating persistent plugin view state across placements/tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginViewStateScope {
    Window,
    Tab,
    Global,
}

// ============================================================================
// PluginViewBadge (`domain/pluginViewBadge.ts` + `components/plugins/PluginViewBadge.tsx`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginViewBadgeTone {
    #[default]
    Default,
    Info,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginViewBadgeVariant {
    Inline,
    Overlay,
    CompactOverlay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginViewBadgeDisplay {
    pub view_id: String,
    pub plugin_id: String,
    pub count: Option<u32>,
    pub text: Option<String>,
    pub dot: bool,
    pub tone: PluginViewBadgeTone,
    pub tooltip: Option<String>,
}

/// Official `formatPluginViewBadgeLabel` (`domain/pluginViewBadge.ts:14-27`).
pub fn format_plugin_view_badge_label(badge: &PluginViewBadgeDisplay) -> Option<String> {
    if let Some(count) = badge.count {
        if count > 0 {
            let normalized = count.min(999);
            return Some(if normalized > 99 {
                "99+".to_string()
            } else {
                normalized.to_string()
            });
        }
    }
    if let Some(text) = badge.text.as_deref() {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.chars().take(4).collect());
        }
    }
    None
}

/// Official `isPluginViewBadgeVisible` (`domain/pluginViewBadge.ts:29-34`).
pub fn is_plugin_view_badge_visible(badge: &PluginViewBadgeDisplay) -> bool {
    format_plugin_view_badge_label(badge).is_some() || badge.dot
}

/// Official `formatPluginViewBadgeAriaText` (`domain/pluginViewBadge.ts:36-46`).
pub fn format_plugin_view_badge_aria_text(badge: &PluginViewBadgeDisplay) -> Option<String> {
    if !is_plugin_view_badge_visible(badge) {
        return None;
    }
    if let Some(tip) = badge.tooltip.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(tip.to_string());
    }
    if let Some(label) = format_plugin_view_badge_label(badge) {
        return Some(label);
    }
    Some("notification".to_string())
}

/// Render `PluginViewBadge` in `inline`, `overlay`, or `compact-overlay` placement.
pub fn render_plugin_view_badge(
    badge: &PluginViewBadgeDisplay,
    variant: PluginViewBadgeVariant,
    tokens: &UiTokens,
) -> Option<AnyElement> {
    if !is_plugin_view_badge_visible(badge) {
        return None;
    }
    let (bg, fg): (Hsla, Hsla) = match badge.tone {
        PluginViewBadgeTone::Default => (tokens.primary, tokens.primary_foreground),
        PluginViewBadgeTone::Info => (rgb(SKY_500).into(), rgb(0xffffff).into()),
        PluginViewBadgeTone::Warning => (rgb(AMBER_500).into(), rgb(0x09090b).into()),
        PluginViewBadgeTone::Danger => (rgb(ROSE_500).into(), rgb(0xffffff).into()),
    };

    let Some(label) = format_plugin_view_badge_label(badge) else {
        // Dot-only badge
        let size = match variant {
            PluginViewBadgeVariant::Inline | PluginViewBadgeVariant::Overlay => 8.0,
            PluginViewBadgeVariant::CompactOverlay => 6.0,
        };
        let mut el = div()
            .flex_shrink_0()
            .w(px(size))
            .h(px(size))
            .rounded(px(RADIUS_FULL))
            .bg(bg);
        if matches!(
            variant,
            PluginViewBadgeVariant::Overlay | PluginViewBadgeVariant::CompactOverlay
        ) {
            el = el.absolute().top(px(-2.0)).right(px(-2.0));
        }
        return Some(el.into_any_element());
    };

    let (min_w, h, px_pad, text_sz) = match variant {
        PluginViewBadgeVariant::Inline => (18.0, 18.0, 6.0, 10.0),
        PluginViewBadgeVariant::Overlay => (15.0, 15.0, 4.0, 9.0),
        PluginViewBadgeVariant::CompactOverlay => (13.0, 13.0, 2.0, 8.0),
    };
    let mut el = div()
        .flex_shrink_0()
        .min_w(px(min_w))
        .h(px(h))
        .px(px(px_pad))
        .rounded(px(RADIUS_FULL))
        .bg(bg)
        .text_color(fg)
        .text_size(px(text_sz))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(label);
    if variant == PluginViewBadgeVariant::Overlay {
        el = el.absolute().top(px(-6.0)).right(px(-8.0));
    } else if variant == PluginViewBadgeVariant::CompactOverlay {
        el = el.absolute().top(px(-4.0)).right(px(-4.0));
    }
    Some(el.into_any_element())
}

// ============================================================================
/// Resolve a curated Lucide icon name from a plugin contribution (`PluginContributionIcon.tsx`).
/// Falls back to `IconName::Puzzle` for unknown/unlisted icons.
pub fn resolve_plugin_contribution_icon(icon_name: Option<&str>) -> IconName {
    match icon_name
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "database" => IconName::Database,
        "activity" => IconName::Activity,
        "gauge" => IconName::Gauge,
        "terminal" => IconName::Terminal,
        "server" => IconName::Server,
        "globe" => IconName::Globe,
        "shield" => IconName::Shield,
        "shield-check" | "shieldcheck" => IconName::ShieldCheck,
        "folder" => IconName::Folder,
        "folder-open" | "folderopen" => IconName::FolderOpen,
        "box" => IconName::Box,
        "command" => IconName::Command,
        "file" => IconName::FileText,
        "hard-drive" => IconName::HardDrive,
        "layout-panel" => IconName::LayoutPanelLeft,
        "list" => IconName::List,
        "network" => IconName::Network,
        "palette" => IconName::Palette,
        "play" => IconName::Play,
        "wrench" => IconName::Wrench,
        "code" => IconName::Code,
        "table" => IconName::Table,
        "chart-line" | "line-chart" | "linechart" => IconName::ChartLine,
        "chart-bar" | "bar-chart" | "barchart" => IconName::ChartBar,
        "chart-pie" | "pie-chart" | "piechart" => IconName::ChartPie,
        "git-branch" | "gitbranch" => IconName::GitBranch,
        "sparkles" => IconName::Sparkles,
        "monitor" => IconName::Monitor,
        "search" => IconName::Search,
        "settings" => IconName::Settings,
        "layers" => IconName::Layers,
        "key" => IconName::Key,
        "key-round" => IconName::KeyRound,
        "lock" => IconName::Lock,
        "message-square" => IconName::MessageSquare,
        "plug" => IconName::Plug,
        _ => IconName::Puzzle,
    }
}

/// Render `PluginContributionIcon` (`components/plugins/PluginContributionIcon.tsx`).
pub fn render_plugin_contribution_icon(
    icon_name: Option<&str>,
    size_px: f32,
    color: Hsla,
) -> impl IntoElement {
    Icon::new(resolve_plugin_contribution_icon(icon_name)).size(px(size_px)).text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn plugin_provider_layering_and_location_permissions() {
        // Ported from `PluginProviderLayering.test.ts` (`rdplug-146`)
        assert!(Z_PLUGIN_VIEW < Z_PLUGIN_POPOVER);
        assert!(Z_PLUGIN_POPOVER < Z_HOST_SECURITY_DIALOG);

        // All 6 locations valid; `settings` is explicitly rejected (`rdplug-104`)
        assert_eq!(PluginViewLocation::ALL.len(), 6);
        assert_eq!(
            PluginViewLocation::from_wire("vault-page"),
            Some(PluginViewLocation::VaultPage)
        );
        assert_eq!(
            PluginViewLocation::from_wire("terminal-sidebar"),
            Some(PluginViewLocation::TerminalSidebar)
        );
        assert_eq!(PluginViewLocation::from_wire("settings"), None);
        assert_eq!(
            PluginViewLocation::VaultPage.required_permission(),
            "views.vault-pages"
        );
        assert_eq!(
            PluginViewLocation::TerminalSidebar.required_permission(),
            "views.terminal-sidebar"
        );
        assert_eq!(
            PluginViewLocation::Modal.required_permission(),
            "views.host-drawn"
        );
    }

    #[test]
    fn plugin_view_badge_formatting_and_visibility() {
        let base = PluginViewBadgeDisplay {
            view_id: "v1".to_string(),
            plugin_id: "p1".to_string(),
            count: None,
            text: None,
            dot: false,
            tone: PluginViewBadgeTone::Default,
            tooltip: None,
        };
        assert!(!is_plugin_view_badge_visible(&base));
        assert_eq!(format_plugin_view_badge_aria_text(&base), None);

        let mut dot_only = base.clone();
        dot_only.dot = true;
        assert!(is_plugin_view_badge_visible(&dot_only));
        assert_eq!(format_plugin_view_badge_label(&dot_only), None);
        assert_eq!(
            format_plugin_view_badge_aria_text(&dot_only),
            Some("notification".to_string())
        );

        let mut capped = base.clone();
        capped.count = Some(250);
        assert_eq!(
            format_plugin_view_badge_label(&capped),
            Some("99+".to_string())
        );

        let mut short_txt = base.clone();
        short_txt.text = Some("  BETA123 ".to_string());
        assert_eq!(
            format_plugin_view_badge_label(&short_txt),
            Some("BETA".to_string())
        );
    }

    #[test]
    fn contribution_icon_uses_only_declared_icon() {
        assert_eq!(resolve_plugin_contribution_icon(None), IconName::Puzzle);
        assert_eq!(resolve_plugin_contribution_icon(Some("database")), IconName::Database);
        assert_eq!(resolve_plugin_contribution_icon(Some("unknown-icon")), IconName::Puzzle);
        for name in [
            "activity", "box", "code", "command", "database", "file", "folder", "gauge",
            "globe", "hard-drive", "key", "layers", "layout-panel", "list", "network",
            "palette", "play", "server", "settings", "shield", "sparkles", "table",
            "terminal", "wrench",
        ] {
            assert_ne!(resolve_plugin_contribution_icon(Some(name)), IconName::Puzzle, "{name}");
        }
    }
}
