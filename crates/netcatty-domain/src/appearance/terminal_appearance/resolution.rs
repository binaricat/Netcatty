use super::*;

/// Map a UI theme preset ID to its exact matching terminal theme ID.
pub fn get_terminal_theme_for_ui_theme(
    ui_theme_id: &str,
    resolved_theme: Option<TerminalThemeType>,
) -> Option<&'static str> {
    match resolved_theme {
        Some(TerminalThemeType::Light) => {
            lookup_pair(SYSTEM_LIGHT_UI_TO_TERMINAL_THEME, ui_theme_id)
                .or_else(|| lookup_core_ui_to_terminal(ui_theme_id))
        }
        Some(TerminalThemeType::Dark) => {
            lookup_pair(SYSTEM_DARK_UI_TO_TERMINAL_THEME, ui_theme_id)
                .or_else(|| lookup_core_ui_to_terminal(ui_theme_id))
        }
        None => lookup_core_ui_to_terminal(ui_theme_id),
    }
}

/// Reverse mapping payload when a user selects a follow-app terminal theme in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowAppTerminalThemeSelection {
    pub app_theme: TerminalThemeType,
    pub ui_theme_id: String,
}

/// Return all follow-app terminal theme IDs (optionally filtered by light/dark).
pub fn get_follow_app_terminal_theme_ids(filter: Option<TerminalThemeType>) -> Vec<&'static str> {
    let mut ids = Vec::with_capacity(124);
    let include_light = filter.is_none() || filter == Some(TerminalThemeType::Light);
    let include_dark = filter.is_none() || filter == Some(TerminalThemeType::Dark);
    if include_light {
        ids.extend(CORE_LIGHT_UI_TO_TERMINAL_THEME.iter().map(|(_, t)| *t));
    }
    if include_dark {
        ids.extend(CORE_DARK_UI_TO_TERMINAL_THEME.iter().map(|(_, t)| *t));
    }
    if include_light {
        ids.extend(SYSTEM_LIGHT_UI_TO_TERMINAL_THEME.iter().map(|(_, t)| *t));
    }
    if include_dark {
        ids.extend(SYSTEM_DARK_UI_TO_TERMINAL_THEME.iter().map(|(_, t)| *t));
    }
    ids
}

/// Return the app mode + UI preset ID corresponding to a follow-app terminal theme ID.
pub fn get_follow_app_terminal_theme_selection_update(
    theme_id: &str,
) -> Option<FollowAppTerminalThemeSelection> {
    for (ui, term) in CORE_LIGHT_UI_TO_TERMINAL_THEME
        .iter()
        .chain(SYSTEM_LIGHT_UI_TO_TERMINAL_THEME.iter())
    {
        if *term == theme_id {
            return Some(FollowAppTerminalThemeSelection {
                app_theme: TerminalThemeType::Light,
                ui_theme_id: (*ui).to_string(),
            });
        }
    }
    for (ui, term) in CORE_DARK_UI_TO_TERMINAL_THEME
        .iter()
        .chain(SYSTEM_DARK_UI_TO_TERMINAL_THEME.iter())
    {
        if *term == theme_id {
            return Some(FollowAppTerminalThemeSelection {
                app_theme: TerminalThemeType::Dark,
                ui_theme_id: (*ui).to_string(),
            });
        }
    }
    None
}

pub fn is_follow_app_terminal_theme_id(theme_id: &str) -> bool {
    get_follow_app_terminal_theme_selection_update(theme_id).is_some()
}

/// Inputs for `resolve_followed_terminal_theme_id` and `is_follow_app_theme_pick_settled`.
#[derive(Debug, Clone, Copy)]
pub struct FollowThemeResolutionArgs<'a> {
    pub resolved_theme: TerminalThemeType,
    pub light_ui_theme_id: &'a str,
    pub dark_ui_theme_id: &'a str,
    pub fallback_theme_id: &'a str,
}

/// Resolve which terminal theme ID to use while "Follow Application Theme" is enabled.
pub fn resolve_followed_terminal_theme_id(args: FollowThemeResolutionArgs<'_>) -> String {
    let active_ui_theme_id = match args.resolved_theme {
        TerminalThemeType::Dark => args.dark_ui_theme_id,
        TerminalThemeType::Light => args.light_ui_theme_id,
    };
    get_terminal_theme_for_ui_theme(active_ui_theme_id, Some(args.resolved_theme))
        .unwrap_or(args.fallback_theme_id)
        .to_string()
}

