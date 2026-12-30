use super::*;

/// Resolved terminal visual bundle ready for immediate GPUI rendering across terminal canvas,
/// toolbar, compose bar, search bar, top tabs, side panel, and host tree.
#[derive(Debug, Clone)]
pub struct ResolvedTerminalVisual {
    pub theme_id: String,
    pub theme: TerminalTheme,
    pub palette: TerminalPalette,
    pub chrome: TerminalChromeColors,
    pub surfaces: TerminalSurfaceColors,
    pub source: &'static str,
}

impl ResolvedTerminalVisual {
    pub fn from_theme(theme: TerminalTheme, source: &'static str) -> Self {
        let palette = theme.palette();
        let surfaces = theme.surface_colors();
        let chrome = theme.chrome_colors();
        Self {
            theme_id: theme.id.clone(),
            theme,
            palette,
            chrome,
            surfaces,
            source,
        }
    }
}

/// Live GPUI Global observable published by `AppearanceStore` on every UI theme,
/// `followAppTerminalTheme`, accent, manual theme, custom theme, or user-intent change.
///
/// Any GPUI view (`TerminalView`, `TerminalPane`, `TopTabs`, `NetcattyShell`, `ThemeSidePanel`)
/// can subscribe via:
/// ```ignore
/// cx.observe_global::<GlobalTerminalAppearance>(|this, cx| {
///     cx.notify();
/// })
/// ```
/// and immediately re-render with live resolved colors so terminal canvases and bars never go stale.
#[derive(Debug, Clone)]
pub struct GlobalTerminalAppearance {
    pub app_dialog_colors: Option<TerminalChromeColors>,
    pub protected_dialog_colors: Option<TerminalChromeColors>,
    pub revision: u64,
    pub follow_app_terminal_theme: bool,
    pub resolved_is_dark: bool,
    pub light_ui_theme_id: String,
    pub dark_ui_theme_id: String,
    pub accent_mode_custom: bool,
    pub custom_accent: String,
    pub terminal_theme_id: String,
    pub terminal_theme_dark_id: String,
    pub terminal_theme_light_id: String,
    pub terminal_font_family_id: String,
    pub terminal_font_family: String,
    pub terminal_font_size: f32,
    pub terminal_font_weight: u16,
    pub text_options:typography::TerminalTextOptions,
    pub custom_themes: Vec<TerminalTheme>,
    pub active_intent_theme_id: Option<String>,
    pub active_intent_scope_host_id: Option<String>,
    pub global: ResolvedTerminalVisual,
}

impl Global for GlobalTerminalAppearance {}

impl Default for GlobalTerminalAppearance {
    fn default() -> Self {
        let base = default_dark_theme();
        let global = ResolvedTerminalVisual::from_theme(base, "manual-global");
        Self {
            app_dialog_colors:None,
            protected_dialog_colors:None,
            revision: 0,
            follow_app_terminal_theme: false,
            resolved_is_dark: true,
            light_ui_theme_id: "snow".to_string(),
            dark_ui_theme_id: "midnight".to_string(),
            accent_mode_custom: false,
            custom_accent: String::new(),
            terminal_theme_id: "netcatty-dark".to_string(),
            terminal_theme_dark_id: "auto".to_string(),
            terminal_theme_light_id: "auto".to_string(),
            terminal_font_family_id: "jetbrains-mono".to_string(),
            terminal_font_family: "JetBrains Mono".to_string(),
            terminal_font_size: 14.0,
            terminal_font_weight: 400,
            text_options:Default::default(),
            custom_themes: Vec::new(),
            active_intent_theme_id: None,
            active_intent_scope_host_id: None,
            global,
        }
    }
}

impl GlobalTerminalAppearance {
    /// Read the active `GlobalTerminalAppearance` from GPUI `App` (falling back to defaults).
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    /// Look up a theme by ID across built-in 198 themes and user custom themes.
    pub fn find_theme(&self, id: &str) -> Option<TerminalTheme> {
        theme_by_id(id).or_else(|| self.custom_themes.iter().find(|t| t.id == id).cloned())
    }

