use super::*;

/// Static compile-time terminal theme definition.
#[derive(Debug, Clone, Copy)]
pub struct TerminalThemeSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub is_dark: bool,
    pub background: &'static str,
    pub foreground: &'static str,
    pub foreground_intense: Option<&'static str>,
    pub cursor: &'static str,
    pub selection: &'static str,
    pub ansi: [&'static str; 16],
}

/// Runtime serializable terminal theme matching Netcatty's `TerminalTheme` schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTheme {
    pub id: String,
    pub name: String,
    pub is_dark: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_custom: Option<bool>,
    pub background: String,
    pub foreground: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground_intense: Option<String>,
    pub cursor: String,
    pub selection: String,
    /// 0..7 normal ANSI colors, 8..15 bright ANSI colors.
    pub ansi: [String; 16],
}

impl From<&TerminalThemeSpec> for TerminalTheme {
    fn from(spec: &TerminalThemeSpec) -> Self {
        Self {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            is_dark: spec.is_dark,
            is_custom: None,
            background: spec.background.to_string(),
            foreground: spec.foreground.to_string(),
            foreground_intense: spec.foreground_intense.map(str::to_string),
            cursor: spec.cursor.to_string(),
            selection: spec.selection.to_string(),
            ansi: spec.ansi.map(str::to_string),
        }
    }
}

/// Pre-parsed color palette for fast per-frame GPUI terminal rendering.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct TerminalPalette {
    pub background: Hsla,
    pub foreground: Hsla,
    pub foreground_intense: Hsla,
    pub cursor: Hsla,
    pub selection: Hsla,
    pub cursor_line:Hsla,
    pub timestamp: Hsla,
    pub ansi: [Hsla; 16],
    pub is_dark: bool,
}

impl TerminalPalette {
    /// xterm WebGL retains half the ANSI cell background under a selection.
    pub(crate) fn selected_background(&self, ansi: Option<Hsla>) -> Hsla {
        ansi.map_or(self.selection, |bg| mix_srgb_hsla(self.selection, bg, 128. / 255.))
    }
}

/// Derived terminal chrome tokens matching `infrastructure/theme/terminalAppearanceTokens.ts`.
#[derive(Debug, Clone, Copy)]
pub struct TerminalChromeColors {
    pub surface_bg: Hsla,
    pub surface_fg: Hsla,
    pub muted_fg: Hsla,
    pub border: Hsla,
    pub topbar_bg: Hsla,
    pub toolbar_btn_hover: Hsla,
    pub toolbar_btn_active: Hsla,
    pub side_panel_bg: Hsla,
    pub side_panel_border: Hsla,
    pub host_tree_bg: Hsla,
    pub host_tree_hover: Hsla,
    pub host_tree_active: Hsla,
    pub accent: Hsla,
    pub status_connected: Hsla,
    pub status_connecting: Hsla,
    pub status_disconnected: Hsla,
}

/// Exact sRGB-mixed surface tokens ported verbatim from
/// `infrastructure/theme/terminalAppearanceTokens.ts:buildTerminalAppearanceCssVars`
/// covering terminal canvas, toolbar, compose bar, search bar, top tabs, side panel, and host tree.
#[derive(Debug, Clone, Copy)]
pub struct TerminalSurfaceColors {
    pub term_bg: Hsla,
    pub term_fg: Hsla,
    pub term_cursor: Hsla,
    pub term_border: Hsla,
    pub term_muted: Hsla,
    pub term_hover: Hsla,
    pub term_active: Hsla,
    pub panel_bg: Hsla,
    pub panel_fg: Hsla,
    pub panel_muted: Hsla,
    pub panel_border: Hsla,
    pub panel_hover: Hsla,
    pub panel_active: Hsla,
    pub host_tree_bg: Hsla,
    pub host_tree_fg: Hsla,
    pub host_tree_muted: Hsla,
    pub host_tree_separator: Hsla,
    pub host_tree_hover_bg: Hsla,
    pub host_tree_active_bg: Hsla,
    pub host_tree_drop_bg: Hsla,
    pub host_tree_folder_fg: Hsla,
    pub tabs_bg: Hsla,
    pub tabs_fg: Hsla,
    pub tabs_muted: Hsla,
    pub tabs_active_bg: Hsla,
    pub tabs_accent: Hsla,
    pub toolbar_btn: Hsla,
    pub toolbar_btn_hover: Hsla,
    pub toolbar_btn_active: Hsla,
    pub compose_bg: Hsla,
    pub compose_fg: Hsla,
    pub compose_muted: Hsla,
    pub compose_border: Hsla,
    pub compose_input_bg: Hsla,
    pub search_bg: Hsla,
    pub search_fg: Hsla,
    pub search_muted: Hsla,
    pub search_border: Hsla,
    pub search_input_bg: Hsla,
}

