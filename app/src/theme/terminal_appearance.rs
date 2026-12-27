//! Canonical app-level terminal appearance resolution bridging `netcatty_domain::appearance`,
//! `netcatty_terminal::themes`, and GPUI `AppearanceStore` / `GlobalTerminalAppearance`.

#![allow(dead_code)]

use gpui_kit::{Hsla, Rgba};
use netcatty_domain::appearance::{
    adjust_lightness_token, adjust_saturation_token, build_terminal_side_panel_rgb_tokens,
    hex_to_hsl_token, resolve_readable_foreground_for_hsl, resolve_terminal_appearance,
    AccentModeKind, AppearanceSource, FollowAppTerminalThemeSelection, RgbColor,
    TerminalAppearanceHostScope, TerminalAppearanceSettings, TerminalTheme as DomainTerminalTheme,
    TerminalThemeColors, TerminalThemeType, ThemeUserIntent, TERMINAL_THEME_AUTO,
};
use netcatty_domain::{AppSettings, Host};
use netcatty_terminal::themes::{
    default_dark_theme, theme_by_id, GlobalTerminalAppearance, ResolvedTerminalVisual,
    TerminalChromeColors, TerminalPalette, TerminalSurfaceColors,
    TerminalTheme as RendererTerminalTheme,
};

use super::{hsl_from_token, mix_srgb, AccentMode, AppearanceStore, NetcattyTokens, ResolvedThemeMode};

/// Convert a domain `RgbColor` (`0..=255`) into GPUI `Hsla`.
#[inline]
pub fn rgb_color_to_hsla(rgb: RgbColor) -> Hsla {
    Rgba {
        r: (rgb.red / 255.0).clamp(0.0, 1.0) as f32,
        g: (rgb.green / 255.0).clamp(0.0, 1.0) as f32,
        b: (rgb.blue / 255.0).clamp(0.0, 1.0) as f32,
        a: 1.0,
    }
    .into()
}

/// Convert `netcatty_terminal::themes::TerminalTheme` into `netcatty_domain::appearance::TerminalTheme`.
pub fn renderer_to_domain_theme(theme: &RendererTerminalTheme) -> DomainTerminalTheme {
    DomainTerminalTheme {
        id: theme.id.clone(),
        name: theme.name.clone(),
        theme_type: TerminalThemeType::from_is_dark(theme.is_dark),
        is_custom: theme.is_custom,
        colors: TerminalThemeColors {
            background: theme.background.clone(),
            foreground: theme.foreground.clone(),
            foreground_intense: theme.foreground_intense.clone(),
            cursor: theme.cursor.clone(),
            selection: theme.selection.clone(),
            black: theme.ansi[0].clone(),
            red: theme.ansi[1].clone(),
            green: theme.ansi[2].clone(),
            yellow: theme.ansi[3].clone(),
            blue: theme.ansi[4].clone(),
            magenta: theme.ansi[5].clone(),
            cyan: theme.ansi[6].clone(),
            white: theme.ansi[7].clone(),
            bright_black: theme.ansi[8].clone(),
            bright_red: theme.ansi[9].clone(),
            bright_green: theme.ansi[10].clone(),
            bright_yellow: theme.ansi[11].clone(),
            bright_blue: theme.ansi[12].clone(),
            bright_magenta: theme.ansi[13].clone(),
            bright_cyan: theme.ansi[14].clone(),
            bright_white: theme.ansi[15].clone(),
        },
    }
}

/// Match FileReader.readAsText in all three theme pickers. A BOM takes
/// precedence over UTF-8, and malformed bytes in comments need not invalidate
/// the whole palette. The plist parser still checks XML and required colors.
pub(crate) fn read_itermcolors(path: &std::path::Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(encoding_rs::UTF_8.decode(&bytes).0.into_owned())
}

pub(crate) fn itermcolors_import_name(path: &std::path::Path) -> &str {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("Imported Theme");
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("itermcolors") || ext.eq_ignore_ascii_case("xml") => stem,
        _ => name,
    }
}

/// Convert `netcatty_domain::appearance::TerminalTheme` into `netcatty_terminal::themes::TerminalTheme`.
pub fn domain_to_renderer_theme(theme: &DomainTerminalTheme) -> RendererTerminalTheme {
    let c = &theme.colors;
    RendererTerminalTheme {
        id: theme.id.clone(),
        name: theme.name.clone(),
        is_dark: theme.theme_type.is_dark(),
        is_custom: theme.is_custom,
        background: c.background.clone(),
        foreground: c.foreground.clone(),
        foreground_intense: c.foreground_intense.clone(),
        cursor: c.cursor.clone(),
        selection: c.selection.clone(),
        ansi: [
            c.black.clone(),
            c.red.clone(),
            c.green.clone(),
            c.yellow.clone(),
            c.blue.clone(),
            c.magenta.clone(),
            c.cyan.clone(),
            c.white.clone(),
            c.bright_black.clone(),
            c.bright_red.clone(),
            c.bright_green.clone(),
            c.bright_yellow.clone(),
            c.bright_blue.clone(),
            c.bright_magenta.clone(),
            c.bright_cyan.clone(),
            c.bright_white.clone(),
        ],
    }
}

