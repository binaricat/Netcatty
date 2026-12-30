//! Verbatim port of official `infrastructure/theme/terminalAppearanceTokens.ts`,
//! `infrastructure/theme/terminalAppearanceVars.ts`, and `domain/colorContrast.ts`.

use std::collections::BTreeMap;

use super::terminal_appearance::{parse_hsl_token, TerminalTheme};

/// All 29 official terminal appearance CSS variable keys.
pub const TERMINAL_APPEARANCE_VAR_KEYS: &[&str] = &[
    "--nc-term-bg",
    "--nc-term-fg",
    "--nc-term-cursor",
    "--nc-term-border",
    "--nc-term-muted",
    "--nc-term-hover",
    "--nc-term-active",
    "--nc-term-panel-bg",
    "--nc-term-panel-fg",
    "--nc-term-panel-muted",
    "--nc-term-panel-border",
    "--nc-term-panel-hover",
    "--nc-term-panel-active",
    "--nc-term-host-tree-bg",
    "--nc-term-host-tree-fg",
    "--nc-term-host-tree-muted",
    "--nc-term-host-tree-separator",
    "--nc-term-host-tree-hover-bg",
    "--nc-term-host-tree-active-bg",
    "--nc-term-host-tree-drop-bg",
    "--nc-term-host-tree-folder-fg",
    "--nc-term-tabs-bg",
    "--nc-term-tabs-fg",
    "--nc-term-tabs-muted",
    "--nc-term-tabs-active-bg",
    "--nc-term-tabs-accent",
    "--nc-term-toolbar-btn",
    "--nc-term-toolbar-btn-hover",
    "--nc-term-toolbar-btn-active",
];

pub const TERMINAL_APPEARANCE_ROOT_ATTR: &str = "data-terminal-appearance-root";
pub const TERMINAL_APPEARANCE_ROOT_SELECTOR: &str = "[data-terminal-appearance-root]";

/// Map of CSS variable key -> value matching `TerminalAppearanceCssVars`.
pub type TerminalAppearanceCssVars = BTreeMap<&'static str, String>;

/// Map of side-panel shadcn CSS variable key -> HSL token string (`TerminalSidePanelCssVars`).
pub type TerminalSidePanelCssVars = BTreeMap<&'static str, String>;

/// Concrete sRGB triple (`0.0..=255.0`) used for exact WCAG contrast and sRGB mixing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbColor {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
}

pub const BLACK_RGB: RgbColor = RgbColor {
    red: 0.0,
    green: 0.0,
    blue: 0.0,
};

pub const WHITE_RGB: RgbColor = RgbColor {
    red: 255.0,
    green: 255.0,
    blue: 255.0,
};

pub const SAFE_TEXT_CONTRAST: f64 = 4.55;

fn color_mix(fg: &str, bg: &str, fg_percent: u8) -> String {
    format!(
        "color-mix(in srgb, {fg} {fg_percent}%, {bg} {}%)",
        100u8.saturating_sub(fg_percent)
    )
}

/// Parse `#rgb`, `#rrggbb`, or `#rrggbbaa` (first 6 hex chars) into `RgbColor`.
pub fn parse_hex_rgb(value: &str) -> Option<RgbColor> {
    let trimmed = value.trim();
    let normalized = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let expanded = match normalized.len() {
        3 => {
            let bytes = normalized.as_bytes();
            let mut s = String::with_capacity(6);
            for &b in bytes {
                s.push(b as char);
                s.push(b as char);
            }
            s
        }
        6 => normalized.to_string(),
        8 => normalized[0..6].to_string(),
        _ => return None,
    };
    if !expanded.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let red = u8::from_str_radix(&expanded[0..2], 16).ok()? as f64;
    let green = u8::from_str_radix(&expanded[2..4], 16).ok()? as f64;
    let blue = u8::from_str_radix(&expanded[4..6], 16).ok()? as f64;
    Some(RgbColor { red, green, blue })
}

pub fn mix_rgb(foreground: RgbColor, background: RgbColor, foreground_ratio: f64) -> RgbColor {
    let inv = 1.0 - foreground_ratio;
    RgbColor {
        red: foreground.red * foreground_ratio + background.red * inv,
        green: foreground.green * foreground_ratio + background.green * inv,
        blue: foreground.blue * foreground_ratio + background.blue * inv,
    }
}