/// Mix two colors in sRGB space, mirroring CSS `color-mix(in srgb, fg pct%, bg)`.
pub fn mix_srgb_hsla(fg: Hsla, bg: Hsla, fg_ratio: f32) -> Hsla {
    let t = fg_ratio.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let f: Rgba = fg.into();
    let b: Rgba = bg.into();
    // CSS interpolates premultiplied sRGB channels, including custom terminal palettes.
    let fa = f.a * t;
    let ba = b.a * inv;
    let alpha = fa + ba;
    if alpha == 0.0 {
        return Rgba {r:0.,g:0.,b:0.,a:0.}.into();
    }
    Rgba {
        r: (f.r * fa + b.r * ba) / alpha,
        g: (f.g * fa + b.g * ba) / alpha,
        b: (f.b * fa + b.b * ba) / alpha,
        a: alpha,
    }
    .into()
}

/// Opaque, theme-derived row color from domain/cursorLineHighlight.ts.
pub(super) fn cursor_line_color(background: &str, foreground: &str, selection: &str) -> Hsla {
    use netcatty_domain::appearance::{
        contrast_ratio_rgb, mix_rgb, parse_hex_rgb, RgbColor, BLACK_RGB, WHITE_RGB,
    };
    let bg = parse_hex_rgb(background).unwrap_or(RgbColor {
        red: 13.,
        green: 17.,
        blue: 23.,
    });
    let fallback = if bg.red * 0.299 + bg.green * 0.587 + bg.blue * 0.114 >= 128. {
        BLACK_RGB
    } else {
        WHITE_RGB
    };
    let fg = parse_hex_rgb(foreground).unwrap_or(fallback);
    let overlay = parse_hex_rgb(selection).unwrap_or(fg);
    let color = |v: RgbColor| hex_rgb((v.red as u32) << 16 | (v.green as u32) << 8 | v.blue as u32);
    let mut best = bg;
    let mut contrast = contrast_ratio_rgb(bg, fg);
    for (accent, amount) in [(overlay, 0.55), (BLACK_RGB, 1.), (WHITE_RGB, 1.)] {
        for step in (0..=20).rev() {
            let mixed = mix_rgb(accent, bg, amount * f64::from(step) / 20.);
            let mixed = RgbColor {
                red: mixed.red.round(),
                green: mixed.green.round(),
                blue: mixed.blue.round(),
            };
            let ratio = contrast_ratio_rgb(mixed, fg);
            if step > 0 && ratio >= 4.5 {
                return color(mixed);
            }
            if ratio > contrast {
                best = mixed;
                contrast = ratio;
            }
        }
    }
    color(best)
}

#[cfg(test)]
#[test]
pub(super) fn cursor_row_color_preserves_the_original_blend_and_foreground_contrast() {
    assert_eq!(
        cursor_line_color("#0d1117", "#c9d1d9", "#264f78"),
        hex_rgb(0x1b334c)
    );
    assert_eq!(
        cursor_line_color("#000", "#fff", "#88888888"),
        hex_rgb(0x4b4b4b)
    );
    assert_eq!(
        cursor_line_color("#0d1117", "#c9d1d9", "invalid"),
        cursor_line_color("#0d1117", "#c9d1d9", "#c9d1d9")
    );
}

