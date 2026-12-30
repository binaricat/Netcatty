use super::*;

/// Resolved Netcatty semantic palette + derived chrome surface tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub struct NetcattyTokens {
    pub resolved_mode: ResolvedThemeMode,
    pub palette_id: &'static str,

    // All 19 official UiThemeTokens (`uiThemes.ts` + `buildAppThemeCssVars`)
    pub background: Hsla,
    pub foreground: Hsla,
    pub card: Hsla,
    pub card_foreground: Hsla,
    pub popover: Hsla,
    pub popover_foreground: Hsla,
    pub primary: Hsla,
    pub primary_foreground: Hsla,
    pub secondary: Hsla,
    pub secondary_foreground: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub destructive: Hsla,
    pub destructive_foreground: Hsla,
    pub border: Hsla,
    pub input: Hsla,
    pub ring: Hsla,

    // Top tab bar surface tokens (TopTabs.tsx / topTabActiveStyle.ts)
    pub top_tabs_bg: Hsla,
    pub top_tabs_fg: Hsla,
    pub top_tabs_muted: Hsla,
    pub top_tabs_active_bg: Hsla,
    pub top_tabs_hover_bg: Hsla,

    // Host tree sidebar tokens (buildHostTreeThemeFromTerminalTheme)
    pub host_tree_bg: Hsla,
    pub host_tree_fg: Hsla,
    pub host_tree_muted: Hsla,
    pub host_tree_separator: Hsla,
    pub host_tree_row_hover: Hsla,
    pub host_tree_row_active: Hsla,
    pub host_tree_row_drop: Hsla,
    pub host_tree_folder_fg: Hsla,

    // Terminal surface tokens
    pub terminal_bg: Hsla,
    pub terminal_fg: Hsla,
    pub terminal_muted: Hsla,
    pub terminal_border: Hsla,
    pub terminal_prompt_user: Hsla,
    pub terminal_prompt_path: Hsla,
    pub status_connected: Hsla,
}

impl NetcattyTokens {
    /// Build GPUI tokens from an official `UiThemePreset` plus optional custom accent,
    /// mirroring `buildAppThemeCssVars` in `settingsStateDefaults.ts`.
    pub fn from_preset(
        resolved_mode: ResolvedThemeMode,
        preset: &'static UiThemePreset,
        accent_mode: AccentMode,
        custom_accent: &str,
    ) -> Self {
        let t = preset.tokens;
        let use_custom =
            accent_mode == AccentMode::Custom && parse_hsl_token(custom_accent).is_some();
        let accent_token = if use_custom { custom_accent } else { t.accent };
        let accent_fg_token =
            resolve_readable_foreground_for_hsl(accent_token, t.primary_foreground);

        let background = hsl_from_token(t.background);
        let foreground = hsl_from_token(t.foreground);
        let card = hsl_from_token(t.card);
        let card_foreground = hsl_from_token(t.card_foreground);
        let popover = hsl_from_token(t.popover);
        let popover_foreground = hsl_from_token(t.popover_foreground);
        let primary = hsl_from_token(accent_token);
        let primary_foreground = hsl_from_token(accent_fg_token);
        let secondary = hsl_from_token(t.secondary);
        let secondary_foreground = hsl_from_token(t.secondary_foreground);
        let muted = hsl_from_token(t.muted);
        let muted_foreground = hsl_from_token(t.muted_foreground);
        let accent = primary;
        let accent_foreground = primary_foreground;
        let destructive = hsl_from_token(t.destructive);
        let destructive_foreground = hsl_from_token(t.destructive_foreground);
        let border = hsl_from_token(t.border);
        let input = hsl_from_token(t.input);
        let ring = primary;

        Self::from_colors(
            resolved_mode,
            preset.id,
            netcatty_ui::tokens::UiTokens {
                is_dark: resolved_mode == ResolvedThemeMode::Dark,
                plugin_security_contrast: None,
                background,
                foreground,
                card,
                card_foreground,
                popover,
                popover_foreground,
                primary,
                primary_foreground,
                secondary,
                secondary_foreground,
                muted,
                muted_foreground,
                accent,
                accent_foreground,
                destructive,
                destructive_foreground,
                border,
                input,
                ring,
            },
        )
    }