/// WCAG >= 4.55 contrast-verified side panel tokens for GPUI rendering
/// (`infrastructure/theme/terminalAppearanceTokens.ts:buildTerminalSidePanelCssVars`).
#[derive(Debug, Clone, Copy)]
pub struct TerminalSidePanelHslaTokens {
    pub background: Hsla,
    pub foreground: Hsla,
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
}

impl TerminalSidePanelHslaTokens {
    /// Resolve the 19 semantic colors inherited by all children of a terminal tool panel.
    pub(crate) fn apply(self, base: NetcattyTokens) -> NetcattyTokens {
        NetcattyTokens {
            background: self.background,
            foreground: self.foreground,
            card: self.background,
            card_foreground: self.foreground,
            popover: self.background,
            popover_foreground: self.foreground,
            primary: self.primary,
            primary_foreground: self.primary_foreground,
            secondary: self.secondary,
            secondary_foreground: self.secondary_foreground,
            muted: self.muted,
            muted_foreground: self.muted_foreground,
            accent: self.accent,
            accent_foreground: self.accent_foreground,
            destructive: self.destructive,
            destructive_foreground: self.destructive_foreground,
            border: self.border,
            input: self.border,
            ring: self.primary,
            ..base
        }
    }

    pub fn from_domain_theme(theme: &DomainTerminalTheme) -> Self {
        let rgb = build_terminal_side_panel_rgb_tokens(theme);
        Self {
            background: rgb_color_to_hsla(rgb.background),
            foreground: rgb_color_to_hsla(rgb.foreground),
            primary: rgb_color_to_hsla(rgb.primary),
            primary_foreground: rgb_color_to_hsla(rgb.primary_foreground),
            secondary: rgb_color_to_hsla(rgb.secondary),
            secondary_foreground: rgb_color_to_hsla(rgb.secondary_foreground),
            muted: rgb_color_to_hsla(rgb.muted),
            muted_foreground: rgb_color_to_hsla(rgb.muted_foreground),
            accent: rgb_color_to_hsla(rgb.accent),
            accent_foreground: rgb_color_to_hsla(rgb.accent_foreground),
            destructive: rgb_color_to_hsla(rgb.destructive),
            destructive_foreground: rgb_color_to_hsla(rgb.destructive_foreground),
            border: rgb_color_to_hsla(rgb.border),
        }
    }
}

/// Single canonical resolved terminal appearance bundle consumed by terminal canvas,
/// toolbar, compose bar, search bar, top tabs, side panel, and settings.
#[derive(Debug, Clone)]
pub struct ResolvedTerminalAppearance {
    pub theme_id: String,
    pub source: AppearanceSource,
    pub domain_theme: DomainTerminalTheme,
    pub terminal_theme: RendererTerminalTheme,
    pub palette: TerminalPalette,
    pub chrome: TerminalChromeColors,
    pub surfaces: TerminalSurfaceColors,
    pub side_panel: TerminalSidePanelHslaTokens,
    pub app_theme_update: Option<FollowAppTerminalThemeSelection>,
}

fn lookup_builtin_domain_theme(id: &str) -> Option<DomainTerminalTheme> {
    theme_by_id(id).map(|t| renderer_to_domain_theme(&t))
}

fn default_domain_theme() -> DomainTerminalTheme {
    renderer_to_domain_theme(&default_dark_theme())
}

pub(crate) fn resolved_from_settings_and_intent(
    host: Option<&Host>,
    settings: &TerminalAppearanceSettings,
    user_intent: &ThemeUserIntent,
    custom_themes: &[DomainTerminalTheme],
) -> ResolvedTerminalAppearance {
    let default_theme = default_domain_theme();
    let resolved = resolve_terminal_appearance(
        user_intent,
        settings,
        TerminalAppearanceHostScope::for_host(host),
        custom_themes,
        lookup_builtin_domain_theme,
        &default_theme,
    );
    let terminal_theme = domain_to_renderer_theme(&resolved.theme);
    let palette = terminal_theme.palette();
    let surfaces = terminal_theme.surface_colors();
    let chrome = terminal_theme.chrome_colors();
    let side_panel = TerminalSidePanelHslaTokens::from_domain_theme(&resolved.theme);
    ResolvedTerminalAppearance {
        theme_id: resolved.theme_id,
        source: resolved.source,
        domain_theme: resolved.theme,
        terminal_theme,
        palette,
        chrome,
        surfaces,
        side_panel,
        app_theme_update: resolved.app_theme_update,
    }
}

