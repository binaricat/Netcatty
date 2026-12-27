//! Pure domain appearance engine ported verbatim from official Netcatty:
//! - `domain/terminalAppearance.ts`
//! - `domain/terminalAppearanceRuntime.ts`
//! - `infrastructure/theme/terminalAppearanceTokens.ts` & `terminalAppearanceVars.ts`
//! - `application/state/{appearanceSync,customAccentSync,appearanceChromeStore,activeChromeThemeSync,customThemeStore}.ts`
//! - `application/app/activeChromeTheme.ts`
//! - `components/terminal/terminalThemeScheduler.ts`
//! - `components/terminalTopTabsTheme.ts`
//! - `infrastructure/parsers/itermcolorsParser.ts`

pub mod panel_state;
pub mod runtime;
pub mod sync;
pub mod terminal_appearance;
pub mod tokens;
pub mod window_opacity;

pub use panel_state::{
    compute_terminal_theme_panel_snapshot, should_clear_theme_panel_intent, FocusedTargetSnapshot,
    TerminalThemePanelCommand, TerminalThemePanelInputs, TerminalThemePanelSnapshot,
};

pub use runtime::{
    idle_theme_user_intent, is_follow_app_intent_settled, picking_theme_user_intent,
    resolve_global_terminal_appearance, resolve_session_appearance_theme_id,
    resolve_terminal_appearance, AppearanceSource, ResolvedAppearance,
    TerminalAppearanceHostScope, TerminalAppearanceSettings, ThemeUserIntent,
};
pub use sync::{
    from_editor_tab_id, get_scoped_top_tabs_theme_id, has_persisted_appearance_changed,
    is_active_chrome_theme_resolvable, is_editor_tab_id, is_valid_hsl_token, is_valid_theme_mode,
    is_valid_ui_theme_id, parse_custom_accent_record, parse_itermcolors,
    resolve_active_chrome_theme, resolve_appearance_storage_event, resolve_appearance_sync_state,
    resolve_incoming_appearance_value, serialize_custom_accent_record,
    should_apply_custom_accent_record, should_broadcast_custom_accent_change, theme_fingerprint,
    to_editor_tab_id, ActiveChromeEditorTab, ActiveChromeLogView, ActiveChromeSession,
    ActiveChromeThemeCoordinator, ActiveChromeThemeEffect, AppThemePreference,
    AppearanceChromeSnapshot, AppearanceChromeStore, AppearanceRenderSnapshot, AppearanceState,
    AppearanceStorageEventResolution, AppearanceSyncEvent, ChromeSurfaceTriggers,
    CustomAccentMutationSource, CustomAccentRecord, CustomThemeStore,
    ResolveActiveChromeThemeInput, StoredAppearanceValues, TerminalThemeScheduler,
    TopTabsSidePanelTab, DEFAULT_CUSTOM_ACCENT, STORAGE_KEY_ACCENT_MODE, STORAGE_KEY_COLOR,
    STORAGE_KEY_CUSTOM_THEMES, STORAGE_KEY_TERM_FOLLOW_APP_THEME, STORAGE_KEY_THEME,
    STORAGE_KEY_UI_THEME_DARK, STORAGE_KEY_UI_THEME_LIGHT, VALID_DARK_UI_THEME_IDS,
    VALID_LIGHT_UI_THEME_IDS,
};
pub use terminal_appearance::{
    available_terminal_fonts, AvailableTerminalFont,
    apply_custom_accent_to_terminal_theme, apply_session_font_size_to_host,
    clear_host_font_family_override, clear_host_font_size_override,
    clear_host_font_weight_override, clear_host_theme_override, clear_session_font_size_override,
    detect_font_platform, find_terminal_font, get_default_terminal_font_id_for_platform,
    get_follow_app_terminal_theme_ids, get_follow_app_terminal_theme_selection_update,
    get_follow_app_theme_pick_expected_settled_id, get_terminal_theme_for_ui_theme,
    has_host_font_family_override, has_host_font_size_override, has_host_font_weight_override,
    has_host_theme_override, has_session_font_size_override, hsl_to_hex,
    is_deprecated_primary_font_id, is_follow_app_terminal_theme_id,
    is_follow_app_theme_pick_settled, is_same_resolved_terminal_font, is_saved_vault_host,
    is_ui_match_terminal_theme_id, merge_terminal_host_snapshot, merge_terminal_host_update,
    parse_hsl_token, resolve_follow_app_terminal_theme_id, resolve_followed_terminal_theme_id,
    resolve_host_terminal_font_family_id, resolve_host_terminal_font_size,
    resolve_host_terminal_font_weight, resolve_host_terminal_theme_id,
    resolve_manual_terminal_theme_id, resolve_terminal_font_family_id, AccentModeKind,
    FollowAppTerminalThemeSelection, FollowThemeResolutionArgs, FontPlatform,
    ManualThemeResolutionArgs, ParsedHslToken, SessionFontSizeOverride,
    TerminalFontDef, TerminalHostUpdate, TerminalTheme, TerminalThemeColors, TerminalThemeType,
    CORE_DARK_UI_TO_TERMINAL_THEME, CORE_LIGHT_UI_TO_TERMINAL_THEME, DEFAULT_FONT_SIZE,
    MAX_FONT_SIZE, MIN_FONT_SIZE, SYSTEM_DARK_UI_TO_TERMINAL_THEME,
    SYSTEM_LIGHT_UI_TO_TERMINAL_THEME, TERMINAL_FONTS, TERMINAL_FONT_AUTO, TERMINAL_THEME_AUTO,
    UI_MATCH_TERMINAL_THEME_IDS,
};
pub use tokens::{
    adjust_lightness_token, adjust_saturation_token, build_chrome_css,
    build_host_tree_theme_from_terminal_theme, build_side_panel_chrome_theme_from_terminal_theme,
    build_terminal_appearance_css_vars, build_terminal_side_panel_css_vars,
    build_terminal_side_panel_rgb_tokens, build_top_tabs_chrome_theme_vars, contrast_ratio_rgb,
    get_contrast_ratio, get_hsl_token_relative_luminance, hex_to_hsl_token, mix_rgb, parse_hex_rgb,
    relative_luminance_rgb, resolve_readable_foreground_for_hsl, rgb_to_hsl_token,
    ChromeThemeCache, ChromeThemeCssCache, HostTreeThemeColors, RgbColor, SidePanelChromeTheme,
    TerminalAppearanceCssVars, TerminalAppearanceVarStore, TerminalSidePanelCssVars,
    TerminalSidePanelRgbTokens, TopTabsChromeThemeStore, BLACK_RGB,
    CHROME_THEME_CSS_CACHE_MAX_ENTRIES, SAFE_TEXT_CONTRAST, TERMINAL_APPEARANCE_ROOT_ATTR,
    TERMINAL_APPEARANCE_ROOT_SELECTOR, TERMINAL_APPEARANCE_SIDE_PANEL_STYLE,
    TERMINAL_APPEARANCE_THEME_PANEL_VARS, TERMINAL_APPEARANCE_VAR_KEYS, TOP_TABS_THEME_PROPERTIES,
    WHITE_RGB,
};

#[cfg(test)]
mod tests;