/// Resolve a follow-app sidebar pick using the target mode before `resolved_theme` catches up.
pub fn resolve_follow_app_terminal_theme_id(
    pending_terminal_theme_id: Option<&str>,
    args: FollowThemeResolutionArgs<'_>,
) -> String {
    if let Some(pending) = pending_terminal_theme_id {
        if is_follow_app_terminal_theme_id(pending) {
            return pending.to_string();
        }
    }
    resolve_followed_terminal_theme_id(args)
}

pub fn get_follow_app_theme_pick_expected_settled_id(
    pending_terminal_theme_id: &str,
) -> Option<String> {
    let selection = get_follow_app_terminal_theme_selection_update(pending_terminal_theme_id)?;
    Some(
        get_terminal_theme_for_ui_theme(&selection.ui_theme_id, Some(selection.app_theme))
            .unwrap_or(pending_terminal_theme_id)
            .to_string(),
    )
}

pub fn is_follow_app_theme_pick_settled(
    pending_terminal_theme_id: &str,
    args: FollowThemeResolutionArgs<'_>,
) -> bool {
    let Some(selection) = get_follow_app_terminal_theme_selection_update(pending_terminal_theme_id)
    else {
        return true;
    };
    if args.resolved_theme != selection.app_theme {
        return false;
    }
    let active_ui_theme_id = match selection.app_theme {
        TerminalThemeType::Dark => args.dark_ui_theme_id,
        TerminalThemeType::Light => args.light_ui_theme_id,
    };
    if active_ui_theme_id != selection.ui_theme_id {
        return false;
    }
    resolve_followed_terminal_theme_id(args) == pending_terminal_theme_id
}

/// Inputs for `resolve_manual_terminal_theme_id`.
#[derive(Debug, Clone, Copy)]
pub struct ManualThemeResolutionArgs<'a> {
    pub resolved_theme: TerminalThemeType,
    pub terminal_theme_dark_id: &'a str,
    pub terminal_theme_light_id: &'a str,
    pub light_ui_theme_id: &'a str,
    pub dark_ui_theme_id: &'a str,
    pub fallback_theme_id: &'a str,
}

pub fn resolve_manual_terminal_theme_id(args: ManualThemeResolutionArgs<'_>) -> String {
    let selected = match args.resolved_theme {
        TerminalThemeType::Dark => args.terminal_theme_dark_id,
        TerminalThemeType::Light => args.terminal_theme_light_id,
    };
    if !selected.is_empty() && selected != TERMINAL_THEME_AUTO {
        return selected.to_string();
    }
    args.fallback_theme_id.to_string()
}

/// Parsed HSL token (`hue: 0..360`, `saturation: 0..=100`, `lightness: 0..=100`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParsedHslToken {
    pub hue: f64,
    pub saturation: f64,
    pub lightness: f64,
}

/// Parse an official HSL component string (`"<h> <s>% <l>%"`, e.g. `"160 70% 40%"`).
pub fn parse_hsl_token(value: &str) -> Option<ParsedHslToken> {
    let mut parts = value.trim().split_whitespace();
    let h_str = parts.next()?;
    let s_str = parts.next()?.strip_suffix('%')?;
    let l_str = parts.next()?.strip_suffix('%')?;
    if parts.next().is_some() {
        return None;
    }
    let hue: f64 = h_str.parse().ok()?;
    let saturation: f64 = s_str.parse().ok()?;
    let lightness: f64 = l_str.parse().ok()?;
    if !hue.is_finite() || !saturation.is_finite() || !lightness.is_finite() {
        return None;
    }
    if !(0.0..=100.0).contains(&saturation) || !(0.0..=100.0).contains(&lightness) {
        return None;
    }
    Some(ParsedHslToken {
        hue: hue.rem_euclid(360.0),
        saturation,
        lightness,
    })
}

pub(super) fn to_hex_channel(value: f64) -> String {
    let clamped = value.clamp(0.0, 255.0).round() as u8;
    format!("{clamped:02x}")
}

/// Convert `ParsedHslToken` into `#rrggbb` hex string matching `domain/terminalAppearance.ts:hslToHex`.
pub fn hsl_to_hex(token: ParsedHslToken) -> String {
    let s = token.saturation / 100.0;
    let l = token.lightness / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = token.hue / 60.0;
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
    format!(
        "#{}{}{}",
        to_hex_channel((r + m) * 255.0),
        to_hex_channel((g + m) * 255.0),
        to_hex_channel((b + m) * 255.0)
    )
}