fn format_number_2dp(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    // Normalize -0.0 to 0.0 and format without trailing `.00` (matching JS `Number(v.toFixed(2))`).
    let clean = if rounded.abs() < 1e-9 { 0.0 } else { rounded };
    let s = format!("{clean:.2}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

pub fn rgb_to_hsl_token(rgb: RgbColor) -> String {
    let r = rgb.red / 255.0;
    let g = rgb.green / 255.0;
    let b = rgb.blue / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let lightness = (max + min) / 2.0;
    let mut hue = 0.0;
    let mut saturation = 0.0;

    if delta > 0.0 {
        saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
        if (max - r).abs() < f64::EPSILON {
            hue = 60.0 * (((g - b) / delta) % 6.0);
        } else if (max - g).abs() < f64::EPSILON {
            hue = 60.0 * (((b - r) / delta) + 2.0);
        } else {
            hue = 60.0 * (((r - g) / delta) + 4.0);
        }
    }

    if hue < 0.0 {
        hue += 360.0;
    }

    format!(
        "{} {}% {}%",
        format_number_2dp(hue),
        format_number_2dp(saturation * 100.0),
        format_number_2dp(lightness * 100.0)
    )
}

fn linearize_channel(channel_0_to_1: f64) -> f64 {
    if channel_0_to_1 <= 0.03928 {
        channel_0_to_1 / 12.92
    } else {
        ((channel_0_to_1 + 0.055) / 1.055).powf(2.4)
    }
}

pub fn relative_luminance_rgb(rgb: RgbColor) -> f64 {
    0.2126 * linearize_channel(rgb.red / 255.0)
        + 0.7152 * linearize_channel(rgb.green / 255.0)
        + 0.0722 * linearize_channel(rgb.blue / 255.0)
}

pub fn contrast_ratio_rgb(first: RgbColor, second: RgbColor) -> f64 {
    get_contrast_ratio(relative_luminance_rgb(first), relative_luminance_rgb(second))
}

/// WCAG contrast ratio (`domain/colorContrast.ts:getContrastRatio`).
pub fn get_contrast_ratio(foreground_luminance: f64, background_luminance: f64) -> f64 {
    let lighter = foreground_luminance.max(background_luminance);
    let darker = foreground_luminance.min(background_luminance);
    (lighter + 0.05) / (darker + 0.05)
}

/// WCAG relative luminance of an HSL token (`domain/colorContrast.ts:getHslTokenRelativeLuminance`).
pub fn get_hsl_token_relative_luminance(value: &str) -> Option<f64> {
    let parsed = parse_hsl_token(value)?;
    let s = parsed.saturation / 100.0;
    let l = parsed.lightness / 100.0;
    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = parsed.hue / 60.0;
        let x = chroma * (1.0 - ((hp % 2.0) - 1.0).abs());
        let (rr, gg, bb) = if hp < 1.0 {
            (chroma, x, 0.0)
        } else if hp < 2.0 {
            (x, chroma, 0.0)
        } else if hp < 3.0 {
            (0.0, chroma, x)
        } else if hp < 4.0 {
            (0.0, x, chroma)
        } else if hp < 5.0 {
            (x, 0.0, chroma)
        } else {
            (chroma, 0.0, x)
        };
        let m = l - chroma / 2.0;
        (rr + m, gg + m, bb + m)
    };
    Some(
        0.2126 * linearize_channel(r)
            + 0.7152 * linearize_channel(g)
            + 0.0722 * linearize_channel(b),
    )
}

/// Resolve `"0 0% 100%"` or `"0 0% 0%"` for maximum contrast against `background_hsl`.
pub fn resolve_readable_foreground_for_hsl<'a>(background_hsl: &str, fallback: &'a str) -> &'a str {
    let Some(bg_lum) = get_hsl_token_relative_luminance(background_hsl) else {
        return fallback;
    };
    let black_contrast = get_contrast_ratio(0.0, bg_lum);
    let white_contrast = get_contrast_ratio(1.0, bg_lum);
    if white_contrast >= black_contrast {
        "0 0% 100%"
    } else {
        "0 0% 0%"
    }
}

fn readable_foreground_rgb(background: RgbColor, preferred: Option<RgbColor>) -> RgbColor {
    if let Some(pref) = preferred {
        if contrast_ratio_rgb(pref, background) >= SAFE_TEXT_CONTRAST {
            return pref;
        }
    }
    if contrast_ratio_rgb(WHITE_RGB, background) >= contrast_ratio_rgb(BLACK_RGB, background) {
        WHITE_RGB
    } else {
        BLACK_RGB
    }
}