/// Canonical resolved terminal appearance API combining optional `Host`, persisted
/// `AppSettings`, and live `AppearanceStore` UI theme state.
pub fn resolved_terminal_appearance(
    host: Option<&Host>,
    settings: &AppSettings,
    ui_theme: &AppearanceStore,
) -> ResolvedTerminalAppearance {
    let resolved_theme = match ui_theme.resolved_mode() {
        ResolvedThemeMode::Dark => TerminalThemeType::Dark,
        ResolvedThemeMode::Light => TerminalThemeType::Light,
    };
    let accent_mode = match ui_theme.accent_mode {
        AccentMode::Theme => AccentModeKind::Theme,
        AccentMode::Custom => AccentModeKind::Custom,
    };
    let appearance_settings = TerminalAppearanceSettings {
        terminal_theme_id: if settings.terminal_theme.is_empty() {
            ui_theme.terminal_theme_id.clone()
        } else {
            settings.terminal_theme.clone()
        },
        terminal_theme_dark_id: settings
            .terminal_theme_dark
            .clone()
            .unwrap_or_else(|| ui_theme.terminal_theme_dark_id.clone()),
        terminal_theme_light_id: settings
            .terminal_theme_light
            .clone()
            .unwrap_or_else(|| ui_theme.terminal_theme_light_id.clone()),
        follow_app_terminal_theme: settings.follow_app_terminal_theme,
        resolved_theme,
        light_ui_theme_id: ui_theme.light_ui_theme_id.clone(),
        dark_ui_theme_id: ui_theme.dark_ui_theme_id.clone(),
        accent_mode,
        custom_accent: ui_theme.custom_accent.clone(),
    };
    resolved_from_settings_and_intent(
        host,
        &appearance_settings,
        ui_theme.theme_user_intent(),
        ui_theme.custom_themes(),
    )
}

/// Pre-parsed GPUI `Hsla` top-tabs chrome tokens matching `application/app/topTabsChromeTheme.ts`.
#[derive(Debug, Clone, Copy)]
pub struct TopTabsChromeHslaTokens {
    pub background: Hsla,
    pub foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub secondary: Hsla,
    pub border: Hsla,
    pub muted_foreground: Hsla,
    pub top_tabs_bg: Hsla,
    pub top_tabs_fg: Hsla,
    pub top_tabs_muted: Hsla,
    pub top_tabs_active_bg: Hsla,
    pub top_tabs_hover_bg: Hsla,
    pub top_tabs_accent: Hsla,
}

impl TopTabsChromeHslaTokens {
    pub fn from_terminal_theme(theme: &DomainTerminalTheme) -> Self {
        let bg_hsl = hex_to_hsl_token(&theme.colors.background);
        let fg_hsl = hex_to_hsl_token(&theme.colors.foreground);
        let accent_hsl = hex_to_hsl_token(&theme.colors.cursor);
        let accent_fg_hsl = resolve_readable_foreground_for_hsl(&accent_hsl, "0 0% 100%");
        let is_dark = theme.is_dark();
        let secondary_hsl = adjust_lightness_token(&bg_hsl, if is_dark { 6.0 } else { -5.0 });
        let border_hsl = adjust_lightness_token(&bg_hsl, if is_dark { 12.0 } else { -10.0 });
        let muted_fg_hsl = adjust_saturation_token(
            &adjust_lightness_token(&fg_hsl, if is_dark { -20.0 } else { 20.0 }),
            0.5,
        );

        let background = hsl_from_token(&bg_hsl);
        let foreground = hsl_from_token(&fg_hsl);
        let accent = hsl_from_token(&accent_hsl);
        let accent_foreground = hsl_from_token(accent_fg_hsl);
        let secondary = hsl_from_token(&secondary_hsl);
        let border = hsl_from_token(&border_hsl);
        let muted_foreground = hsl_from_token(&muted_fg_hsl);
        let top_tabs_hover_bg = mix_srgb(background, secondary, 0.40);

        Self {
            background,
            foreground,
            accent,
            accent_foreground,
            secondary,
            border,
            muted_foreground,
            top_tabs_bg: secondary,
            top_tabs_fg: foreground,
            top_tabs_muted: muted_foreground,
            top_tabs_active_bg: background,
            top_tabs_hover_bg,
            top_tabs_accent: accent,
        }
    }
}