impl TerminalTheme {
    /// Convert hex strings into pre-parsed `Hsla` colors.
    pub fn palette(&self) -> TerminalPalette {
        let background = parse_hex_hsla(&self.background).unwrap_or_else(|| hex_rgb(0x0d1117));
        let foreground = parse_hex_hsla(&self.foreground).unwrap_or_else(|| hex_rgb(0xc9d1d9));
        let foreground_intense = self
            .foreground_intense
            .as_deref()
            .and_then(parse_hex_hsla)
            .unwrap_or(foreground);
        let cursor = parse_hex_hsla(&self.cursor).unwrap_or(foreground);
        // xterm ThemeService blends translucent themes against the terminal
        // background, keeping opaque selection colors intact for WebGL.
        let mut selection = parse_hex_hsla(&self.selection).unwrap_or_else(|| hex_rgb(0x264f78));
        if selection.a < 1. {
            let alpha = selection.a;
            selection.a = 1.;
            selection = mix_srgb_hsla(selection, background, alpha);
        }
        let mut ansi = [foreground; 16];
        for (idx, hex) in self.ansi.iter().enumerate() {
            ansi[idx] = parse_hex_hsla(hex).unwrap_or(foreground);
        }
        let timestamp = [14, 11, 13].iter()
            .find_map(|&i| parse_hex_hsla(&self.ansi[i]))
            .unwrap_or(foreground);
        TerminalPalette {
            timestamp,
            cursor_line:cursor_line_color(&self.background,&self.foreground,&self.selection),
            background,
            foreground,
            foreground_intense,
            cursor,
            selection,
            ansi,
            is_dark: self.is_dark,
        }
    }

    /// Derive exact sRGB-mixed surface tokens matching `buildTerminalAppearanceCssVars`.
    pub fn surface_colors(&self) -> TerminalSurfaceColors {
        let p = self.palette();
        let bg = p.background;
        let fg = p.foreground;
        let cursor = p.cursor;

        let muted = mix_srgb_hsla(fg, bg, 0.58);
        let hover = mix_srgb_hsla(fg, bg, 0.12);
        let active = mix_srgb_hsla(fg, bg, 0.16);
        let border = mix_srgb_hsla(fg, bg, 0.12);

        let host_muted = mix_srgb_hsla(fg, bg, 0.55);
        let host_separator = mix_srgb_hsla(fg, bg, 0.10);
        let host_hover = mix_srgb_hsla(fg, bg, 0.08);
        let host_active = mix_srgb_hsla(fg, bg, 0.14);
        let host_drop = mix_srgb_hsla(fg, bg, 0.20);
        let host_folder = mix_srgb_hsla(fg, bg, 0.75);

        // Matches official `--nc-term-toolbar-btn`: mix(bg, fg, 12%) / mix(bg, fg, 22%) / mix(cursor, bg, 22%)
        let toolbar_btn = mix_srgb_hsla(bg, fg, 0.12);
        let toolbar_btn_hover = mix_srgb_hsla(bg, fg, 0.22);
        let toolbar_btn_active = mix_srgb_hsla(cursor, bg, 0.22);

        let input_bg = mix_srgb_hsla(fg, bg, 0.06);

        TerminalSurfaceColors {
            term_bg: bg,
            term_fg: fg,
            term_cursor: cursor,
            term_border: border,
            term_muted: muted,
            term_hover: hover,
            term_active: active,
            panel_bg: bg,
            panel_fg: fg,
            panel_muted: muted,
            panel_border: border,
            panel_hover: hover,
            panel_active: active,
            host_tree_bg: bg,
            host_tree_fg: fg,
            host_tree_muted: host_muted,
            host_tree_separator: host_separator,
            host_tree_hover_bg: host_hover,
            host_tree_active_bg: host_active,
            host_tree_drop_bg: host_drop,
            host_tree_folder_fg: host_folder,
            tabs_bg: hover,
            tabs_fg: fg,
            tabs_muted: muted,
            tabs_active_bg: bg,
            tabs_accent: cursor,
            toolbar_btn,
            toolbar_btn_hover,
            toolbar_btn_active,
            compose_bg: bg,
            compose_fg: fg,
            compose_muted: muted,
            compose_border: border,
            compose_input_bg: input_bg,
            search_bg: bg,
            search_fg: fg,
            search_muted: muted,
            search_border: border,
            search_input_bg: input_bg,
        }
    }

    /// Derive synchronized topbar, toolbar, side-panel, and host-tree chrome colors
    /// matching `infrastructure/theme/terminalAppearanceTokens.ts`.
    pub fn chrome_colors(&self) -> TerminalChromeColors {
        let s = self.surface_colors();
        TerminalChromeColors {
            surface_bg: s.term_bg,
            surface_fg: s.term_fg,
            muted_fg: s.term_muted,
            border: s.term_border,
            topbar_bg: s.term_bg,
            toolbar_btn_hover: s.term_hover,
            toolbar_btn_active: s.toolbar_btn_active,
            side_panel_bg: s.panel_bg,
            side_panel_border: s.panel_border,
            host_tree_bg: s.host_tree_bg,
            host_tree_hover: s.host_tree_hover_bg,
            host_tree_active: s.host_tree_active_bg,
            accent: s.term_cursor,
            status_connected: hex_rgb(0x34d399),
            status_connecting: hex_rgb(0xfbbf24),
            status_disconnected: hex_rgb(0xf43f5e),
        }
    }
}