    pub(super) fn from_colors(
        resolved_mode: ResolvedThemeMode,
        palette_id: &'static str,
        colors: netcatty_ui::tokens::UiTokens,
    ) -> Self {
        let netcatty_ui::tokens::UiTokens {
            background,
            foreground,
            card,
            card_foreground,
            popover,
            popover_foreground,
            primary,
            primary_foreground,
            secondary,
            secondary_foreground,
            muted,
            muted_foreground,
            accent,
            accent_foreground,
            destructive,
            destructive_foreground,
            border,
            input,
            ring,
            ..
        } = colors;
        // TopTabs uses secondary as bar bg, background as active tab fill,
        // and 40% active_bg over secondary for inactive hover.
        let top_tabs_bg = secondary;
        let top_tabs_fg = foreground;
        let top_tabs_muted = muted_foreground;
        let top_tabs_active_bg = background;
        let top_tabs_hover_bg = mix_srgb(top_tabs_active_bg, top_tabs_bg, 0.40);

        // Host tree follows terminal appearance tokens (followAppTerminalTheme)
        let host_tree_bg = background;
        let host_tree_fg = foreground;
        let host_tree_muted = mix_srgb(foreground, background, 0.55);
        let host_tree_separator = mix_srgb(foreground, background, 0.10);
        let host_tree_row_hover = mix_srgb(foreground, background, 0.08);
        let host_tree_row_active = mix_srgb(foreground, background, 0.14);
        let host_tree_row_drop = mix_srgb(foreground, background, 0.20);
        let host_tree_folder_fg = mix_srgb(foreground, background, 0.75);

        // Terminal placeholder tokens
        let terminal_bg = background;
        let terminal_fg = foreground;
        let terminal_muted = mix_srgb(foreground, background, 0.58);
        let terminal_border = mix_srgb(foreground, background, 0.10);
        let terminal_prompt_user = match resolved_mode {
            ResolvedThemeMode::Dark => hsl(152.0, 69.0, 55.0),
            ResolvedThemeMode::Light => hsl(152.0, 68.0, 34.0),
        };
        let terminal_prompt_path = primary;
        let status_connected = match resolved_mode {
            ResolvedThemeMode::Dark => hsl(158.0, 64.0, 52.0), // Tailwind emerald-400
            ResolvedThemeMode::Light => hsl(160.0, 84.0, 39.0), // Tailwind emerald-500
        };

        Self {
            resolved_mode,
            palette_id,
            background,
            foreground,
            card,
            card_foreground,
            popover,
            popover_foreground,
            primary,
            primary_foreground,
            secondary,
            secondary_foreground,
            muted,
            muted_foreground,
            accent,
            accent_foreground,
            destructive,
            destructive_foreground,
            border,
            input,
            ring,
            top_tabs_bg,
            top_tabs_fg,
            top_tabs_muted,
            top_tabs_active_bg,
            top_tabs_hover_bg,
            host_tree_bg,
            host_tree_fg,
            host_tree_muted,
            host_tree_separator,
            host_tree_row_hover,
            host_tree_row_active,
            host_tree_row_drop,
            host_tree_folder_fg,
            terminal_bg,
            terminal_fg,
            terminal_muted,
            terminal_border,
            terminal_prompt_user,
            terminal_prompt_path,
            status_connected,
        }
    }

    pub fn resolve(
        resolved_mode: ResolvedThemeMode,
        palette_id: &str,
        accent_mode: AccentMode,
        custom_accent: &str,
    ) -> Self {
        let preset = resolve_ui_theme(resolved_mode, palette_id);
        Self::from_preset(resolved_mode, preset, accent_mode, custom_accent)
    }

    pub fn list_item_hover_bg(&self) -> Hsla {
        if self.resolved_mode == ResolvedThemeMode::Dark {
            self.foreground.alpha(0.11)
        } else {
            self.foreground.alpha(0.07)
        }
    }

    pub fn list_item_active_bg(&self) -> Hsla {
        if self.resolved_mode == ResolvedThemeMode::Dark {
            self.primary.alpha(0.22)
        } else {
            self.primary.alpha(0.14)
        }
    }

    #[cfg(any(test, target_os = "linux", windows))]
    pub fn midnight() -> Self {
        Self::resolve(
            ResolvedThemeMode::Dark,
            DEFAULT_DARK_UI_THEME,
            AccentMode::Theme,
            DEFAULT_CUSTOM_ACCENT,
        )
    }

    #[cfg(any(test, target_os = "linux", windows))]
    pub fn snow() -> Self {
        Self::resolve(
            ResolvedThemeMode::Light,
            DEFAULT_LIGHT_UI_THEME,
            AccentMode::Theme,
            DEFAULT_CUSTOM_ACCENT,
        )
    }
}

/// Install the active Netcatty theme tokens onto GPUI Kit's global `Theme` so
/// every Kit widget (Input, Slider, Tooltip, etc.) retokens immediately.
pub fn apply_theme(tokens: &NetcattyTokens, ui_font_family: &str, cx: &mut App) {
    // Switch mode first because `Theme::edit` reloads the registered preset
    // whenever `theme.mode` changes, overwriting color edits in the same closure.
    Theme::change(tokens.resolved_mode.as_gpui_mode(), None, cx);

    let font_name: gpui_kit::SharedString = ui_font_family.to_string().into();
    Theme::update(cx, |theme| {
        theme.font_family = font_name;
        theme.mono_font_family = MONO_FONT_FAMILY.into();
        theme.font_size = px(13.0);
        theme.mono_font_size = px(13.0);

        // Sharp outer window corners across the Linux shell (--window-corner-radius: 0px)
        // while preserving standard component radii and elevation shadows (`shell-020`).
        theme.radius = px(6.0);
        theme.radius_lg = px(8.0);
        theme.window_radius = px(0.0);
        theme.shadow = true;

        // Core semantic colors
        theme.colors.background = tokens.background;
        theme.colors.foreground = tokens.foreground;
        theme.colors.popover = tokens.popover;
        theme.colors.popover_foreground = tokens.popover_foreground;
        theme.colors.primary = tokens.primary;
        theme.colors.primary_foreground = tokens.primary_foreground;
        theme.colors.secondary = tokens.secondary;
        theme.colors.secondary_foreground = tokens.secondary_foreground;
        theme.colors.muted = tokens.muted;
        theme.colors.muted_foreground = tokens.muted_foreground;
        theme.colors.accent = tokens.accent;
        theme.colors.accent_foreground = tokens.accent_foreground;
        theme.colors.danger = tokens.destructive;
        theme.colors.danger_foreground = tokens.destructive_foreground;
        theme.colors.border = tokens.border;
        theme.colors.window_border = tokens.border;
        theme.colors.title_bar = tokens.top_tabs_bg;
        theme.colors.title_bar_border = tokens.border;
        theme.colors.input = tokens.input;
        theme.colors.ring = tokens.ring;
        theme.colors.caret = tokens.primary;

        // Surface & list tokens
        theme.colors.list = tokens.host_tree_bg;
        theme.colors.list_hover = tokens.host_tree_row_hover;
        theme.colors.list_active = tokens.host_tree_row_active;
        theme.colors.list_active_border = tokens.border;
    });
}
