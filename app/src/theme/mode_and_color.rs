use super::*;

pub const UI_FONT_FAMILY: &str = "Mona Sans";
pub const MONO_FONT_FAMILY: &str = "JetBrains Mono";

/// Original interface font stack from uiFonts.ts, using the native system alias.
pub fn ui_font(family: impl Into<SharedString>) -> Font {
    let requested=family.into();
    let mut fallbacks=Vec::new();
    #[cfg(target_os="windows")]
    let primary={
        fallbacks.push(requested.to_string());
        // The bundled subset only has regional indicator glyphs. Putting it
        // first composes flags even when the UI font has individual indicators.
        SharedString::from("Noto Color Emoji Flags")
    };
    #[cfg(not(target_os="windows"))]
    let primary=requested;
    if !fallbacks.iter().any(|f| f==".SystemUIFont") && primary.as_ref()!=".SystemUIFont" {
        fallbacks.push(".SystemUIFont".to_owned());
    }
    #[cfg(target_os="windows")]
    fallbacks.extend(["Segoe UI Emoji","Segoe UI Symbol"].map(str::to_owned));
    fallbacks.extend(["PingFang SC","Hiragino Sans GB","Microsoft YaHei UI","Microsoft YaHei","Noto Sans CJK SC","Source Han Sans SC"].map(str::to_owned));
    let mut font=gpui_kit::font(primary);
    font.fallbacks=Some(FontFallbacks::from_fonts(fallbacks));
    font
}

/// Map GPUI's native desktop window appearance into
/// Netcatty's resolved light/dark theme mode.
pub const fn resolved_mode_from_window_appearance(
    appearance: WindowAppearance,
) -> ResolvedThemeMode {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => ResolvedThemeMode::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ResolvedThemeMode::Dark,
    }
}

/// Official defaults (`application/state/settingsStateDefaults.ts`).
pub const DEFAULT_THEME_MODE: ThemeModePreference = ThemeModePreference::System;
pub const DEFAULT_LIGHT_UI_THEME: &str = "snow";
pub const DEFAULT_DARK_UI_THEME: &str = "midnight";
pub const DEFAULT_ACCENT_MODE: AccentMode = AccentMode::Theme;
pub const DEFAULT_CUSTOM_ACCENT: &str = "221.2 83.2% 53.3%";
pub const DEFAULT_WINDOW_OPACITY: f32 = 1.0;
pub const MIN_WINDOW_OPACITY: f32 = 0.5;
pub const MAX_WINDOW_OPACITY: f32 = 1.0;
pub const DEFAULT_WINDOW_BACKGROUND_BLUR: bool = false;

/// Official Appearance mode selector (`light` | `system` | `dark`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeModePreference {
    Light,
    System,
    Dark,
}

impl Default for ThemeModePreference {
    fn default() -> Self {
        DEFAULT_THEME_MODE
    }
}

impl ThemeModePreference {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::System => "system",
            Self::Dark => "dark",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::System => "System",
            Self::Dark => "Dark",
        }
    }
}

/// Resolved effective mode (`light` | `dark`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolvedThemeMode {
    Light,
    Dark,
}

impl ResolvedThemeMode {
    pub const fn as_gpui_mode(self) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
        }
    }
}

/// Official accent mode (`theme` = follow palette accent, `custom` = user override).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccentMode {
    Theme,
    Custom,
}

impl Default for AccentMode {
    fn default() -> Self {
        DEFAULT_ACCENT_MODE
    }
}

/// Resolve `ThemeModePreference` against the detected system mode.
pub const fn resolve_theme_mode(
    preference: ThemeModePreference,
    system_mode: ResolvedThemeMode,
) -> ResolvedThemeMode {
    match preference {
        ThemeModePreference::Light => ResolvedThemeMode::Light,
        ThemeModePreference::Dark => ResolvedThemeMode::Dark,
        ThemeModePreference::System => system_mode,
    }
}

/// Official fallback palette ID per resolved mode (`snow` for light, `midnight` for dark).
pub const fn default_ui_theme_id(mode: ResolvedThemeMode) -> &'static str {
    match mode {
        ResolvedThemeMode::Light => DEFAULT_LIGHT_UI_THEME,
        ResolvedThemeMode::Dark => DEFAULT_DARK_UI_THEME,
    }
}