fn minimum_contrast_ratio(foreground: RgbColor, backgrounds: &[RgbColor]) -> f64 {
    backgrounds
        .iter()
        .map(|bg| contrast_ratio_rgb(foreground, *bg))
        .fold(f64::INFINITY, f64::min)
}

fn ensure_readable_rgb(
    preferred: RgbColor,
    backgrounds: &[RgbColor],
    fallback_candidates: &[RgbColor],
) -> RgbColor {
    if minimum_contrast_ratio(preferred, backgrounds) >= SAFE_TEXT_CONTRAST {
        return preferred;
    }
    let fallback = fallback_candidates
        .iter()
        .copied()
        .max_by(|a, b| {
            minimum_contrast_ratio(*a, backgrounds)
                .partial_cmp(&minimum_contrast_ratio(*b, backgrounds))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(WHITE_RGB);

    for step in 1..=100 {
        let candidate = mix_rgb(fallback, preferred, step as f64 / 100.0);
        if minimum_contrast_ratio(candidate, backgrounds) >= SAFE_TEXT_CONTRAST {
            return candidate;
        }
    }
    fallback
}

fn keep_surface_readable_by(
    preferred_surface: RgbColor,
    background: RgbColor,
    foreground: RgbColor,
) -> RgbColor {
    if contrast_ratio_rgb(foreground, preferred_surface) >= SAFE_TEXT_CONTRAST {
        return preferred_surface;
    }
    for step in 1..=100 {
        let candidate = mix_rgb(background, preferred_surface, step as f64 / 100.0);
        if contrast_ratio_rgb(foreground, candidate) >= SAFE_TEXT_CONTRAST {
            return candidate;
        }
    }
    background
}

/// Resolved RGB values for `buildTerminalSidePanelCssVars` (usable directly by GPUI or CSS).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerminalSidePanelRgbTokens {
    pub background: RgbColor,
    pub foreground: RgbColor,
    pub primary: RgbColor,
    pub primary_foreground: RgbColor,
    pub secondary: RgbColor,
    pub secondary_foreground: RgbColor,
    pub muted: RgbColor,
    pub muted_foreground: RgbColor,
    pub accent: RgbColor,
    pub accent_foreground: RgbColor,
    pub destructive: RgbColor,
    pub destructive_foreground: RgbColor,
    pub border: RgbColor,
}

/// Compute contrast-safe side-panel RGB tokens matching `buildTerminalSidePanelCssVars`.
pub fn build_terminal_side_panel_rgb_tokens(theme: &TerminalTheme) -> TerminalSidePanelRgbTokens {
    let background_rgb = parse_hex_rgb(&theme.colors.background).unwrap_or(BLACK_RGB);
    let preferred_fg = parse_hex_rgb(&theme.colors.foreground).unwrap_or(WHITE_RGB);
    let foreground_rgb = readable_foreground_rgb(background_rgb, Some(preferred_fg));
    let preferred_cursor = parse_hex_rgb(&theme.colors.cursor).unwrap_or(foreground_rgb);
    let preferred_red = parse_hex_rgb(&theme.colors.red).unwrap_or(RgbColor {
        red: 220.0,
        green: 38.0,
        blue: 38.0,
    });
    let cursor_rgb = ensure_readable_rgb(
        preferred_cursor,
        &[background_rgb],
        &[foreground_rgb, BLACK_RGB, WHITE_RGB],
    );
    let red_rgb = ensure_readable_rgb(
        preferred_red,
        &[background_rgb],
        &[foreground_rgb, BLACK_RGB, WHITE_RGB],
    );
    let secondary_rgb = keep_surface_readable_by(
        mix_rgb(foreground_rgb, background_rgb, 0.12),
        background_rgb,
        foreground_rgb,
    );
    let muted_rgb = keep_surface_readable_by(
        mix_rgb(foreground_rgb, background_rgb, 0.08),
        background_rgb,
        foreground_rgb,
    );
    let preferred_muted_fg = mix_rgb(foreground_rgb, background_rgb, 0.58);
    let muted_fg_rgb = ensure_readable_rgb(
        preferred_muted_fg,
        &[background_rgb, muted_rgb],
        &[foreground_rgb, BLACK_RGB, WHITE_RGB],
    );
    let secondary_fg_rgb =
        ensure_readable_rgb(foreground_rgb, &[secondary_rgb], &[BLACK_RGB, WHITE_RGB]);
    let accent_rgb = mix_rgb(foreground_rgb, background_rgb, 0.16);
    let border_rgb = mix_rgb(foreground_rgb, background_rgb, 0.12);
    let accent_fg_rgb = readable_foreground_rgb(accent_rgb, Some(foreground_rgb));
    let primary_fg_rgb = readable_foreground_rgb(cursor_rgb, None);
    let destructive_fg_rgb = readable_foreground_rgb(red_rgb, None);

    TerminalSidePanelRgbTokens {
        background: background_rgb,
        foreground: foreground_rgb,
        primary: cursor_rgb,
        primary_foreground: primary_fg_rgb,
        secondary: secondary_rgb,
        secondary_foreground: secondary_fg_rgb,
        muted: muted_rgb,
        muted_foreground: muted_fg_rgb,
        accent: accent_rgb,
        accent_foreground: accent_fg_rgb,
        destructive: red_rgb,
        destructive_foreground: destructive_fg_rgb,
        border: border_rgb,
    }
}

/// Verbatim port of `buildTerminalSidePanelCssVars` (`infrastructure/theme/terminalAppearanceTokens.ts`).
pub fn build_terminal_side_panel_css_vars(theme: &TerminalTheme) -> TerminalSidePanelCssVars {
    let t = build_terminal_side_panel_rgb_tokens(theme);
    let background = rgb_to_hsl_token(t.background);
    let foreground = rgb_to_hsl_token(t.foreground);
    let primary = rgb_to_hsl_token(t.primary);
    let border = rgb_to_hsl_token(t.border);

    let mut map = BTreeMap::new();
    map.insert("--background", background.clone());
    map.insert("--foreground", foreground.clone());
    map.insert("--card", background.clone());
    map.insert("--card-foreground", foreground.clone());
    map.insert("--popover", background);
    map.insert("--popover-foreground", foreground);
    map.insert("--primary", primary.clone());
    map.insert("--primary-foreground", rgb_to_hsl_token(t.primary_foreground));
    map.insert("--secondary", rgb_to_hsl_token(t.secondary));
    map.insert("--secondary-foreground", rgb_to_hsl_token(t.secondary_foreground));
    map.insert("--muted", rgb_to_hsl_token(t.muted));
    map.insert("--muted-foreground", rgb_to_hsl_token(t.muted_foreground));
    map.insert("--accent", rgb_to_hsl_token(t.accent));
    map.insert("--accent-foreground", rgb_to_hsl_token(t.accent_foreground));
    map.insert("--destructive", rgb_to_hsl_token(t.destructive));
    map.insert(
        "--destructive-foreground",
        rgb_to_hsl_token(t.destructive_foreground),
    );
    map.insert("--border", border.clone());
    map.insert("--input", border);
    map.insert("--ring", primary);
    map
}

/// Verbatim port of `buildTerminalAppearanceCssVars` (`infrastructure/theme/terminalAppearanceTokens.ts`).
pub fn build_terminal_appearance_css_vars(theme: &TerminalTheme) -> TerminalAppearanceCssVars {
    let bg = theme.colors.background.as_str();
    let fg = theme.colors.foreground.as_str();
    let cursor = theme.colors.cursor.as_str();

    let muted = color_mix(fg, bg, 58);
    let hover = color_mix(fg, bg, 12);
    let active = color_mix(fg, bg, 16);
    let border = color_mix(fg, bg, 12);
    let panel_muted = color_mix(fg, bg, 58);
    let panel_hover = color_mix(fg, bg, 12);
    let panel_active = color_mix(fg, bg, 16);
    let panel_border = color_mix(fg, bg, 12);
    let host_muted = color_mix(fg, bg, 55);
    let host_separator = color_mix(fg, bg, 10);
    let host_hover = color_mix(fg, bg, 8);
    let host_active = color_mix(fg, bg, 14);
    let host_drop = color_mix(fg, bg, 20);
    let host_folder = color_mix(fg, bg, 75);
    let toolbar_btn = color_mix(bg, fg, 12);
    let toolbar_btn_hover = color_mix(bg, fg, 22);
    let toolbar_btn_active = color_mix(cursor, bg, 22);

    let mut vars = BTreeMap::new();
    vars.insert("--nc-term-bg", bg.to_string());
    vars.insert("--nc-term-fg", fg.to_string());
    vars.insert("--nc-term-cursor", cursor.to_string());
    vars.insert("--nc-term-border", border);
    vars.insert("--nc-term-muted", muted.clone());
    vars.insert("--nc-term-hover", hover.clone());
    vars.insert("--nc-term-active", active);
    vars.insert("--nc-term-panel-bg", bg.to_string());
    vars.insert("--nc-term-panel-fg", fg.to_string());
    vars.insert("--nc-term-panel-muted", panel_muted);
    vars.insert("--nc-term-panel-border", panel_border);
    vars.insert("--nc-term-panel-hover", panel_hover);
    vars.insert("--nc-term-panel-active", panel_active);
    vars.insert("--nc-term-host-tree-bg", bg.to_string());
    vars.insert("--nc-term-host-tree-fg", fg.to_string());
    vars.insert("--nc-term-host-tree-muted", host_muted);
    vars.insert("--nc-term-host-tree-separator", host_separator);
    vars.insert("--nc-term-host-tree-hover-bg", host_hover);
    vars.insert("--nc-term-host-tree-active-bg", host_active);
    vars.insert("--nc-term-host-tree-drop-bg", host_drop);
    vars.insert("--nc-term-host-tree-folder-fg", host_folder);
    vars.insert("--nc-term-tabs-bg", hover);
    vars.insert("--nc-term-tabs-fg", fg.to_string());
    vars.insert("--nc-term-tabs-muted", muted);
    vars.insert("--nc-term-tabs-active-bg", bg.to_string());
    vars.insert("--nc-term-tabs-accent", cursor.to_string());
    vars.insert("--nc-term-toolbar-btn", toolbar_btn);
    vars.insert("--nc-term-toolbar-btn-hover", toolbar_btn_hover);
    vars.insert("--nc-term-toolbar-btn-active", toolbar_btn_active);
    vars
}

/// Host tree theme colors (`infrastructure/theme/terminalAppearanceTokens.ts:HostTreeThemeColors`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostTreeThemeColors {
    pub term_bg: String,
    pub term_fg: String,
    pub muted_fg: String,
    pub separator: String,
    pub row_hover_bg: String,
    pub row_active_bg: String,
    pub row_drop_bg: String,
    pub folder_fg: String,
}

