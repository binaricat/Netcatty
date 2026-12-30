//! Official Netcatty UI theme system, live appearance store, window opacity,
//! and frosted-glass activation rules.
//!
//! Sources of truth in `netcatty-ref`:
//! - `infrastructure/config/uiThemes.ts` (62 light + 62 dark built-in palettes)
//! - `application/state/settingsStateDefaults.ts` (`applyThemeTokens`, `buildAppThemeCssVars`)
//! - `domain/colorContrast.ts` (`resolveReadableForegroundForHsl`)
//! - `domain/windowBackgroundBlur.ts` (`isWindowBackgroundBlurActive`)
//! - `infrastructure/theme/terminalAppearanceTokens.ts` (derived chrome mixes)

pub mod custom_theme_modal;
pub mod palettes;
pub(crate) mod ui_fonts;
pub(crate) mod plugin_packs;
pub mod terminal_appearance;
pub(crate) mod transition;
pub mod theme_list;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use std::{path::PathBuf, process::Command};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Font, FontFallbacks, Global, Hsla, Rgba, SharedString,
    WindowAppearance, WindowBackgroundAppearance, hsla, px,
};
use netcatty_domain::appearance::{
    AccentModeKind, CustomThemeStore, TerminalAppearanceSettings,
    TerminalTheme as DomainTerminalTheme, TerminalThemeType, ThemeUserIntent,
    DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE, TERMINAL_THEME_AUTO,
};
use netcatty_domain::{AppSettings, Host};

#[allow(unused_imports)]
pub use custom_theme_modal::{
    normalize_hex_color_input, render_custom_theme_modal, render_terminal_theme_preview,
    render_theme_customize_modal, CustomThemeModalAction, CustomThemeModalState, ThemeColorField,
    ThemeCustomizeModalAction, ThemeCustomizeModalState, ThemeCustomizeRevert,
    ThemeCustomizeTab,
};
pub use palettes::{DARK_UI_THEMES, LIGHT_UI_THEMES, OFFICIAL_ACCENT_PRESETS, UiThemePreset};
#[allow(unused_imports)]
pub use terminal_appearance::{
    domain_to_renderer_theme, netcatty_tokens_from_terminal_theme, renderer_to_domain_theme,
    resolved_terminal_appearance, rgb_color_to_hsla, ResolvedTerminalAppearance,
    TerminalSidePanelHslaTokens, TopTabsChromeHslaTokens,
};
#[allow(unused_imports)]
pub use theme_list::{
    compute_theme_list_sections, render_theme_list,
    render_theme_swatch, ThemeEditCallback, ThemeFavoriteCallback, ThemeListProps,
    ThemeListSections, ThemeSelectCallback,
};
#[cfg(test)]
pub use palettes::{
    CORE_DARK_COUNT, CORE_LIGHT_COUNT, EXTENDED_DARK_COUNT, EXTENDED_LIGHT_COUNT,
    UiThemeCollection, core_dark_ui_themes, core_light_ui_themes, extended_dark_ui_themes,
    extended_light_ui_themes,
};


mod mode_and_color;
mod tokens;
mod store;
#[cfg(target_os = "linux")]
mod linux_opacity;
#[cfg(target_os = "windows")]
mod windows_opacity;
#[cfg(target_os = "macos")]
mod macos_opacity;

pub use mode_and_color::*;
pub use tokens::*;
pub use store::*;
#[allow(unused_imports)]
use self::{mode_and_color::*, store::*, tokens::*};

#[cfg(test)]
#[path = "theme_tests.rs"]
mod theme_tests;