/// Derive a full `NetcattyTokens` chrome overlay from an active terminal theme
/// (`application/state/useActiveChromeTheme.ts:buildChromeCss` + `topTabsChromeTheme.ts`).
pub fn netcatty_tokens_from_terminal_theme(theme: &DomainTerminalTheme) -> NetcattyTokens {
    let bg_hsl = hex_to_hsl_token(&theme.colors.background);
    let fg_hsl = hex_to_hsl_token(&theme.colors.foreground);
    let cursor_hsl = hex_to_hsl_token(&theme.colors.cursor);
    let is_dark = theme.is_dark();
    let card_hsl = adjust_lightness_token(&bg_hsl, if is_dark { 4.0 } else { -3.0 });
    let secondary_hsl = adjust_lightness_token(&bg_hsl, if is_dark { 6.0 } else { -5.0 });
    let muted_hsl = adjust_lightness_token(&bg_hsl, if is_dark { 10.0 } else { -8.0 });
    let muted_fg_hsl = adjust_saturation_token(
        &adjust_lightness_token(&fg_hsl, if is_dark { -20.0 } else { 20.0 }),
        0.5,
    );
    let border_hsl = adjust_lightness_token(&bg_hsl, if is_dark { 12.0 } else { -10.0 });
    let primary_fg_hsl = resolve_readable_foreground_for_hsl(&cursor_hsl, "0 0% 100%");

    let background = hsl_from_token(&bg_hsl);
    let foreground = hsl_from_token(&fg_hsl);
    let card = hsl_from_token(&card_hsl);
    let primary = hsl_from_token(&cursor_hsl);
    let primary_foreground = hsl_from_token(primary_fg_hsl);
    let secondary = hsl_from_token(&secondary_hsl);
    let muted = hsl_from_token(&muted_hsl);
    let muted_foreground = hsl_from_token(&muted_fg_hsl);
    let border = hsl_from_token(&border_hsl);
    let destructive = hsl_from_token("0 70% 50%");
    let destructive_foreground = hsl_from_token("0 0% 100%");
    let top_tabs_hover_bg = mix_srgb(background, secondary, 0.40);
    let resolved_mode = if is_dark {
        ResolvedThemeMode::Dark
    } else {
        ResolvedThemeMode::Light
    };

    NetcattyTokens {
        resolved_mode,
        palette_id: "active-terminal-chrome",
        background,
        foreground,
        card,
        card_foreground: foreground,
        popover: card,
        popover_foreground: foreground,
        primary,
        primary_foreground,
        secondary,
        secondary_foreground: foreground,
        muted,
        muted_foreground,
        accent: primary,
        accent_foreground: primary_foreground,
        destructive,
        destructive_foreground,
        border,
        input: border,
        ring: primary,
        top_tabs_bg: secondary,
        top_tabs_fg: foreground,
        top_tabs_muted: muted_foreground,
        top_tabs_active_bg: background,
        top_tabs_hover_bg,
        host_tree_bg: background,
        host_tree_fg: foreground,
        host_tree_muted: mix_srgb(foreground, background, 0.55),
        host_tree_separator: mix_srgb(foreground, background, 0.10),
        host_tree_row_hover: mix_srgb(foreground, background, 0.08),
        host_tree_row_active: mix_srgb(foreground, background, 0.14),
        host_tree_row_drop: mix_srgb(foreground, background, 0.20),
        host_tree_folder_fg: mix_srgb(foreground, background, 0.75),
        terminal_bg: background,
        terminal_fg: foreground,
        terminal_muted: mix_srgb(foreground, background, 0.58),
        terminal_border: mix_srgb(foreground, background, 0.12),
        terminal_prompt_user: if is_dark {
            super::hsl(152.0, 69.0, 55.0)
        } else {
            super::hsl(152.0, 68.0, 34.0)
        },
        terminal_prompt_path: primary,
        status_connected: if is_dark {
            super::hsl(158.0, 64.0, 52.0)
        } else {
            super::hsl(160.0, 84.0, 39.0)
        },
    }
}

#[derive(Clone)]
pub(crate) struct SystemFontSnapshot {
    pub(crate) revision: u64,
    pub(crate) loaded: bool,
    pub(crate) families: std::sync::Arc<Vec<String>>,
    pub(crate) families_lower: std::sync::Arc<std::collections::HashSet<String>>,
    pub(crate) terminal_fonts:
        std::sync::Arc<Vec<netcatty_domain::appearance::AvailableTerminalFont>>,
}

struct SystemFontCache {
    snapshot: SystemFontSnapshot,
    loading: bool,
    generation: u64,
}
impl gpui_kit::Global for SystemFontCache {}