/// Side panel chrome theme (`infrastructure/theme/terminalAppearanceTokens.ts:SidePanelChromeTheme`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidePanelChromeTheme {
    pub term_bg: String,
    pub term_fg: String,
    pub muted_fg: String,
    pub separator: String,
    pub accent: String,
}

pub fn build_side_panel_chrome_theme_from_terminal_theme(
    theme: &TerminalTheme,
) -> SidePanelChromeTheme {
    let bg = theme.colors.background.as_str();
    let fg = theme.colors.foreground.as_str();
    SidePanelChromeTheme {
        term_bg: bg.to_string(),
        term_fg: fg.to_string(),
        muted_fg: color_mix(fg, bg, 58),
        separator: color_mix(fg, bg, 12),
        accent: theme.colors.cursor.clone(),
    }
}

pub fn build_host_tree_theme_from_terminal_theme(theme: &TerminalTheme) -> HostTreeThemeColors {
    let bg = theme.colors.background.as_str();
    let fg = theme.colors.foreground.as_str();
    HostTreeThemeColors {
        term_bg: bg.to_string(),
        term_fg: fg.to_string(),
        muted_fg: color_mix(fg, bg, 55),
        separator: color_mix(fg, bg, 10),
        row_hover_bg: color_mix(fg, bg, 8),
        row_active_bg: color_mix(fg, bg, 14),
        row_drop_bg: color_mix(fg, bg, 20),
        folder_fg: color_mix(fg, bg, 75),
    }
}