/// Official 14 UI-matched terminal theme IDs hidden from the standard manual picker
/// (`infrastructure/config/terminalThemes.ts:UI_MATCH_TERMINAL_THEME_IDS`).
pub const UI_MATCH_TERMINAL_THEME_IDS: &[&str] = &[
    "ui-snow",
    "ui-pure-white",
    "ui-ivory",
    "ui-mist",
    "ui-mint",
    "ui-sand",
    "ui-lavender",
    "ui-pure-black",
    "ui-midnight",
    "ui-deep-blue",
    "ui-vscode",
    "ui-graphite",
    "ui-obsidian",
    "ui-forest",
];

pub fn is_ui_match_terminal_theme_id(theme_id: &str) -> bool {
    UI_MATCH_TERMINAL_THEME_IDS.contains(&theme_id)
}

/// Returns a lazily materialized slice of all 198 official Netcatty terminal themes
/// in exact official `TERMINAL_THEMES` order.
pub fn all_themes() -> &'static [TerminalTheme] {
    static THEMES: OnceLock<Vec<TerminalTheme>> = OnceLock::new();
    THEMES.get_or_init(|| {
        OFFICIAL_TERMINAL_THEMES
            .iter()
            .map(TerminalTheme::from)
            .collect()
    })
}

/// Official `USER_VISIBLE_TERMINAL_THEMES` (184 themes: all 198 minus the 14 `ui-*` themes).
pub fn user_visible_themes() -> &'static [TerminalTheme] {
    static VISIBLE: OnceLock<Vec<TerminalTheme>> = OnceLock::new();
    VISIBLE.get_or_init(|| {
        all_themes()
            .iter()
            .filter(|t| !is_ui_match_terminal_theme_id(&t.id))
            .cloned()
            .collect()
    })
}

/// Lookup of an official terminal theme by its id without eagerly materializing
/// all 198 `TerminalTheme` structs (`infrastructure/config/terminalThemes.ts:getBuiltinTerminalThemeById`).
pub fn theme_by_id(id: &str) -> Option<TerminalTheme> {
    OFFICIAL_TERMINAL_THEMES
        .iter()
        .find(|spec| spec.id == id)
        .map(TerminalTheme::from)
}

/// Default dark terminal theme (`netcatty-dark`).
pub fn default_dark_theme() -> TerminalTheme {
    theme_by_id("netcatty-dark").unwrap_or_else(|| TerminalTheme::from(&OFFICIAL_TERMINAL_THEMES[0]))
}

/// Default light terminal theme (`netcatty-light`).
pub fn default_light_theme() -> TerminalTheme {
    theme_by_id("netcatty-light")
        .unwrap_or_else(|| TerminalTheme::from(&OFFICIAL_TERMINAL_THEMES[1]))
}

pub(super) const CORE_LIGHT_UI_TO_TERM: &[(&str, &str)] = &[
    ("snow", "ui-snow"),
    ("pure-white", "ui-pure-white"),
    ("ivory", "ui-ivory"),
    ("mist", "ui-mist"),
    ("mint", "ui-mint"),
    ("sand", "ui-sand"),
    ("lavender", "ui-lavender"),
];

pub(super) const CORE_DARK_UI_TO_TERM: &[(&str, &str)] = &[
    ("pure-black", "ui-pure-black"),
    ("midnight", "ui-midnight"),
    ("deep-blue", "ui-deep-blue"),
    ("vscode", "ui-vscode"),
    ("graphite", "ui-graphite"),
    ("obsidian", "ui-obsidian"),
    ("forest", "ui-forest"),
];

