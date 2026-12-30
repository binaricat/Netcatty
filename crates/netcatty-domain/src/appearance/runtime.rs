//! Verbatim port of official `domain/terminalAppearanceRuntime.ts`.
//!
//! Canonical runtime resolver combining `ThemeUserIntent`, `TerminalAppearanceSettings`,
//! `TerminalAppearanceHostScope`, built-in themes, and custom themes into a single
//! `ResolvedAppearance`.

use serde::{Deserialize, Serialize};

use super::terminal_appearance::{
    apply_custom_accent_to_terminal_theme, get_follow_app_terminal_theme_selection_update,
    is_follow_app_terminal_theme_id, resolve_followed_terminal_theme_id,
    resolve_host_terminal_theme_id, resolve_manual_terminal_theme_id, AccentModeKind,
    FollowAppTerminalThemeSelection, FollowThemeResolutionArgs, ManualThemeResolutionArgs,
    TerminalTheme, TerminalThemeType, TERMINAL_THEME_AUTO,
};
use crate::models::{AppSettings, Host};

/// Ephemeral user theme-picking intent (`domain/terminalAppearanceRuntime.ts:ThemeUserIntent`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ThemeUserIntent {
    #[default]
    Idle,
    Picking {
        #[serde(rename = "themeId")]
        theme_id: String,
        #[serde(rename = "startedAt")]
        started_at: u64,
        #[serde(rename = "scopeHostId", skip_serializing_if = "Option::is_none")]
        scope_host_id: Option<String>,
    },
}

pub fn idle_theme_user_intent() -> ThemeUserIntent {
    ThemeUserIntent::Idle
}

pub fn picking_theme_user_intent(
    theme_id: impl Into<String>,
    started_at: u64,
    scope_host_id: Option<String>,
) -> ThemeUserIntent {
    ThemeUserIntent::Picking {
        theme_id: theme_id.into(),
        started_at,
        scope_host_id,
    }
}

/// Source that determined the resolved terminal appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppearanceSource {
    Intent,
    FollowApp,
    HostOverride,
    ManualGlobal,
}

impl AppearanceSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Intent => "intent",
            Self::FollowApp => "follow-app",
            Self::HostOverride => "host-override",
            Self::ManualGlobal => "manual-global",
        }
    }
}

/// Canonical resolved terminal appearance output (`domain/terminalAppearanceRuntime.ts:ResolvedAppearance`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAppearance {
    pub theme_id: String,
    pub theme: TerminalTheme,
    pub source: AppearanceSource,
    pub app_theme_update: Option<FollowAppTerminalThemeSelection>,
}

/// Settings snapshot consumed by `resolve_terminal_appearance`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalAppearanceSettings {
    pub terminal_theme_id: String,
    pub terminal_theme_dark_id: String,
    pub terminal_theme_light_id: String,
    pub follow_app_terminal_theme: bool,
    pub resolved_theme: TerminalThemeType,
    pub light_ui_theme_id: String,
    pub dark_ui_theme_id: String,
    pub accent_mode: AccentModeKind,
    pub custom_accent: String,
}

impl TerminalAppearanceSettings {
    /// Construct from persisted `AppSettings` and the active resolved light/dark mode.
    pub fn from_app_settings(settings: &AppSettings, resolved_theme: TerminalThemeType) -> Self {
        Self {
            terminal_theme_id: settings.terminal_theme.clone(),
            terminal_theme_dark_id: settings
                .terminal_theme_dark
                .clone()
                .unwrap_or_else(|| TERMINAL_THEME_AUTO.to_string()),
            terminal_theme_light_id: settings
                .terminal_theme_light
                .clone()
                .unwrap_or_else(|| TERMINAL_THEME_AUTO.to_string()),
            follow_app_terminal_theme: settings.follow_app_terminal_theme,
            resolved_theme,
            light_ui_theme_id: settings.light_ui_theme_id.clone(),
            dark_ui_theme_id: settings.dark_ui_theme_id.clone(),
            accent_mode: AccentModeKind::parse(&settings.accent_mode).unwrap_or_default(),
            custom_accent: settings.custom_accent.as_ref().map(|raw| {
                super::parse_custom_accent_record(&serde_json::Value::String(raw.clone())).color
            }).unwrap_or_default(),
        }
    }
}

/// Host scope for terminal appearance resolution.
#[derive(Debug, Clone, Copy)]
pub struct TerminalAppearanceHostScope<'a> {
    pub host: Option<&'a Host>,
    pub is_ephemeral: bool,
}

impl<'a> TerminalAppearanceHostScope<'a> {
    pub const EPHEMERAL: Self = Self {
        host: None,
        is_ephemeral: true,
    };

    pub fn for_host(host: Option<&'a Host>) -> Self {
        match host {
            Some(h) => Self {
                host: Some(h),
                is_ephemeral: false,
            },
            None => Self::EPHEMERAL,
        }
    }
}

/// Whether a follow-app sidebar pick has settled into `settings`.
pub fn is_follow_app_intent_settled(theme_id: &str, settings: &TerminalAppearanceSettings) -> bool {
    let Some(selection) = get_follow_app_terminal_theme_selection_update(theme_id) else {
        return true;
    };
    if settings.resolved_theme != selection.app_theme {
        return false;
    }
    let active_ui_theme_id = match selection.app_theme {
        TerminalThemeType::Dark => settings.dark_ui_theme_id.as_str(),
        TerminalThemeType::Light => settings.light_ui_theme_id.as_str(),
    };
    if active_ui_theme_id != selection.ui_theme_id {
        return false;
    }
    resolve_followed_terminal_theme_id(FollowThemeResolutionArgs {
        resolved_theme: settings.resolved_theme,
        light_ui_theme_id: &settings.light_ui_theme_id,
        dark_ui_theme_id: &settings.dark_ui_theme_id,
        fallback_theme_id: &settings.terminal_theme_id,
    }) == theme_id
}