/// Pure-Rust representation of `infrastructure/theme/terminalAppearanceVars.ts` target state
/// so injection/clear behavior is testable without a DOM.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalAppearanceVarStore {
    pub root_vars: TerminalAppearanceCssVars,
    pub root_theme_id: Option<String>,
    pub layer_chrome_vars: TerminalAppearanceCssVars,
    pub layer_chrome_theme_id: Option<String>,
    pub pane_vars: BTreeMap<String, BTreeMap<&'static str, String>>,
}

impl TerminalAppearanceVarStore {
    fn apply_vars_if_changed(
        target: &mut TerminalAppearanceCssVars,
        vars: &TerminalAppearanceCssVars,
    ) -> usize {
        let mut changed = 0usize;
        for &key in TERMINAL_APPEARANCE_VAR_KEYS {
            if let Some(value) = vars.get(key) {
                if target.get(key) != Some(value) {
                    target.insert(key, value.clone());
                    changed += 1;
                }
            }
        }
        changed
    }

    pub fn inject_terminal_appearance_vars(
        &mut self,
        theme: &TerminalTheme,
        include_chrome_surfaces: bool,
    ) -> usize {
        let vars = build_terminal_appearance_css_vars(theme);
        let mut changed = Self::apply_vars_if_changed(&mut self.root_vars, &vars);
        self.root_theme_id = Some(theme.id.clone());
        if include_chrome_surfaces {
            changed += Self::apply_vars_if_changed(&mut self.layer_chrome_vars, &vars);
            self.layer_chrome_theme_id = Some(theme.id.clone());
        }
        changed
    }