    /// Resolve effective visual appearance for a specific host (or ephemeral session),
    /// matching `domain/terminalAppearanceRuntime.ts:resolveTerminalAppearance`.
    pub fn resolve_for_host(
        &self,
        host_id: Option<&str>,
        host_theme_override: Option<bool>,
        host_theme: Option<&str>,
        is_ephemeral: bool,
    ) -> ResolvedTerminalVisual {
        let (theme_id, source): (String, &'static str) = if self.follow_app_terminal_theme {
            if let Some(ref intent_id) = self.active_intent_theme_id {
                if is_follow_app_terminal_theme_id(intent_id) {
                    (intent_id.clone(), "intent")
                } else {
                    (self.resolve_followed_id(), "follow-app")
                }
            } else {
                (self.resolve_followed_id(), "follow-app")
            }
        } else {
            let intent_match = self.active_intent_theme_id.as_ref().and_then(|intent_id| {
                match self.active_intent_scope_host_id.as_deref() {
                    None if is_ephemeral || host_id.is_none() => Some(intent_id.clone()),
                    Some(scoped) if host_id == Some(scoped) => Some(intent_id.clone()),
                    _ => None,
                }
            });
            if let Some(intent_id) = intent_match {
                (intent_id, "intent")
            } else {
                let global_id = self.resolve_manual_global_id();
                let has_override = !is_ephemeral
                    && host_id.is_some()
                    && (host_theme_override == Some(true)
                        || (host_theme_override.is_none()
                            && host_theme.is_some_and(|t| !t.trim().is_empty())));
                if has_override {
                    if let Some(ht) = host_theme.filter(|t| !t.trim().is_empty()) {
                        if ht != global_id {
                            (ht.to_string(), "host-override")
                        } else {
                            (global_id, "manual-global")
                        }
                    } else {
                        (global_id, "manual-global")
                    }
                } else {
                    (global_id, "manual-global")
                }
            }
        };

        self.visual_for_theme_id(&theme_id, source)
    }

    /// A recording whose original theme has been removed uses the current terminal palette.
    pub fn visual_for_log(&self, recorded: Option<&str>) -> ResolvedTerminalVisual {
        recorded.filter(|id| self.find_theme(id).is_some())
            .map(|id| self.visual_for_theme_id(id, "log"))
            .unwrap_or_else(|| self.global.clone())
    }

    pub fn visual_for_theme_id(&self, theme_id: &str, source: &'static str) -> ResolvedTerminalVisual {
        let base = self.find_theme(theme_id).unwrap_or_else(default_dark_theme);
        let accented =
            apply_custom_accent_to_theme(&base, self.accent_mode_custom, &self.custom_accent);
        let mut visual = ResolvedTerminalVisual::from_theme(accented, source);
        visual.theme_id = theme_id.to_owned();
        visual
    }

    fn resolve_followed_id(&self) -> String {
        let active_ui_id = if self.resolved_is_dark {
            self.dark_ui_theme_id.as_str()
        } else {
            self.light_ui_theme_id.as_str()
        };
        get_terminal_theme_for_ui_theme(active_ui_id, self.resolved_is_dark)
            .unwrap_or(&self.terminal_theme_id)
            .to_string()
    }

    fn resolve_manual_global_id(&self) -> String {
        let selected = if self.resolved_is_dark {
            self.terminal_theme_dark_id.as_str()
        } else {
            self.terminal_theme_light_id.as_str()
        };
        if !selected.is_empty() && selected != "auto" {
            selected.to_string()
        } else {
            self.terminal_theme_id.clone()
        }
    }
}

/// Resolve effective terminal theme when `followAppTerminalTheme` is enabled.
pub fn follow_app_terminal_theme(
    app_is_dark: bool,
    dark_theme_id: Option<&str>,
    light_theme_id: Option<&str>,
) -> TerminalTheme {
    if app_is_dark {
        dark_theme_id
            .and_then(theme_by_id)
            .unwrap_or_else(default_dark_theme)
    } else {
        light_theme_id
            .and_then(theme_by_id)
            .unwrap_or_else(default_light_theme)
    }
}

/// Resolve the active terminal theme honoring `follow_app_terminal_theme`.
pub fn resolve_terminal_theme(
    follow_app_theme: bool,
    app_is_dark: bool,
    selected_theme_id: Option<&str>,
) -> TerminalTheme {
    if follow_app_theme {
        let preferred_dark = selected_theme_id.filter(|id| {
            theme_by_id(id).is_some_and(|t| t.is_dark)
        });
        let preferred_light = selected_theme_id.filter(|id| {
            theme_by_id(id).is_some_and(|t| !t.is_dark)
        });
        follow_app_terminal_theme(app_is_dark, preferred_dark, preferred_light)
    } else {
        selected_theme_id
            .and_then(theme_by_id)
            .unwrap_or_else(default_dark_theme)
    }
}