pub(super) const SYSTEM_UI_IDS: &[&str] = &[
    "a-cup-of-coffee",
    "abolkog",
    "aurora",
    "ayu",
    "base16-flat",
    "base16-mocha",
    "blue-dolphin",
    "calm-days-sober-nights-sky",
    "catppuccin",
    "chai",
    "chinolor",
    "cyberdyne",
    "desert",
    "django-reborn-again",
    "espresso",
    "eyehealth",
    "flexoki",
    "fox",
    "garbage-oracle",
    "github",
    "gruvbox-material",
    "homebrew",
    "ic-orange-ppl",
    "ikki",
    "kanso-ink",
    "kary-pro-colors",
    "light-purple",
    "mondrian",
    "monochrome",
    "monochrome-stone",
    "monokai-pro-spectrum",
    "monospace",
    "noctis-azureus",
    "noctis-hibernus",
    "noir-essence",
    "nord-midnight",
    "notionish",
    "phonebook",
    "polychrome",
    "purplepeter",
    "rainglow-codecourse",
    "rainglow-crisp",
    "rainglow-lavender",
    "remedy-tilted",
    "rose-pine",
    "selene-selenized",
    "soft-color",
    "tearout",
    "tokyo-night",
    "tomorrow-night-eighties",
    "vaporizer-turquoise",
    "xotopio",
    "yuttari",
    "zenbones-rosebones",
    "zhxo-red",
];

/// Map a UI theme preset ID + polarity to its exact matching built-in terminal theme ID.
pub fn get_terminal_theme_for_ui_theme(ui_theme_id: &str, is_dark: bool) -> Option<&'static str> {
    if SYSTEM_UI_IDS.contains(&ui_theme_id) {
        let target = if is_dark {
            format!("system-{ui_theme_id}-dark")
        } else {
            format!("system-{ui_theme_id}-light")
        };
        if let Some(spec) = OFFICIAL_TERMINAL_THEMES.iter().find(|t| t.id == target) {
            return Some(spec.id);
        }
    }
    CORE_LIGHT_UI_TO_TERM
        .iter()
        .chain(CORE_DARK_UI_TO_TERM.iter())
        .find(|(ui, _)| *ui == ui_theme_id)
        .map(|(_, term)| *term)
}

/// Whether `theme_id` is one of the 124 follow-app UI-backed terminal theme IDs.
pub fn is_follow_app_terminal_theme_id(theme_id: &str) -> bool {
    if CORE_LIGHT_UI_TO_TERM
        .iter()
        .chain(CORE_DARK_UI_TO_TERM.iter())
        .any(|(_, term)| *term == theme_id)
    {
        return true;
    }
    if let Some(rest) = theme_id.strip_prefix("system-") {
        if let Some(base) = rest
            .strip_suffix("-light")
            .or_else(|| rest.strip_suffix("-dark"))
        {
            return SYSTEM_UI_IDS.contains(&base);
        }
    }
    false
}

/// Apply a custom HSL accent token (`"<h> <s>% <l>%"`) to `theme.cursor` and `theme.selection`.
pub fn apply_custom_accent_to_theme(
    theme: &TerminalTheme,
    accent_mode_custom: bool,
    custom_accent: &str,
) -> TerminalTheme {
    if !accent_mode_custom {
        return theme.clone();
    }
    let Some((hue, saturation, lightness)) = parse_hsl_components(custom_accent) else {
        return theme.clone();
    };
    let mut next = theme.clone();
    next.cursor = hsl_components_to_hex(hue, saturation, lightness);
    let sel_l = if theme.is_dark {
        (lightness * 0.55).clamp(18.0, 32.0)
    } else {
        (lightness + 42.0).clamp(72.0, 88.0)
    };
    next.selection = hsl_components_to_hex(hue, saturation, sel_l);
    next
}

pub(super) fn parse_hsl_components(value: &str) -> Option<(f64, f64, f64)> {
    let mut parts = value.trim().split_whitespace();
    let h: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.strip_suffix('%')?.parse().ok()?;
    let l: f64 = parts.next()?.strip_suffix('%')?.parse().ok()?;
    if parts.next().is_some() || !h.is_finite() || !s.is_finite() || !l.is_finite() {
        return None;
    }
    if !(0.0..=100.0).contains(&s) || !(0.0..=100.0).contains(&l) {
        return None;
    }
    Some((h.rem_euclid(360.0), s, l))
}

pub(super) fn hsl_components_to_hex(hue: f64, saturation: f64, lightness: f64) -> String {
    let s = saturation / 100.0;
    let l = lightness / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = hue / 60.0;
    let x = c * (1.0 - ((hp % 2.0) - 1.0).abs());
    let (r, g, b) = if hp < 1.0 {
        (c, x, 0.0)
    } else if hp < 2.0 {
        (x, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, x)
    } else if hp < 4.0 {
        (0.0, x, c)
    } else if hp < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c / 2.0;
    let to_u8 = |v: f64| (v * 255.0).clamp(0.0, 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to_u8(r + m), to_u8(g + m), to_u8(b + m))
}