    pub fn inject_terminal_layer_chrome_surface_vars(&mut self, theme: &TerminalTheme) -> usize {
        let vars = build_terminal_appearance_css_vars(theme);
        let changed = Self::apply_vars_if_changed(&mut self.layer_chrome_vars, &vars);
        self.layer_chrome_theme_id = Some(theme.id.clone());
        changed
    }

    pub fn clear_terminal_layer_chrome_surface_vars(&mut self) {
        self.layer_chrome_vars.clear();
        self.layer_chrome_theme_id = None;
    }

    pub fn inject_terminal_pane_appearance_vars(&mut self, session_id: &str, theme: &TerminalTheme) {
        let vars = build_terminal_appearance_css_vars(theme);
        let mut pane = BTreeMap::new();
        for key in [
            "--nc-term-bg",
            "--nc-term-fg",
            "--nc-term-border",
            "--nc-term-toolbar-btn",
            "--nc-term-toolbar-btn-hover",
            "--nc-term-toolbar-btn-active",
        ] {
            if let Some(val) = vars.get(key) {
                pane.insert(key, val.clone());
            }
        }
        // Legacy aliases consumed by Terminal.tsx toolbar styles.
        if let Some(val) = vars.get("--nc-term-bg") {
            pane.insert("--terminal-preview-bg", val.clone());
        }
        if let Some(val) = vars.get("--nc-term-fg") {
            pane.insert("--terminal-preview-fg", val.clone());
        }
        if let Some(val) = vars.get("--nc-term-border") {
            pane.insert("--terminal-preview-border", val.clone());
        }
        if let Some(val) = vars.get("--nc-term-toolbar-btn") {
            pane.insert("--terminal-preview-toolbar-btn", val.clone());
        }
        if let Some(val) = vars.get("--nc-term-toolbar-btn-hover") {
            pane.insert("--terminal-preview-toolbar-btn-hover", val.clone());
        }
        if let Some(val) = vars.get("--nc-term-toolbar-btn-active") {
            pane.insert("--terminal-preview-toolbar-btn-active", val.clone());
        }
        self.pane_vars.insert(session_id.to_string(), pane);
    }
}

/// Official side-panel CSS variable aliases (`infrastructure/theme/terminalAppearanceTokens.ts:341-350`).
pub const TERMINAL_APPEARANCE_SIDE_PANEL_STYLE: &[(&str, &str)] = &[
    ("--terminal-sidepanel-bg", "var(--nc-term-panel-bg, var(--background))"),
    ("--terminal-sidepanel-fg", "var(--nc-term-panel-fg, var(--foreground))"),
    ("--terminal-sidepanel-accent", "var(--nc-term-cursor, var(--accent))"),
    ("--terminal-sidepanel-muted", "var(--nc-term-panel-muted, var(--muted-foreground))"),
    ("--terminal-sidepanel-border", "var(--nc-term-panel-border, var(--border))"),
];

/// Official theme-panel CSS variable aliases (`infrastructure/theme/terminalAppearanceTokens.ts:352-359`).
pub const TERMINAL_APPEARANCE_THEME_PANEL_VARS: &[(&str, &str)] = &[
    ("--terminal-panel-bg", "var(--nc-term-panel-bg, var(--background))"),
    ("--terminal-panel-fg", "var(--nc-term-panel-fg, var(--foreground))"),
    ("--terminal-panel-muted", "var(--nc-term-panel-muted, var(--muted-foreground))"),
    ("--terminal-panel-border", "var(--nc-term-panel-border, var(--border))"),
    ("--terminal-panel-hover", "var(--nc-term-panel-hover, var(--accent))"),
    ("--terminal-panel-active", "var(--nc-term-panel-active, var(--accent))"),
];