/// All official palettes for a resolved mode (core 7 first, then 55 extended = 62 total).
pub fn ui_themes_for_mode(mode: ResolvedThemeMode) -> &'static [UiThemePreset] {
    match mode {
        ResolvedThemeMode::Light => LIGHT_UI_THEMES,
        ResolvedThemeMode::Dark => DARK_UI_THEMES,
    }
}

/// Core 7 palettes for a resolved mode.
#[cfg(test)]
pub fn core_ui_themes_for_mode(mode: ResolvedThemeMode) -> &'static [UiThemePreset] {
    match mode {
        ResolvedThemeMode::Light => core_light_ui_themes(),
        ResolvedThemeMode::Dark => core_dark_ui_themes(),
    }
}

/// Look up an official built-in palette by ID for the given resolved mode.
/// Falls back to `midnight` (dark) or `snow` (light) when unknown.
pub fn resolve_ui_theme(mode: ResolvedThemeMode, id: &str) -> &'static UiThemePreset {
    let list = ui_themes_for_mode(mode);
    if let Some(found) = list.iter().find(|preset| preset.id == id) {
        return found;
    }
    let fallback_id = default_ui_theme_id(mode);
    list.iter()
        .find(|preset| preset.id == fallback_id)
        .unwrap_or(&list[0])
}

/// Clamp window opacity to the official `0.5..=1.0` range (`clampWindowOpacity`).
pub fn clamp_window_opacity(opacity: f32) -> f32 {
    if !opacity.is_finite() {
        return DEFAULT_WINDOW_OPACITY;
    }
    opacity.clamp(MIN_WINDOW_OPACITY, MAX_WINDOW_OPACITY)
}

/// Official frosted-glass activation rule (`domain/windowBackgroundBlur.ts`):
/// `requested && Number.isFinite(windowOpacity) && windowOpacity < 1`.
///
/// At 100% opacity the effect is hidden while the user's toggle value is kept.
pub fn is_window_background_blur_active(requested: bool, window_opacity: f32) -> bool {
    requested && window_opacity.is_finite() && window_opacity < 1.0
}

/// Compute GPUI `WindowBackgroundAppearance` for the current opacity and blur state.
///
/// Official Netcatty enables native `setVibrancy("hud")` on macOS only and hides the
/// toggle on Linux/Windows. On this Linux experiment box we expose the toggle so Qi can
/// review the Appearance UI and approximate the official renderer path (transparent
/// window backing + content opacity) whenever `opacity < 1.0`, without claiming native
/// macOS vibrancy or inventing an always-on Linux blur.
pub fn window_background_appearance_for(
    requested_blur: bool,
    window_opacity: f32,
) -> WindowBackgroundAppearance {
    let opacity = clamp_window_opacity(window_opacity);
    if opacity >= 1.0 {
        return WindowBackgroundAppearance::Opaque;
    }
    if is_window_background_blur_active(requested_blur, opacity) {
        #[cfg(target_os = "macos")]
        {
            return WindowBackgroundAppearance::Blurred;
        }
        #[cfg(not(target_os = "macos"))]
        {
            return WindowBackgroundAppearance::Transparent;
        }
    }
    WindowBackgroundAppearance::Transparent
}

/// Linux desktops without a settings portal can supply a GTK preference before the first window.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn initial_desktop_mode(native: ResolvedThemeMode) -> ResolvedThemeMode {
    if let Ok(gtk_theme) = std::env::var("GTK_THEME") {
        if let Some(mode) = parse_theme_name_mode(&gtk_theme) {
            return mode;
        }
    }

    for ini_path in gtk_settings_ini_paths() {
        if let Ok(content) = std::fs::read_to_string(&ini_path) {
            if let Some(mode) = parse_gtk_ini_mode(&content) {
                return mode;
            }
        }
    }

    if let Some(mode) = probe_gsettings_mode() {
        return mode;
    }

    native
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn gtk_settings_ini_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let base = PathBuf::from(xdg);
        paths.push(base.join("gtk-4.0/settings.ini"));
        paths.push(base.join("gtk-3.0/settings.ini"));
    }
    if let Ok(home) = std::env::var("HOME") {
        let base = PathBuf::from(home).join(".config");
        paths.push(base.join("gtk-4.0/settings.ini"));
        paths.push(base.join("gtk-3.0/settings.ini"));
    }
    paths
}