pub(super) fn terminal_selection_from_accent(
    accent: ParsedHslToken,
    theme_type: TerminalThemeType,
) -> ParsedHslToken {
    let lightness = match theme_type {
        TerminalThemeType::Dark => (accent.lightness * 0.55).clamp(18.0, 32.0),
        TerminalThemeType::Light => (accent.lightness + 42.0).clamp(72.0, 88.0),
    };
    ParsedHslToken {
        hue: accent.hue,
        saturation: accent.saturation,
        lightness,
    }
}

/// Apply a custom HSL accent to a terminal theme's `cursor` and `selection` colors.
pub fn apply_custom_accent_to_terminal_theme(
    theme: &TerminalTheme,
    accent_mode: AccentModeKind,
    custom_accent: &str,
) -> TerminalTheme {
    if accent_mode != AccentModeKind::Custom {
        return theme.clone();
    }
    let Some(accent) = parse_hsl_token(custom_accent) else {
        return theme.clone();
    };
    let mut next = theme.clone();
    next.colors.cursor = hsl_to_hex(accent);
    next.colors.selection = hsl_to_hex(terminal_selection_from_accent(accent, theme.theme_type));
    next
}

/// Official 14 UI-matched terminal theme IDs hidden from the standard manual list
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

/// Official terminal font definitions (`infrastructure/config/fonts.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalFontDef {
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub description: &'static str,
}

pub const DEFAULT_FONT_SIZE: f32 = 14.0;
pub const MIN_FONT_SIZE: f32 = 10.0;
pub const MAX_FONT_SIZE: f32 = 32.0;
pub const TERMINAL_FONT_AUTO: &str = "auto";