/// Convert `#rrggbb` to official HSL token string (`domain/colorContrast.ts:hexToHslToken`).
pub fn hex_to_hsl_token(hex: &str) -> String {
    let Some(rgb) = parse_hex_rgb(hex) else {
        return "0 0% 0%".to_string();
    };
    let r = rgb.red / 255.0;
    let g = rgb.green / 255.0;
    let b = rgb.blue / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let mut h = 0.0;
    let mut s = 0.0;
    let l = (max + min) / 2.0;

    if (max - min).abs() > f64::EPSILON {
        let d = max - min;
        s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        if (max - r).abs() < f64::EPSILON {
            h = ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0;
        } else if (max - g).abs() < f64::EPSILON {
            h = ((b - r) / d + 2.0) / 6.0;
        } else {
            h = ((r - g) / d + 4.0) / 6.0;
        }
    }

    let round1 = |v: f64| {
        let r = (v * 10.0).round() / 10.0;
        let clean = if r.abs() < 1e-9 { 0.0 } else { r };
        let s = format!("{clean:.1}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    format!(
        "{} {}% {}%",
        round1(h * 360.0),
        round1(s * 100.0),
        round1(l * 100.0)
    )
}

/// Adjust HSL token lightness by `delta` percentage points (`domain/colorContrast.ts:adjustLightnessToken`).
pub fn adjust_lightness_token(hsl: &str, delta: f64) -> String {
    let parts: Vec<&str> = hsl.split_whitespace().collect();
    if parts.len() != 3 {
        return hsl.to_string();
    }
    let l: f64 = parts[2].trim_end_matches('%').parse().unwrap_or(0.0);
    let new_l = (l + delta).clamp(0.0, 100.0);
    let rounded = (new_l * 10.0).round() / 10.0;
    let s = format!("{rounded:.1}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    format!("{} {} {}%", parts[0], parts[1], trimmed)
}

/// Scale HSL token saturation by `factor` (`domain/colorContrast.ts:adjustSaturationToken`).
pub fn adjust_saturation_token(hsl: &str, factor: f64) -> String {
    let parts: Vec<&str> = hsl.split_whitespace().collect();
    if parts.len() != 3 {
        return hsl.to_string();
    }
    let s_val: f64 = parts[1].trim_end_matches('%').parse().unwrap_or(0.0);
    let new_s = (s_val * factor).clamp(0.0, 100.0);
    let rounded = (new_s * 10.0).round() / 10.0;
    let s = format!("{rounded:.1}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    format!("{} {}% {}", parts[0], trimmed, parts[2])
}

/// All 14 CSS variables managed by `application/app/topTabsChromeTheme.ts`.
pub const TOP_TABS_THEME_PROPERTIES: &[&str] = &[
    "--top-tabs-bg",
    "--top-tabs-fg",
    "--top-tabs-muted",
    "--top-tabs-active-bg",
    "--top-tabs-accent",
    "--background",
    "--foreground",
    "--accent",
    "--accent-foreground",
    "--primary",
    "--primary-foreground",
    "--secondary",
    "--border",
    "--muted-foreground",
];

/// Derived top-tabs chrome theme vars (`application/app/topTabsChromeTheme.ts:applyTopTabsChromeThemeVars`).
pub fn build_top_tabs_chrome_theme_vars(theme: &TerminalTheme) -> BTreeMap<&'static str, String> {
    let bg = hex_to_hsl_token(&theme.colors.background);
    let fg = hex_to_hsl_token(&theme.colors.foreground);
    let accent = hex_to_hsl_token(&theme.colors.cursor);
    let accent_fg = resolve_readable_foreground_for_hsl(&accent, "0 0% 100%").to_string();
    let is_dark = theme.is_dark();
    let secondary = adjust_lightness_token(&bg, if is_dark { 6.0 } else { -5.0 });
    let border = adjust_lightness_token(&bg, if is_dark { 12.0 } else { -10.0 });
    let muted_fg = adjust_saturation_token(
        &adjust_lightness_token(&fg, if is_dark { -20.0 } else { 20.0 }),
        0.5,
    );

    let mut vars = BTreeMap::new();
    vars.insert("--background", bg);
    vars.insert("--foreground", fg);
    vars.insert("--accent", accent.clone());
    vars.insert("--accent-foreground", accent_fg.clone());
    vars.insert("--primary", accent);
    vars.insert("--primary-foreground", accent_fg);
    vars.insert("--secondary", secondary);
    vars.insert("--border", border);
    vars.insert("--muted-foreground", muted_fg);
    vars.insert("--top-tabs-bg", "hsl(var(--secondary))".to_string());
    vars.insert("--top-tabs-fg", "hsl(var(--foreground))".to_string());
    vars.insert("--top-tabs-muted", "hsl(var(--muted-foreground))".to_string());
    vars.insert("--top-tabs-active-bg", "hsl(var(--background))".to_string());
    vars.insert("--top-tabs-accent", "hsl(var(--accent))".to_string());
    vars
}

/// Pure-Rust state tracker mirroring `application/app/topTabsChromeTheme.ts`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopTabsChromeThemeStore {
    pub applied: bool,
    pub vars: BTreeMap<&'static str, String>,
}

impl TopTabsChromeThemeStore {
    pub fn apply(&mut self, theme: &TerminalTheme) {
        self.vars = build_top_tabs_chrome_theme_vars(theme);
        self.applied = true;
    }

    pub fn clear(&mut self) {
        if !self.applied {
            return;
        }
        self.vars.clear();
        self.applied = false;
    }
}

/// Official `:root` active chrome CSS generator (`application/state/useActiveChromeTheme.ts:43-71`).
pub fn build_chrome_css(theme: &TerminalTheme) -> String {
    let bg = hex_to_hsl_token(&theme.colors.background);
    let fg = hex_to_hsl_token(&theme.colors.foreground);
    let cursor = hex_to_hsl_token(&theme.colors.cursor);
    let is_dark = theme.is_dark();
    let card = adjust_lightness_token(&bg, if is_dark { 4.0 } else { -3.0 });
    let secondary = adjust_lightness_token(&bg, if is_dark { 6.0 } else { -5.0 });
    let muted = adjust_lightness_token(&bg, if is_dark { 10.0 } else { -8.0 });
    let muted_fg = adjust_saturation_token(
        &adjust_lightness_token(&fg, if is_dark { -20.0 } else { 20.0 }),
        0.5,
    );
    let border = adjust_lightness_token(&bg, if is_dark { 12.0 } else { -10.0 });
    let primary_fg = resolve_readable_foreground_for_hsl(&cursor, "0 0% 100%");

    let pairs = [
        ("background", bg.as_str()),
        ("foreground", fg.as_str()),
        ("card", card.as_str()),
        ("card-foreground", fg.as_str()),
        ("popover", card.as_str()),
        ("popover-foreground", fg.as_str()),
        ("primary", cursor.as_str()),
        ("primary-foreground", primary_fg),
        ("secondary", secondary.as_str()),
        ("secondary-foreground", fg.as_str()),
        ("muted", muted.as_str()),
        ("muted-foreground", muted_fg.as_str()),
        ("accent", cursor.as_str()),
        ("accent-foreground", primary_fg),
        ("destructive", "0 70% 50%"),
        ("destructive-foreground", "0 0% 100%"),
        ("border", border.as_str()),
        ("input", border.as_str()),
        ("ring", cursor.as_str()),
    ];

    let rules: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("--{k}: {v} !important"))
        .collect();
    format!(
        ":root {{ {}; }}\n:root[data-active-chrome-theme] [data-agent-badge] {{ border-color: hsl(var(--primary) / 0.2) !important; background-color: hsl(var(--primary) / 0.1) !important; }}",
        rules.join("; ")
    )
}