#[cfg(any(not(target_os = "macos"), test))]
pub fn parse_theme_name_mode(theme_name: &str) -> Option<ResolvedThemeMode> {
    let trimmed = theme_name.trim().trim_matches(|c| c == '\'' || c == '"');
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(":dark") || lower.ends_with("-dark") || lower.contains("dark") {
        Some(ResolvedThemeMode::Dark)
    } else if lower.ends_with(":light") || lower.ends_with("-light") || lower.contains("light") {
        Some(ResolvedThemeMode::Light)
    } else {
        // Explicit named non-dark GTK theme (e.g. "Adwaita") implies light.
        Some(ResolvedThemeMode::Light)
    }
}

#[cfg(any(not(target_os = "macos"), test))]
pub fn parse_gtk_ini_mode(content: &str) -> Option<ResolvedThemeMode> {
    let mut theme_name_fallback = None;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key.eq_ignore_ascii_case("gtk-application-prefer-dark-theme") {
            if value == "1" || value.eq_ignore_ascii_case("true") {
                return Some(ResolvedThemeMode::Dark);
            }
            if value == "0" || value.eq_ignore_ascii_case("false") {
                return Some(ResolvedThemeMode::Light);
            }
        } else if key.eq_ignore_ascii_case("gtk-theme-name") {
            theme_name_fallback = parse_theme_name_mode(value);
        }
    }
    theme_name_fallback
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn probe_gsettings_mode() -> Option<ResolvedThemeMode> {
    let output = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()?;
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let val = stdout.trim().trim_matches('\'');
        match val {
            "prefer-dark" => return Some(ResolvedThemeMode::Dark),
            "prefer-light" => return Some(ResolvedThemeMode::Light),
            _ => {}
        }
    }
    let theme_output = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
        .output()
        .ok()?;
    if theme_output.status.success() {
        let stdout = String::from_utf8_lossy(&theme_output.stdout);
        return parse_theme_name_mode(&stdout);
    }
    None
}

/// Convert CSS HSL (`H` in degrees `0..360`, `S` and `L` in percent `0..100`)
/// into GPUI's normalized `Hsla` (`0.0..=1.0`).
#[inline]
pub fn hsl(h_deg: f32, s_pct: f32, l_pct: f32) -> Hsla {
    hsla(
        (h_deg / 360.0).rem_euclid(1.0),
        (s_pct / 100.0).clamp(0.0, 1.0),
        (l_pct / 100.0).clamp(0.0, 1.0),
        1.0,
    )
}

/// Parse an official HSL component string (`"<h> <s>% <l>%"`, e.g. `"220 28% 10%"`).
pub fn parse_hsl_token(value: &str) -> Option<(f32, f32, f32)> {
    let mut parts = value.split_whitespace();
    let h_str = parts.next()?;
    let s_str = parts.next()?.strip_suffix('%')?;
    let l_str = parts.next()?.strip_suffix('%')?;
    if parts.next().is_some() {
        return None;
    }
    let h: f32 = h_str.parse().ok()?;
    let s: f32 = s_str.parse().ok()?;
    let l: f32 = l_str.parse().ok()?;
    if !(h.is_finite() && s.is_finite() && l.is_finite()) {
        return None;
    }
    if !(0.0..=100.0).contains(&s) || !(0.0..=100.0).contains(&l) {
        return None;
    }
    Some((h.rem_euclid(360.0), s, l))
}

/// Convert an official HSL token string into GPUI `Hsla`.
pub fn hsl_from_token(value: &str) -> Hsla {
    let Some((h, s, l)) = parse_hsl_token(value) else {
        return hsl(220.0, 28.0, 10.0);
    };
    hsl(h, s, l)
}