/// Resolve an `alacritty_terminal` / `vte::ansi::Color` to GPUI `Hsla`.
pub fn resolve_ansi_color(
    color: vte::ansi::Color,
    palette: &TerminalPalette,
    bold_as_bright: bool,
    is_bold: bool,
    is_dim: bool,
) -> Hsla {
    use vte::ansi::{Color, NamedColor};
    let mut resolved = match color {
        Color::Spec(rgb) => Rgba {
            r: rgb.r as f32 / 255.0,
            g: rgb.g as f32 / 255.0,
            b: rgb.b as f32 / 255.0,
            a: 1.0,
        }
        .into(),
        Color::Indexed(idx) => {
            if idx < 16 {
                let effective = if bold_as_bright && is_bold && idx < 8 {
                    idx + 8
                } else {
                    idx
                };
                palette.ansi[effective as usize]
            } else if idx < 232 {
                let c = idx - 16;
                let r = c / 36;
                let g = (c / 6) % 6;
                let b = c % 6;
                let to_u8 = |v: u8| if v == 0 { 0u8 } else { 55 + v * 40 };
                Rgba {
                    r: to_u8(r) as f32 / 255.0,
                    g: to_u8(g) as f32 / 255.0,
                    b: to_u8(b) as f32 / 255.0,
                    a: 1.0,
                }
                .into()
            } else {
                let gray = 8 + (idx - 232) * 10;
                Rgba {
                    r: gray as f32 / 255.0,
                    g: gray as f32 / 255.0,
                    b: gray as f32 / 255.0,
                    a: 1.0,
                }
                .into()
            }
        }
        Color::Named(named) => match named {
            NamedColor::Black => {
                if bold_as_bright && is_bold {
                    palette.ansi[8]
                } else {
                    palette.ansi[0]
                }
            }
            NamedColor::Red => {
                if bold_as_bright && is_bold {
                    palette.ansi[9]
                } else {
                    palette.ansi[1]
                }
            }
            NamedColor::Green => {
                if bold_as_bright && is_bold {
                    palette.ansi[10]
                } else {
                    palette.ansi[2]
                }
            }
            NamedColor::Yellow => {
                if bold_as_bright && is_bold {
                    palette.ansi[11]
                } else {
                    palette.ansi[3]
                }
            }
            NamedColor::Blue => {
                if bold_as_bright && is_bold {
                    palette.ansi[12]
                } else {
                    palette.ansi[4]
                }
            }
            NamedColor::Magenta => {
                if bold_as_bright && is_bold {
                    palette.ansi[13]
                } else {
                    palette.ansi[5]
                }
            }
            NamedColor::Cyan => {
                if bold_as_bright && is_bold {
                    palette.ansi[14]
                } else {
                    palette.ansi[6]
                }
            }
            NamedColor::White => {
                if bold_as_bright && is_bold {
                    palette.ansi[15]
                } else {
                    palette.ansi[7]
                }
            }
            NamedColor::BrightBlack | NamedColor::DimBlack => palette.ansi[8],
            NamedColor::BrightRed | NamedColor::DimRed => palette.ansi[9],
            NamedColor::BrightGreen | NamedColor::DimGreen => palette.ansi[10],
            NamedColor::BrightYellow | NamedColor::DimYellow => palette.ansi[11],
            NamedColor::BrightBlue | NamedColor::DimBlue => palette.ansi[12],
            NamedColor::BrightMagenta | NamedColor::DimMagenta => palette.ansi[13],
            NamedColor::BrightCyan | NamedColor::DimCyan => palette.ansi[14],
            NamedColor::BrightWhite | NamedColor::DimWhite => palette.ansi[15],
            NamedColor::Foreground => {
                if is_bold {
                    palette.foreground_intense
                } else {
                    palette.foreground
                }
            }
            NamedColor::BrightForeground => palette.foreground_intense,
            NamedColor::DimForeground => {
                let mut c = palette.foreground;
                c.a *= 0.65;
                c
            }
            NamedColor::Background => palette.background,
            NamedColor::Cursor => palette.cursor,
        },
    };
    if is_dim {
        resolved.a *= 0.65;
    }
    resolved
}

/// Parse `#RRGGBB`, `#RGB`, or `#RRGGBBAA` hex color string into `Hsla`.
pub fn parse_hex_hsla(input: &str) -> Option<Hsla> {
    let hex = input.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let (r, g, b, a) = match hex.len() {
        3 | 4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = if hex.len() == 4 { u8::from_str_radix(&hex[3..4],16).ok()? * 17 } else { 255 };
            (r, g, b, a)
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            (r, g, b, 255u8)
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            (r, g, b, a)
        }
        _ => return None,
    };
    Some(
        Rgba {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
        .into(),
    )
}

pub fn hex_rgb(hex: u32) -> Hsla {
    rgba((hex << 8) | 0xff).into()
}