/// 256-entry LRU cache mirroring `application/state/useActiveChromeTheme.ts:73-117`.
pub const CHROME_THEME_CSS_CACHE_MAX_ENTRIES: usize = 256;

#[derive(Debug, Clone)]
pub struct ChromeThemeCache<T> {
    entries: Vec<(String, T)>,
}
impl<T> Default for ChromeThemeCache<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}
pub type ChromeThemeCssCache = ChromeThemeCache<String>;
impl ChromeThemeCache<String> {
    pub fn prewarm(&mut self, themes: &[TerminalTheme]) {
        for theme in themes {
            self.get_or_build(theme);
        }
    }
    pub fn get_or_build(&mut self, theme: &TerminalTheme) -> String {
        self.get_or_insert(theme, build_chrome_css)
    }
}

impl<T: Clone> ChromeThemeCache<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn get_or_insert(
        &mut self,
        theme: &TerminalTheme,
        make: impl FnOnce(&TerminalTheme) -> T,
    ) -> T {
        let key = super::sync::theme_fingerprint(theme);
        let value = if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos).1
        } else {
            make(theme)
        };
        self.entries.push((key, value.clone()));
        if self.entries.len() > CHROME_THEME_CSS_CACHE_MAX_ENTRIES {
            self.entries.remove(0);
        }
        value
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