fn build_system_font_snapshot(
    families: Vec<String>,
    revision: u64,
    loaded: bool,
) -> SystemFontSnapshot {
    let mut families_lower = std::collections::HashSet::with_capacity(families.len());
    for name in &families {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            families_lower.insert(trimmed.to_ascii_lowercase());
        }
    }
    let terminal_fonts =
        std::sync::Arc::new(netcatty_domain::appearance::available_terminal_fonts(&families));
    SystemFontSnapshot {
        revision,
        loaded,
        families: std::sync::Arc::new(families),
        families_lower: std::sync::Arc::new(families_lower),
        terminal_fonts,
    }
}

fn spawn_system_font_scan(cx: &mut gpui_kit::App) {
    let spawn_gen = {
        let cache = cx.global_mut::<SystemFontCache>();
        if cache.loading {
            return;
        }
        cache.loading = true;
        cache.generation = cache.generation.wrapping_add(1);
        cache.generation
    };
    let text_system = cx.text_system().clone();
    let prepare = crate::assets::prepare_font_access(cx);
    let scan = cx.background_executor().spawn(async move {
        prepare();
        let _ = system_generic_monospace();
        let families = text_system.all_font_names();
        build_system_font_snapshot(families, 0, true)
    });
    cx.spawn(async move |cx| {
        let mut built = scan.await;
        let _ = cx.update(|cx| {
            let should_apply = cx
                .try_global::<SystemFontCache>()
                .is_some_and(|cache| cache.generation == spawn_gen);
            if !should_apply {
                return;
            }
            let next_rev = cx.global::<SystemFontCache>().snapshot.revision.wrapping_add(1);
            built.revision = next_rev;
            let families = built.families.clone();
            {
                let cache = cx.global_mut::<SystemFontCache>();
                cache.snapshot = built;
                cache.loading = false;
            }
            netcatty_ui::input::resolve_document_font_from_installed(&families, cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Non-blocking unified system font snapshot. Returns built-in/cached fonts immediately and
/// populates OS fonts once via `cx.background_executor().spawn(...)`, refreshing windows on completion.
pub(crate) fn system_font_snapshot(cx: &mut gpui_kit::App) -> SystemFontSnapshot {
    if !cx.has_global::<SystemFontCache>() {
        cx.set_global(SystemFontCache {
            snapshot: build_system_font_snapshot(Vec::new(), 0, false),
            loading: false,
            generation: 0,
        });
    }
    if !cx.global::<SystemFontCache>().snapshot.loaded {
        spawn_system_font_scan(cx);
    }
    cx.global::<SystemFontCache>().snapshot.clone()
}

/// Non-blocking read of already-initialized system font snapshot (for `&App` render contexts).
pub(crate) fn try_system_font_snapshot(cx: &gpui_kit::App) -> Option<SystemFontSnapshot> {
    cx.try_global::<SystemFontCache>()
        .map(|cache| cache.snapshot.clone())
}

pub(crate) fn available_fonts(
    cx: &mut gpui_kit::App,
) -> std::sync::Arc<Vec<netcatty_domain::appearance::AvailableTerminalFont>> {
    system_font_snapshot(cx).terminal_fonts
}

pub(crate) fn cached_system_font_names(cx: &mut gpui_kit::App) -> Vec<String> {
    (*system_font_snapshot(cx).families).clone()
}

pub(crate) fn refresh_system_fonts_if_initialized(cx: &mut gpui_kit::App) {
    if cx.has_global::<SystemFontCache>() {
        let cache = cx.global_mut::<SystemFontCache>();
        cache.loading = false;
        spawn_system_font_scan(cx);
    }
}
/// The system's default monospace family, which CSS `monospace` resolves to.
/// Linux asks fontconfig the same way Chromium does; other platforms return `None`.
pub(crate) fn system_generic_monospace() -> Option<&'static str> {
    static GENERIC_MONOSPACE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    GENERIC_MONOSPACE
        .get_or_init(|| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            std::process::Command::new("fc-match")
                .args(["-f", "%{family[0]}", "monospace"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .filter(|family| !family.is_empty())
        })
        .as_deref()
}
/// Resolves a terminal font's family the way Electron's `font-family: <family>, monospace`
/// does: the first listed family that is installed wins, then the generic `monospace`.
/// Without a resolvable fallback the family is returned unchanged.
pub(crate) fn preview_font_family(
    family: &str,
    installed: &[String],
    generic_monospace: Option<&str>,
) -> String {
    let candidates = family
        .split(',')
        .map(|candidate| candidate.trim().trim_matches(|ch| ch == '"' || ch == '\''))
        .filter(|candidate| !candidate.is_empty());
    for candidate in candidates.chain(std::iter::once("monospace")) {
        if candidate.eq_ignore_ascii_case("monospace") {
            if let Some(generic) = generic_monospace {
                return generic.to_owned();
            }
        } else if let Some(installed) = installed
            .iter()
            .find(|name| name.eq_ignore_ascii_case(candidate))
        {
            return installed.clone();
        }
    }
    family.to_owned()
}
/// O(1)-lookup variant of `preview_font_family` using a pre-indexed lowercase map.
pub(crate) fn preview_font_family_indexed(
    family: &str,
    installed_by_lower: &std::collections::HashMap<String, &str>,
    generic_monospace: Option<&str>,
) -> String {
    let candidates = family
        .split(',')
        .map(|candidate| candidate.trim().trim_matches(|ch| ch == '"' || ch == '\''))
        .filter(|candidate| !candidate.is_empty());
    for candidate in candidates.chain(std::iter::once("monospace")) {
        if candidate.eq_ignore_ascii_case("monospace") {
            if let Some(generic) = generic_monospace {
                return generic.to_owned();
            }
        } else if let Some(&installed) = installed_by_lower.get(&candidate.to_ascii_lowercase()) {
            return installed.to_owned();
        }
    }
    family.to_owned()
}
pub(crate) fn replace_available_fonts(
    families: Vec<String>,
    cx: &mut gpui_kit::App,
) -> std::sync::Arc<Vec<netcatty_domain::appearance::AvailableTerminalFont>> {
    let (next_rev, next_gen) = cx
        .try_global::<SystemFontCache>()
        .map(|cache| {
            (
                cache.snapshot.revision.wrapping_add(1),
                cache.generation.wrapping_add(1),
            )
        })
        .unwrap_or((1, 1));
    let snapshot = build_system_font_snapshot(families, next_rev, true);
    let fonts = snapshot.terminal_fonts.clone();
    let installed = snapshot.families.clone();
    cx.set_global(SystemFontCache {
        snapshot,
        loading: false,
        generation: next_gen,
    });
    netcatty_ui::input::resolve_document_font_from_installed(&installed, cx);
    fonts
}
pub(crate) fn terminal_font_family_name(id: &str) -> String {
    let id = netcatty_domain::appearance::resolve_terminal_font_family_id(
        Some(id),
        std::env::consts::OS,
    );
    netcatty_domain::appearance::find_terminal_font(&id)
        .map(|font| font.name.to_owned())
        .unwrap_or_else(|| id.strip_prefix("local-").unwrap_or(&id).to_owned())
}

/// Build a `GlobalTerminalAppearance` snapshot from `AppearanceStore` for immediate GPUI broadcast.
pub(crate) fn build_global_terminal_appearance(
    store: &AppearanceStore,
    revision: u64,
) -> GlobalTerminalAppearance {
    let resolved_global = store.resolved_global_terminal_appearance();
    let (active_intent_theme_id, active_intent_scope_host_id) = match store.theme_user_intent() {
        ThemeUserIntent::Idle => (None, None),
        ThemeUserIntent::Picking {
            theme_id,
            scope_host_id,
            ..
        } => (Some(theme_id.clone()), scope_host_id.clone()),
    };
    let mut global_visual = ResolvedTerminalVisual::from_theme(
        resolved_global.terminal_theme.clone(),
        resolved_global.source.as_str(),
    );
    global_visual.theme_id = resolved_global.theme_id.clone();

    let resolved_font_family = terminal_font_family_name(&store.terminal_font_family);

    let protected_dialog_colors = store.tokens().plugin_security_contrast().map(|_| {
        let t = store.tokens().security_surface();
        dialog_chrome_colors(&t)
    });

    GlobalTerminalAppearance {
        app_dialog_colors: Some(dialog_chrome_colors(&store.tokens())),
        protected_dialog_colors,
        revision,
        follow_app_terminal_theme: store.follow_app_terminal_theme,
        resolved_is_dark: store.resolved_mode() == ResolvedThemeMode::Dark,
        light_ui_theme_id: store.light_ui_theme_id.clone(),
        dark_ui_theme_id: store.dark_ui_theme_id.clone(),
        accent_mode_custom: store.accent_mode == AccentMode::Custom,
        custom_accent: store.custom_accent.clone(),
        terminal_theme_id: store.terminal_theme_id.clone(),
        terminal_theme_dark_id: if store.terminal_theme_dark_id.is_empty() {
            TERMINAL_THEME_AUTO.to_string()
        } else {
            store.terminal_theme_dark_id.clone()
        },
        terminal_theme_light_id: if store.terminal_theme_light_id.is_empty() {
            TERMINAL_THEME_AUTO.to_string()
        } else {
            store.terminal_theme_light_id.clone()
        },
        terminal_font_family_id: store.terminal_font_family.clone(),
        terminal_font_family: resolved_font_family,
        terminal_font_size: store.terminal_font_size,
        terminal_font_weight: store.terminal_font_weight,text_options:store.terminal_text_options.clone(),
        custom_themes: store
            .custom_themes()
            .iter()
            .map(domain_to_renderer_theme)
            .collect(),
        active_intent_theme_id,
        active_intent_scope_host_id,
        global: global_visual,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::appearance::{
        build_terminal_side_panel_css_vars, get_contrast_ratio, get_hsl_token_relative_luminance,
    };
    use netcatty_terminal::themes::all_themes;

    #[test]
    fn preview_font_family_follows_css_fallback_chain() {
        let installed = vec!["DejaVu Sans Mono".to_owned(), "Liberation Mono".to_owned()];
        let generic = Some("DejaVu Sans Mono");
        assert_eq!(
            preview_font_family("Liberation Mono", &installed, generic),
            "Liberation Mono"
        );
        assert_eq!(
            preview_font_family("\"liberation mono\"", &installed, generic),
            "Liberation Mono"
        );
        assert_eq!(
            preview_font_family("Menlo", &installed, generic),
            "DejaVu Sans Mono"
        );
        assert_eq!(
            preview_font_family("Menlo, Monaco", &installed, generic),
            "DejaVu Sans Mono"
        );
        assert_eq!(
            preview_font_family("Menlo, Liberation Mono", &installed, generic),
            "Liberation Mono"
        );
        assert_eq!(preview_font_family("Menlo", &installed, None), "Menlo");
    }

    /// Verbatim port of `infrastructure/theme/terminalAppearanceTokens.test.ts:117-156`:
    /// every single one of the 198 built-in terminal themes must keep all 9 side-panel
    /// foreground/background pairs at WCAG >= 4.5 contrast, and Netcatty Light must stay light.
    #[test]
    fn every_builtin_terminal_theme_keeps_side_panel_text_readable() {
        let pairs = [
            ("--foreground", "--background"),
            ("--muted-foreground", "--background"),
            ("--muted-foreground", "--muted"),
            ("--secondary-foreground", "--secondary"),
            ("--primary", "--background"),
            ("--accent-foreground", "--accent"),
            ("--primary-foreground", "--primary"),
            ("--destructive", "--background"),
            ("--destructive-foreground", "--destructive"),
        ];

        let themes = all_themes();
        assert_eq!(themes.len(), 198);

        for t in themes {
            let domain_t = renderer_to_domain_theme(t);
            let vars = build_terminal_side_panel_css_vars(&domain_t);
            for (fg_key, bg_key) in pairs {
                let fg_lum = get_hsl_token_relative_luminance(&vars[fg_key])
                    .unwrap_or_else(|| panic!("invalid hsl for {} {}", t.id, fg_key));
                let bg_lum = get_hsl_token_relative_luminance(&vars[bg_key])
                    .unwrap_or_else(|| panic!("invalid hsl for {} {}", t.id, bg_key));
                let ratio = get_contrast_ratio(fg_lum, bg_lum);
                assert!(
                    ratio >= 4.5,
                    "theme {} pair {}/{} contrast too low: {:.2}",
                    t.id,
                    fg_key,
                    bg_key,
                    ratio
                );
            }
        }

        let light = theme_by_id("netcatty-light").expect("netcatty-light exists");
        assert!(!light.is_dark);
        let light_vars = build_terminal_side_panel_css_vars(&renderer_to_domain_theme(&light));
        let bg_lum = get_hsl_token_relative_luminance(&light_vars["--background"]).unwrap();
        assert!(
            bg_lum > 0.5,
            "Netcatty Light --background luminance must stay > 0.5, got {bg_lum}"
        );
    }

    #[test]
    fn canonical_resolved_terminal_appearance_tracks_ui_mode_and_host_overrides() {
        let mut store = AppearanceStore::new(ResolvedThemeMode::Light);
        store.follow_app_terminal_theme = true;
        let mut settings = AppSettings::default();
        settings.follow_app_terminal_theme = true;

        let light_res = resolved_terminal_appearance(None, &settings, &store);
        assert_eq!(light_res.theme_id, "ui-snow");
        assert!(!light_res.palette.is_dark);

        // Switching UI theme to Dark updates resolved appearance immediately.
        store.theme_mode = super::super::ThemeModePreference::Dark;
        store.dark_ui_theme_id = "midnight".to_string();
        let dark_res = resolved_terminal_appearance(None, &settings, &store);
        assert_eq!(dark_res.theme_id, "ui-midnight");
        assert!(dark_res.palette.is_dark);

        // Disabling followAppTerminalTheme honors host override.
        settings.follow_app_terminal_theme = false;
        let mut host = Host::default();
        host.id = "host-1".into();
        host.theme = Some("dracula".into());
        host.theme_override = Some(true);
        let host_res = resolved_terminal_appearance(Some(&host), &settings, &store);
        assert_eq!(host_res.theme_id, "dracula");
        assert_eq!(host_res.source, AppearanceSource::HostOverride);
    }

    #[test]
    fn host_tree_theme_tokens_and_29_var_store_short_circuit_match_official() {
        use netcatty_domain::appearance::{
            build_host_tree_theme_from_terminal_theme, TerminalAppearanceVarStore,
            TERMINAL_APPEARANCE_VAR_KEYS,
        };

        for id in ["dracula", "netcatty-light"] {
            let renderer_theme = theme_by_id(id).expect("builtin theme exists");
            let domain_theme = renderer_to_domain_theme(&renderer_theme);

            // 04a-043: all 8 host-tree tokens match official sRGB color-mix percentages
            let tree = build_host_tree_theme_from_terminal_theme(&domain_theme);
            assert_eq!(tree.term_bg, domain_theme.colors.background);
            assert_eq!(tree.term_fg, domain_theme.colors.foreground);
            assert!(tree.muted_fg.contains("55%"));
            assert!(tree.separator.contains("10%"));
            assert!(tree.row_hover_bg.contains("8%"));
            assert!(tree.row_active_bg.contains("14%"));
            assert!(tree.row_drop_bg.contains("20%"));
            assert!(tree.folder_fg.contains("75%"));

            let tokens = netcatty_tokens_from_terminal_theme(&domain_theme);
            assert_eq!(tokens.host_tree_bg, tokens.background);
            assert_eq!(tokens.host_tree_fg, tokens.foreground);
            assert_eq!(
                tokens.host_tree_muted,
                mix_srgb(tokens.foreground, tokens.background, 0.55)
            );
            assert_eq!(
                tokens.host_tree_separator,
                mix_srgb(tokens.foreground, tokens.background, 0.10)
            );
            assert_eq!(
                tokens.host_tree_row_hover,
                mix_srgb(tokens.foreground, tokens.background, 0.08)
            );
            assert_eq!(
                tokens.host_tree_row_active,
                mix_srgb(tokens.foreground, tokens.background, 0.14)
            );
            assert_eq!(
                tokens.host_tree_row_drop,
                mix_srgb(tokens.foreground, tokens.background, 0.20)
            );
            assert_eq!(
                tokens.host_tree_folder_fg,
                mix_srgb(tokens.foreground, tokens.background, 0.75)
            );

            // 04a-047: all 29 --nc-term-* vars written + unchanged-value short-circuit returns 0
            let mut var_store = TerminalAppearanceVarStore::default();
            assert_eq!(TERMINAL_APPEARANCE_VAR_KEYS.len(), 29);
            let first_writes = var_store.inject_terminal_appearance_vars(&domain_theme, true);
            assert_eq!(first_writes, 58); // 29 root + 29 chrome surface vars
            assert_eq!(var_store.root_theme_id.as_deref(), Some(id));
            assert_eq!(var_store.layer_chrome_theme_id.as_deref(), Some(id));
            assert_eq!(var_store.root_vars.len(), 29);
            assert_eq!(var_store.layer_chrome_vars.len(), 29);

            let repeat_writes = var_store.inject_terminal_appearance_vars(&domain_theme, true);
            assert_eq!(
                repeat_writes, 0,
                "identical theme re-injection must short-circuit with 0 mutations"
            );
            assert_eq!(
                var_store.inject_terminal_layer_chrome_surface_vars(&domain_theme),
                0
            );
        }
    }
}

pub(crate) fn dialog_chrome_colors(t: &super::NetcattyTokens) -> TerminalChromeColors {
        TerminalChromeColors {
            surface_bg: t.background,
            surface_fg: t.foreground,
            muted_fg: t.muted_foreground,
            border: t.border,
            topbar_bg: t.background,
            toolbar_btn_hover: t.muted,
            toolbar_btn_active: t.secondary,
            side_panel_bg: t.card,
            side_panel_border: t.border,
            host_tree_bg: t.card,
            host_tree_hover: t.secondary,
            host_tree_active: t.secondary,
            accent: t.primary,
            status_connected: t.status_connected,
            status_connecting: t.primary,
            status_disconnected: t.destructive,
        }
}
