//! Official Settings tab section layouts & shared `netcatty-ui` wrappers:
//! - Application (`01-application.png`)
//! - Plugins (`02-plugins.png`)
//! - Appearance (`03-appearance.png`)
//! - Terminal (`04-terminal.png`)
//! - Shortcuts (`05-shortcuts.png`)
//! And dispatches SFTP, AI, Sync & Cloud, System to their dedicated submodules.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::models::KeywordHighlightRule;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;
use std::collections::HashMap;

use crate::chrome::settings::{
    HotkeyScheme, PluginsSubView, SUPPORTED_UI_LOCALES, SettingsTab,
    SettingsWindowView, ShortcutRecordingTarget, TerminalThemeFilter, build_github_issue_url,
    parse_font_weight_number, parse_hex_or_hsl_to_token,
    resolve_shortcuts, resolve_supported_locale, special_suffix_for_binding,
    tab_ai, tab_sftp, tab_sync, tab_system,
};
use netcatty_settings_core::reset_builtin_keyword_highlight_rules;
use crate::theme::{
    AccentMode, MONO_FONT_FAMILY, NetcattyTokens, OFFICIAL_ACCENT_PRESETS, ResolvedThemeMode,
    ThemeModePreference, hsl, hsl_from_token,
    resolve_readable_foreground_for_hsl, ui_themes_for_mode,
};
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};



mod helpers;
mod application;
mod plugins_tab;
mod appearance;
pub(super) mod custom_css;
pub(super) mod keyword;
mod terminal_tab;
mod terminal_tab_advanced;
mod shortcuts_and_theme_modal;

pub(super) use helpers::*;
pub(super) use plugins_tab::package_details;
pub(super) use shortcuts_and_theme_modal::{
    app_shortcut_defaults, lookup_shortcut_id, render_settings_custom_theme,
    render_terminal_theme_modal,
};
pub(crate) use shortcuts_and_theme_modal::{active_shortcut_for_keystroke, sftp_shortcut_defaults};
#[allow(unused_imports)]
use self::{
    appearance::*, application::*, helpers::*, plugins_tab::*, shortcuts_and_theme_modal::*,
    terminal_tab::*, terminal_tab_advanced::*,
};