/// All 33 built-in monospace terminal fonts matching `infrastructure/config/fonts.ts`.
pub const TERMINAL_FONTS: &[TerminalFontDef] = &[
    TerminalFontDef { id: "menlo", name: "Menlo", family: "Menlo", description: "macOS system font, clean and professional" },
    TerminalFontDef { id: "monaco", name: "Monaco", family: "Monaco", description: "Classic monospace, excellent readability" },
    TerminalFontDef { id: "consolas", name: "Consolas", family: "Consolas", description: "Windows-style monospace, clear and compact" },
    TerminalFontDef { id: "courier-new", name: "Courier New", family: "Courier New", description: "Classic typewriter style, universal support" },
    TerminalFontDef { id: "source-code-pro", name: "Source Code Pro", family: "Source Code Pro", description: "Adobe's professional programming font" },
    TerminalFontDef { id: "fira-code", name: "Fira Code", family: "Fira Code", description: "Monospace font with programming ligatures" },
    TerminalFontDef { id: "fira-mono", name: "Fira Mono", family: "Fira Mono", description: "Clean monospace without ligatures" },
    TerminalFontDef { id: "inconsolata", name: "Inconsolata", family: "Inconsolata", description: "Elegant and readable monospace font" },
    TerminalFontDef { id: "dejavu-sans-mono", name: "DejaVu Sans Mono", family: "DejaVu Sans Mono", description: "Wide character support, very readable" },
    TerminalFontDef { id: "liberation-mono", name: "Liberation Mono", family: "Liberation Mono", description: "Open source monospace font, Courier alternative" },
    TerminalFontDef { id: "jetbrains-mono", name: "JetBrains Mono", family: "JetBrains Mono", description: "Professional font designed for IDEs" },
    TerminalFontDef { id: "victor-mono", name: "Victor Mono", family: "Victor Mono", description: "Stylish monospace with italic support" },
    TerminalFontDef { id: "cascadia-code", name: "Cascadia Code", family: "Cascadia Code", description: "Microsoft's modern monospace font" },
    TerminalFontDef { id: "cascadia-mono", name: "Cascadia Mono", family: "Cascadia Mono", description: "Cascadia without ligatures" },
    TerminalFontDef { id: "droid-sans-mono", name: "Droid Sans Mono", family: "Droid Sans Mono", description: "Google's Droid monospace font" },
    TerminalFontDef { id: "ubuntu-mono", name: "Ubuntu Mono", family: "Ubuntu Mono", description: "Ubuntu's official monospace font" },
    TerminalFontDef { id: "roboto-mono", name: "Roboto Mono", family: "Roboto Mono", description: "Google's Roboto monospace variant" },
    TerminalFontDef { id: "ibm-plex-mono", name: "IBM Plex Mono", family: "IBM Plex Mono", description: "IBM's professional monospace font" },
    TerminalFontDef { id: "space-mono", name: "Space Mono", family: "Space Mono", description: "Geometric monospace with strong personality" },
    TerminalFontDef { id: "input-mono", name: "Input Mono", family: "Input Mono", description: "Designed specifically for coding" },
    TerminalFontDef { id: "hack", name: "Hack", family: "Hack", description: "Designed for source code, excellent in terminals" },
    TerminalFontDef { id: "anonymous-pro", name: "Anonymous Pro", family: "Anonymous Pro", description: "Designed for coding and terminal use" },
    TerminalFontDef { id: "programmer-fonts", name: "Programmer Fonts", family: "Programmer Fonts", description: "Optimized for programming with clear glyphs" },
    TerminalFontDef { id: "pt-mono", name: "PT Mono", family: "PT Mono", description: "ParaType's monospace font" },
    TerminalFontDef { id: "iosevka", name: "Iosevka", family: "Iosevka", description: "Highly customizable monospace font" },
    TerminalFontDef { id: "ioskeley-mono", name: "Ioskeley Mono", family: "Ioskeley Mono", description: "Iosevka variant mimicking Berkeley Mono style" },
    TerminalFontDef { id: "mononoki", name: "Mononoki", family: "Mononoki", description: "Crisp and clear monospace with ligatures" },
    TerminalFontDef { id: "go-mono", name: "Go Mono", family: "Go Mono", description: "Google Go's monospace font" },
    TerminalFontDef { id: "overpass-mono", name: "Overpass Mono", family: "Overpass Mono", description: "Open source monospace with good coverage" },
    TerminalFontDef { id: "sarasa-mono-sc", name: "Sarasa Mono SC", family: "Sarasa Mono SC", description: "Iosevka + Source Han Sans (Simplified Chinese), 2:1 monospace" },
    TerminalFontDef { id: "sarasa-mono-tc", name: "Sarasa Mono TC", family: "Sarasa Mono TC", description: "Iosevka + Source Han Sans (Traditional Chinese), 2:1 monospace" },
    TerminalFontDef { id: "maple-mono-cn", name: "Maple Mono CN", family: "Maple Mono CN", description: "Maple Mono with unified Latin + Simplified Chinese metrics" },
    TerminalFontDef { id: "lxgw-wenkai-mono", name: "LXGW WenKai Mono", family: "LXGW WenKai Mono", description: "Monospace Kaishu (regular-script) derived from Fontworks Klee One" },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableTerminalFont {
    pub id: String,
    pub name: String,
    pub family: String,
    pub description: String,
}

/// Match lib/localFonts.ts and fontStore.ts. Preserve the native family spelling
/// for painting and the Electron local-* identifier for persisted settings.
pub fn available_terminal_fonts(
    installed: impl IntoIterator<Item = impl AsRef<str>>,
) -> Vec<AvailableTerminalFont> {
    use std::collections::HashSet;
    const KNOWN: &[&str] = &[
        "iosevka",
        "hack",
        "consolas",
        "menlo",
        "monaco",
        "inconsolata",
        "mononoki",
        "fantasque sans mono",
        "anonymous pro",
        "liberation mono",
        "dejavu sans mono",
        "droid sans mono",
        "ubuntu mono",
        "roboto mono",
        "source code pro",
        "fira code",
        "fira mono",
        "jetbrains mono",
        "cascadia code",
        "cascadia mono",
        "victor mono",
        "ibm plex mono",
        "sf mono",
        "sfmono",
        "operator mono",
        "input mono",
        "pragmata pro",
        "berkeley mono",
        "monaspace",
        "geist mono",
        "comic mono",
        "courier",
        "courier new",
        "lucida console",
        "pt mono",
        "overpass mono",
        "space mono",
        "go mono",
        "noto sans mono",
        "sarasa mono",
        "maple mono",
        "meslolgs nf",
        "symbols nerd font mono",
        "symbols nerd font",
        "fixedsys",
    ];
    const INDICATORS: &[&str] = &["mono", "monospace", "code", "terminal", "console"];
    let mut fonts: Vec<_> = TERMINAL_FONTS
        .iter()
        .map(|f| AvailableTerminalFont {
            id: f.id.into(),
            name: f.name.into(),
            family: f.family.into(),
            description: f.description.into(),
        })
        .collect();
    let mut seen: HashSet<String> = fonts.iter().map(|f| f.name.to_lowercase()).collect();
    for family in installed {
        let name = family.as_ref().trim();
        let lower = name.to_lowercase();
        let monospace = KNOWN.iter().any(|known| {
            lower
                .strip_prefix(known)
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(' '))
        }) || INDICATORS.iter().any(|indicator| {
            lower == *indicator
                || lower.ends_with(&format!(" {indicator}"))
                || lower.ends_with(&format!("-{indicator}"))
                || lower.contains(&format!(" {indicator} "))
        });
        if monospace && seen.insert(lower) {
            fonts.push(AvailableTerminalFont {
                id: if name.starts_with("local-") {
                    name.to_owned()
                } else {
                    format!("local-{name}")
                },
                name: name.into(),
                family: name.into(),
                description: format!("Local font: {name}"),
            });
        }
    }
    fonts
}