pub(super) fn hsl_to_srgb_channels(h_deg: f32, s_pct: f32, l_pct: f32) -> (f32, f32, f32) {
    let s = s_pct / 100.0;
    let l = l_pct / 100.0;
    if s == 0.0 {
        return (l, l, l);
    }
    let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hue_prime = h_deg / 60.0;
    let x = chroma * (1.0 - ((hue_prime % 2.0) - 1.0).abs());
    let (r, g, b) = if hue_prime < 1.0 {
        (chroma, x, 0.0)
    } else if hue_prime < 2.0 {
        (x, chroma, 0.0)
    } else if hue_prime < 3.0 {
        (0.0, chroma, x)
    } else if hue_prime < 4.0 {
        (0.0, x, chroma)
    } else if hue_prime < 5.0 {
        (x, 0.0, chroma)
    } else {
        (chroma, 0.0, x)
    };
    let m = l - chroma / 2.0;
    (r + m, g + m, b + m)
}

pub(super) fn to_linear_srgb(channel: f32) -> f32 {
    if channel <= 0.03928 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG relative luminance of an HSL token (`domain/colorContrast.ts`).
pub fn get_hsl_token_relative_luminance(value: &str) -> Option<f32> {
    let (h, s, l) = parse_hsl_token(value)?;
    let (r, g, b) = hsl_to_srgb_channels(h, s, l);
    Some(0.2126 * to_linear_srgb(r) + 0.7152 * to_linear_srgb(g) + 0.0722 * to_linear_srgb(b))
}

/// WCAG contrast ratio (`domain/colorContrast.ts`).
pub fn get_contrast_ratio(fg_luminance: f32, bg_luminance: f32) -> f32 {
    let lighter = fg_luminance.max(bg_luminance);
    let darker = fg_luminance.min(bg_luminance);
    (lighter + 0.05) / (darker + 0.05)
}

/// Resolve white (`"0 0% 100%"`) or black (`"0 0% 0%"`) foreground for maximum contrast
/// against `background_hsl`, mirroring `resolveReadableForegroundForHsl`.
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

/// Composite `fg` at `fg_alpha` over `bg` with 8-bit channels, mirroring Chromium's `bg-x/NN` over an opaque backdrop.
pub fn composite_u8(fg: Hsla, bg: Hsla, fg_alpha: f32) -> Hsla {
    let a = fg_alpha.clamp(0.0, 1.0);
    let f: Rgba = fg.into();
    let b: Rgba = bg.into();
    let q = |v: f32| (v * 255.0).round();
    let blend = |fc: f32, bc: f32| ((q(fc) * a + q(bc) * (1.0 - a)).round()) / 255.0;
    Rgba {
        r: blend(f.r, b.r),
        g: blend(f.g, b.g),
        b: blend(f.b, b.b),
        a: 1.0,
    }
    .into()
}

/// Mix two colors in sRGB space, mirroring CSS `color-mix(in srgb, fg pct%, bg)`.
pub fn mix_srgb(fg: Hsla, bg: Hsla, fg_ratio: f32) -> Hsla {
    let t = fg_ratio.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let f: Rgba = fg.into();
    let b: Rgba = bg.into();
    Rgba {
        r: f.r * t + b.r * inv,
        g: f.g * t + b.g * inv,
        b: f.b * t + b.b * inv,
        a: f.a * t + b.a * inv,
    }
    .into()
}

/// Paint translucent `src` at `alpha` over an opaque `dst` the way Chromium composites a
/// CSS `bg-*/NN` colour: alpha is quantised to 8 bits, the premultiplied source is rounded
/// and the destination is scaled by floor. Electron's `bg-primary/15` row over `#f1f4f8`
/// with `#0088ff` is `#cde3f9`; a float blend gives `#cde4f9`.
pub fn composite_opaque_over(dst: Hsla, src: Hsla, alpha: f32) -> Hsla {
    let a8 = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    let d: Rgba = dst.into();
    let s: Rgba = src.into();
    let channel = |d: f32, s: f32| {
        let d8 = (d * 255.0).round() as u32;
        let s8 = (s * 255.0).round() as u32;
        let premultiplied = (s8 * a8 + 127) / 255;
        ((d8 * (255 - a8)) / 255 + premultiplied) as f32 / 255.0
    };
    Rgba {
        r: channel(d.r, s.r),
        g: channel(d.g, s.g),
        b: channel(d.b, s.b),
        a: 1.0,
    }
    .into()
}