fn resolve_follow_app_theme_id(
    user_intent: &ThemeUserIntent,
    settings: &TerminalAppearanceSettings,
) -> (String, AppearanceSource) {
    if let ThemeUserIntent::Picking { theme_id, .. } = user_intent {
        if is_follow_app_terminal_theme_id(theme_id) {
            return (theme_id.clone(), AppearanceSource::Intent);
        }
    }
    let theme_id = resolve_followed_terminal_theme_id(FollowThemeResolutionArgs {
        resolved_theme: settings.resolved_theme,
        light_ui_theme_id: &settings.light_ui_theme_id,
        dark_ui_theme_id: &settings.dark_ui_theme_id,
        fallback_theme_id: &settings.terminal_theme_id,
    });
    (theme_id, AppearanceSource::FollowApp)
}

fn resolve_manual_theme_id(
    user_intent: &ThemeUserIntent,
    settings: &TerminalAppearanceSettings,
    host_scope: TerminalAppearanceHostScope<'_>,
) -> (String, AppearanceSource) {
    if let ThemeUserIntent::Picking {
        theme_id,
        scope_host_id,
        ..
    } = user_intent
    {
        let host_id = host_scope.host.map(|h| h.id.as_str());
        match scope_host_id.as_deref() {
            None => {
                if host_scope.is_ephemeral || host_scope.host.is_none() {
                    return (theme_id.clone(), AppearanceSource::Intent);
                }
            }
            Some(scoped) if host_id == Some(scoped) => {
                return (theme_id.clone(), AppearanceSource::Intent);
            }
            Some(_) => {}
        }
    }

    let global_theme_id = resolve_manual_terminal_theme_id(ManualThemeResolutionArgs {
        resolved_theme: settings.resolved_theme,
        terminal_theme_dark_id: &settings.terminal_theme_dark_id,
        terminal_theme_light_id: &settings.terminal_theme_light_id,
        light_ui_theme_id: &settings.light_ui_theme_id,
        dark_ui_theme_id: &settings.dark_ui_theme_id,
        fallback_theme_id: &settings.terminal_theme_id,
    });

    if host_scope.is_ephemeral || host_scope.host.is_none() {
        return (global_theme_id, AppearanceSource::ManualGlobal);
    }

    let host_theme_id = resolve_host_terminal_theme_id(host_scope.host, &global_theme_id);
    if host_theme_id != global_theme_id {
        return (host_theme_id, AppearanceSource::HostOverride);
    }
    (global_theme_id, AppearanceSource::ManualGlobal)
}

fn lookup_theme<F>(
    theme_id: &str,
    custom_themes: &[TerminalTheme],
    lookup_builtin: &F,
    default_theme: &TerminalTheme,
) -> TerminalTheme
where
    F: Fn(&str) -> Option<TerminalTheme>,
{
    lookup_builtin(theme_id)
        .or_else(|| custom_themes.iter().find(|t| t.id == theme_id).cloned())
        .unwrap_or_else(|| default_theme.clone())
}

/// Canonical pure terminal appearance resolver (`domain/terminalAppearanceRuntime.ts:resolveTerminalAppearance`).
pub fn resolve_terminal_appearance<F>(
    user_intent: &ThemeUserIntent,
    settings: &TerminalAppearanceSettings,
    host_scope: TerminalAppearanceHostScope<'_>,
    custom_themes: &[TerminalTheme],
    lookup_builtin: F,
    default_theme: &TerminalTheme,
) -> ResolvedAppearance
where
    F: Fn(&str) -> Option<TerminalTheme>,
{
    let (theme_id, source) = if settings.follow_app_terminal_theme {
        resolve_follow_app_theme_id(user_intent, settings)
    } else {
        resolve_manual_theme_id(user_intent, settings, host_scope)
    };

    let base_theme = lookup_theme(&theme_id, custom_themes, &lookup_builtin, default_theme);
    let theme = apply_custom_accent_to_terminal_theme(
        &base_theme,
        settings.accent_mode,
        &settings.custom_accent,
    );

    let app_theme_update = if settings.follow_app_terminal_theme {
        if let ThemeUserIntent::Picking {
            theme_id: intent_theme_id,
            ..
        } = user_intent
        {
            get_follow_app_terminal_theme_selection_update(intent_theme_id)
        } else {
            None
        }
    } else {
        None
    };

    ResolvedAppearance {
        theme_id,
        theme,
        source,
        app_theme_update,
    }
}

/// Global appearance resolver defaulting to an ephemeral host scope.
pub fn resolve_global_terminal_appearance<F>(
    user_intent: &ThemeUserIntent,
    settings: &TerminalAppearanceSettings,
    host_scope: Option<TerminalAppearanceHostScope<'_>>,
    custom_themes: &[TerminalTheme],
    lookup_builtin: F,
    default_theme: &TerminalTheme,
) -> ResolvedAppearance
where
    F: Fn(&str) -> Option<TerminalTheme>,
{
    resolve_terminal_appearance(
        user_intent,
        settings,
        host_scope.unwrap_or(TerminalAppearanceHostScope::EPHEMERAL),
        custom_themes,
        lookup_builtin,
        default_theme,
    )
}

/// Pane-level theme ID for workspace sessions (follow-app ignores host overrides).
pub fn resolve_session_appearance_theme_id(
    follow_app_terminal_theme: bool,
    global_theme_id: &str,
    host: Option<&Host>,
) -> String {
    if follow_app_terminal_theme {
        return global_theme_id.to_string();
    }
    resolve_host_terminal_theme_id(host, global_theme_id)
}