pub fn find_terminal_font(id_or_name: &str) -> Option<&'static TerminalFontDef> {
    TERMINAL_FONTS
        .iter()
        .find(|f| f.id == id_or_name || f.name.eq_ignore_ascii_case(id_or_name))
}

/// Platform bucket for default terminal font selection (`infrastructure/config/fonts.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontPlatform {
    Darwin,
    Win32,
    Linux,
}

pub fn detect_font_platform(navigator_platform: &str) -> FontPlatform {
    let lower = navigator_platform.to_ascii_lowercase();
    if lower.contains("win") && !lower.contains("darwin") {
        FontPlatform::Win32
    } else if lower.contains("mac") || lower.contains("darwin")
        || lower.contains("iphone")
        || lower.contains("ipad")
        || lower.contains("ipod")
    {
        FontPlatform::Darwin
    } else {
        FontPlatform::Linux
    }
}

pub const fn get_default_terminal_font_id_for_platform(platform: FontPlatform) -> &'static str {
    match platform {
        FontPlatform::Win32 => "consolas",
        FontPlatform::Linux => "dejavu-sans-mono",
        FontPlatform::Darwin => "menlo",
    }
}

pub fn resolve_terminal_font_family_id(
    id: Option<&str>,
    navigator_platform: &str,
) -> String {
    if let Some(id) = id.filter(|s| !s.is_empty() && *s != TERMINAL_FONT_AUTO) {
        return id.to_string();
    }
    get_default_terminal_font_id_for_platform(detect_font_platform(navigator_platform)).to_string()
}

/// Whether two terminal font IDs resolve to the same concrete font on `navigator_platform`
/// (`infrastructure/config/fonts.ts:isSameResolvedTerminalFont`).
pub fn is_same_resolved_terminal_font(
    a: Option<&str>,
    b: Option<&str>,
    navigator_platform: &str,
) -> bool {
    resolve_terminal_font_family_id(a, navigator_platform)
        == resolve_terminal_font_family_id(b, navigator_platform)
}

pub fn is_deprecated_primary_font_id(font_id: Option<&str>) -> bool {
    matches!(
        font_id,
        Some("pingfang-sc" | "microsoft-yahei" | "comic-sans-ms")
    )
}

/// Origin of a zoom gesture, matching TerminalLayer's per-session font-size callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontZoomTarget {
    Session,
    Global,
    Host,
}

pub fn font_zoom_target(
    in_workspace: bool,
    ephemeral_session: bool,
    local_terminal: bool,
    effective: Option<&Host>,
    raw: Option<&Host>,
) -> Option<FontZoomTarget> {
    if in_workspace || ephemeral_session {
        return Some(FontZoomTarget::Session);
    }
    // A new local shell has a synthetic local Host in Electron and no host record in GPUI.
    if local_terminal {
        return Some(FontZoomTarget::Global);
    }
    let host = effective?;
    if host.id.starts_with("local-")
        || host
            .protocol
            .as_ref()
            .is_some_and(|p| p.as_str() == "local")
        || raw.is_none()
    {
        return Some(FontZoomTarget::Global);
    }
    Some(if is_saved_vault_host(raw) {
        FontZoomTarget::Host
    } else {
        FontZoomTarget::Session
    })
}

/// Whether a host is a persisted vault host (`domain/ephemeralHosts.ts:isSavedVaultHost`).
pub fn is_saved_vault_host(host: Option<&Host>) -> bool {
    host.is_some_and(|h| !h.is_ephemeral())
}

