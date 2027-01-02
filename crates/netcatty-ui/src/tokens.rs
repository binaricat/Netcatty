//! Official Netcatty design-system tokens (`index.css`, `index.html`, `uiThemes.ts`).
//!
//! Global radius scale (`--radius: 0.65rem` = `10.4px`):
//! - `RADIUS_XL` (`12.0px`): section cards, aside surfaces, AI composer, dialogs, soft cards
//! - `RADIUS_LG` (`10.4px`): standard cards, segmented controls, user chat bubbles (`8px`..`10.4px`)
//! - `RADIUS_MD` (`8.4px`): buttons, inputs, textareas, selects, comboboxes, popovers, icon buttons
//! - `RADIUS_SM` (`6.4px`): menu items, compact pills, tool-call cards (`6px`)

use gpui_kit::{BoxShadow, Edges, FontFeatures, Hsla, Pixels, hsla, point, px, rgb};

pub fn tabular_numbers() -> FontFeatures {
    static FEATURES: std::sync::LazyLock<FontFeatures> =
        std::sync::LazyLock::new(|| FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));
    FEATURES.clone()
}

/// Space a clipped parent must leave around a GPUI drop shadow. GPUI expands the
/// offset, spread-adjusted shape by three blur radii in paint_drop_shadows.
pub fn shadow_outsets(shadows: &[BoxShadow]) -> Edges<Pixels> {
    let mut edges = Edges::<Pixels>::default();
    for shadow in shadows.iter().filter(|s| !s.inset) {
        let blur = shadow.spread_radius + shadow.blur_radius * 3.;
        edges.left = edges.left.max(blur - shadow.offset.x);
        edges.right = edges.right.max(blur + shadow.offset.x);
        edges.top = edges.top.max(blur - shadow.offset.y);
        edges.bottom = edges.bottom.max(blur + shadow.offset.y);
    }
    edges
}

/// Official base radius `--radius: 0.65rem` (`10.4px` at 16px root font-size).
pub const RADIUS_BASE: f32 = 10.4;
/// `rounded-xl` (`12px`).
pub const RADIUS_XL: f32 = 12.0;
/// `rounded-lg` (`var(--radius)` = `10.4px`).
pub const RADIUS_LG: f32 = RADIUS_BASE;
/// `rounded-md` (`calc(var(--radius) - 2px)` = `8.4px`).
pub const RADIUS_MD: f32 = RADIUS_BASE - 2.0;
/// `rounded-sm` (`calc(var(--radius) - 4px)` = `6.4px`).
pub const RADIUS_SM: f32 = RADIUS_BASE - 4.0;
/// Pill / full circle radius.
pub const RADIUS_FULL: f32 = 9999.0;

pub const UI_FONT_FAMILY: &str = "Mona Sans";
pub const MONO_FONT_FAMILY: &str = "JetBrains Mono";

// Semantic Tailwind 500/400 status accents shared across Vault, Controls, and AI panels.
pub const EMERALD_500: u32 = 0x10B981;
pub const EMERALD_400: u32 = 0x34D399;
pub const AMBER_500: u32 = 0xF59E0B;
pub const AMBER_400: u32 = 0xFBBF24;
pub const YELLOW_500: u32 = 0xEAB308;
pub const ROSE_500: u32 = 0xF43F5E;
pub const RED_500: u32 = 0xEF4444;
pub const RED_400: u32 = 0xF87171;
pub const GREEN_500: u32 = 0x22C55E;
pub const GREEN_400: u32 = 0x4ADE80;
pub const SKY_500: u32 = 0x0EA5E9;
pub const BLUE_400: u32 = 0x60A5FA;
pub const VIOLET_500: u32 = 0x8B5CF6;
pub const VIOLET_400: u32 = 0xA78BFA;

/// All 19 official Netcatty semantic UI tokens plus theme polarity.
///
/// Surface hierarchy rule (matches official Netcatty JSX/CSS):
/// - Root/Aside/Dialog canvas: `background`
/// - Section/Setting cards on canvas: `card` + `border` (typically `border.alpha(0.6)`)
/// - Editable controls (`Input`, `Textarea`, `Select`, `Combobox`) inside `card`:
///   `background` + `border_1` + `input` border — NEVER flat `secondary` grey boxes!
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiTokens {
    pub is_dark: bool,
    /// Fixed host palette required inside a plugin-themed security surface.
    pub plugin_security_contrast: Option<bool>,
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
}

impl UiTokens {
    pub fn from_plugin_palette(palette: &netcatty_domain::plugin_theme::Palette) -> Self {
        let color = |k: &str| rgb(palette.colors[k]).into();
        Self {
            is_dark: palette.dark,
            plugin_security_contrast: None,
            background: color("background"),
            foreground: color("foreground"),
            card: color("card"),
            card_foreground: color("cardForeground"),
            popover: color("popover"),
            popover_foreground: color("popoverForeground"),
            primary: color("primary"),
            primary_foreground: color("primaryForeground"),
            secondary: color("secondary"),
            secondary_foreground: color("secondaryForeground"),
            muted: color("muted"),
            muted_foreground: color("mutedForeground"),
            accent: color("accent"),
            accent_foreground: color("accentForeground"),
            destructive: color("destructive"),
            destructive_foreground: color("destructiveForeground"),
            border: color("border"),
            input: color("input"),
            ring: color("ring"),
        }
    }

    pub fn security_surface(self) -> Self {
        match self.plugin_security_contrast {
            Some(contrast) => Self::from_plugin_palette(
                &netcatty_domain::plugin_theme::host_palette(self.is_dark, contrast),
            ),
            None => self,
        }
    }

    /// Official Light default palette (`:root` / `snow` in `index.css`).
    pub fn light_snow() -> Self {
        Self {
            is_dark: false,
            plugin_security_contrast: None,
            background: hsl_deg(216.0, 0.33, 0.96),
            foreground: hsl_deg(222.0, 0.47, 0.11),
            card: hsl_deg(0.0, 0.0, 1.0),
            card_foreground: hsl_deg(222.0, 0.47, 0.11),
            popover: hsl_deg(0.0, 0.0, 1.0),
            popover_foreground: hsl_deg(222.0, 0.47, 0.11),
            primary: hsl_deg(208.0, 1.0, 0.50),
            primary_foreground: hsl_deg(0.0, 0.0, 1.0),
            secondary: hsl_deg(220.0, 0.16, 0.90),
            secondary_foreground: hsl_deg(222.0, 0.47, 0.11),
            muted: hsl_deg(220.0, 0.16, 0.90),
            muted_foreground: hsl_deg(220.0, 0.10, 0.45),
            accent: hsl_deg(220.0, 0.16, 0.90),
            accent_foreground: hsl_deg(222.0, 0.47, 0.11),
            destructive: hsl_deg(0.0, 0.84, 0.60),
            destructive_foreground: hsl_deg(0.0, 0.0, 0.98),
            border: hsl_deg(220.0, 0.16, 0.82),
            input: hsl_deg(220.0, 0.16, 0.82),
            ring: hsl_deg(208.0, 1.0, 0.50),
        }
    }

    /// Official Dark default palette (`.dark` / `midnight` in `index.css`).
    pub fn dark_midnight() -> Self {
        Self {
            is_dark: true,
            plugin_security_contrast: None,
            background: hsl_deg(220.0, 0.28, 0.08),
            foreground: hsl_deg(210.0, 0.40, 0.98),
            card: hsl_deg(220.0, 0.22, 0.12),
            card_foreground: hsl_deg(210.0, 0.40, 0.98),
            popover: hsl_deg(220.0, 0.22, 0.12),
            popover_foreground: hsl_deg(210.0, 0.40, 0.98),
            primary: hsl_deg(200.0, 1.0, 0.61),
            primary_foreground: hsl_deg(222.0, 0.47, 0.11),
            secondary: hsl_deg(220.0, 0.16, 0.16),
            secondary_foreground: hsl_deg(210.0, 0.40, 0.98),
            muted: hsl_deg(220.0, 0.16, 0.16),
            muted_foreground: hsl_deg(220.0, 0.10, 0.70),
            accent: hsl_deg(220.0, 0.16, 0.16),
            accent_foreground: hsl_deg(210.0, 0.40, 0.98),
            destructive: hsl_deg(0.0, 0.63, 0.50),
            destructive_foreground: hsl_deg(210.0, 0.40, 0.98),
            border: hsl_deg(220.0, 0.22, 0.18),
            input: hsl_deg(220.0, 0.22, 0.18),
            ring: hsl_deg(200.0, 1.0, 0.61),
        }
    }

    pub fn radius_xl(&self) -> Pixels {
        px(RADIUS_XL)
    }

    pub fn radius_lg(&self) -> Pixels {
        px(RADIUS_LG)
    }

    pub fn radius_md(&self) -> Pixels {
        px(RADIUS_MD)
    }

    pub fn radius_sm(&self) -> Pixels {
        px(RADIUS_SM)
    }

    pub fn subtle_hover(&self) -> Hsla {
        if self.is_dark {
            hsla(0.0, 0.0, 1.0, 0.06)
        } else {
            self.accent.alpha(0.65)
        }
    }

    /// Readable hover background for interactive rows inside popovers, menus, and lists.
    /// In dark mode, `muted`/`accent` sit only ~4% above `popover`, so low-alpha overlays
    /// become nearly invisible; blending `foreground` guarantees clear separation on all dark palettes.
    pub fn list_item_hover_bg(&self) -> Hsla {
        if self.is_dark {
            self.foreground.alpha(0.11)
        } else {
            self.foreground.alpha(0.07)
        }
    }

    /// Distinct highlight for keyboard-active or currently selected items in pickers, menus, and lists.
    pub fn list_item_active_bg(&self) -> Hsla {
        if self.is_dark {
            self.primary.alpha(0.22)
        } else {
            self.primary.alpha(0.14)
        }
    }

    pub fn emerald(&self) -> Hsla {
        rgb(if self.is_dark { EMERALD_400 } else { EMERALD_500 }).into()
    }

    pub fn amber(&self) -> Hsla {
        rgb(if self.is_dark { AMBER_400 } else { AMBER_500 }).into()
    }

    pub fn yellow(&self) -> Hsla {
        rgb(YELLOW_500).into()
    }

    pub fn green(&self) -> Hsla {
        rgb(if self.is_dark { GREEN_400 } else { GREEN_500 }).into()
    }

    pub fn red(&self) -> Hsla {
        rgb(if self.is_dark { RED_400 } else { RED_500 }).into()
    }

    pub fn rose(&self) -> Hsla {
        rgb(ROSE_500).into()
    }

    pub fn sky(&self) -> Hsla {
        rgb(if self.is_dark { BLUE_400 } else { SKY_500 }).into()
    }

    pub fn violet(&self) -> Hsla {
        rgb(if self.is_dark { VIOLET_400 } else { VIOLET_500 }).into()
    }

    /// Standard subtle card shadow (Tailwind `shadow-sm`).
    pub fn card_shadow(&self) -> Vec<BoxShadow> {
        let shadow = |blur, spread| BoxShadow {
            color: hsla(0., 0., 0., 0.1),
            offset: point(px(0.), px(1.)),
            blur_radius: px(blur),
            spread_radius: px(spread),
            inset: false,
        };
        vec![shadow(3., 0.), shadow(2., -1.)]
    }

    /// Official `.soft-card` layered shadow (`index.css`: `0 4px 12px hsl(var(--foreground) / 0.06)` + crisp 1px contact).
    pub fn soft_card_shadow(&self) -> Vec<BoxShadow> {
        let primary_color = if self.is_dark {
            hsla(0.0, 0.0, 0.0, 0.36)
        } else {
            self.foreground.alpha(0.07)
        };
        let contact_color = if self.is_dark {
            hsla(0.0, 0.0, 0.0, 0.24)
        } else {
            self.foreground.alpha(0.04)
        };
        vec![
            BoxShadow {
                color: primary_color,
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(12.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: contact_color,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }

    /// Medium elevation shadow (Tailwind `shadow-md`).
    pub fn shadow_md(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.40 } else { 0.10 }),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(6.0),
                spread_radius: px(-1.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.26 } else { 0.06 }),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(4.0),
                spread_radius: px(-2.0),
                inset: false,
            },
        ]
    }

    /// Popover / dropdown menu elevation (Tailwind `shadow-lg`).
    pub fn popover_shadow(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.48 } else { 0.12 }),
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(15.0),
                spread_radius: px(-3.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.30 } else { 0.08 }),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(6.0),
                spread_radius: px(-4.0),
                inset: false,
            },
        ]
    }

    /// Electron components/ui/dialog.tsx uses the same two shadows in both themes.
    /// GPUI's shader expects Gaussian sigma, half the CSS box-shadow blur.
    pub fn dialog_shadow(&self) -> Vec<BoxShadow> {
        Self::standard_dialog_shadow()
    }

    pub fn standard_dialog_shadow() -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.25),
                offset: point(px(0.0), px(25.0)),
                blur_radius: px(25.0),
                spread_radius: px(-12.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.15),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(12.0),
                spread_radius: px(-8.0),
                inset: false,
            },
        ]
    }

    /// Right-anchored AsidePanel edge elevation.
    pub fn aside_shadow(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.42 } else { 0.10 }),
                offset: point(px(-8.0), px(0.0)),
                blur_radius: px(24.0),
                spread_radius: px(-4.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.24 } else { 0.05 }),
                offset: point(px(-2.0), px(0.0)),
                blur_radius: px(6.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }
}

/// Convert CSS HSL degrees (`0..360`), saturation (`0..1`), lightness (`0..1`) into GPUI `Hsla`.
pub fn hsl_deg(hue_deg: f32, s: f32, l: f32) -> Hsla {
    hsla((hue_deg.rem_euclid(360.0)) / 360.0, s, l, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_radius_scale_matches_index_css() {
        assert!((RADIUS_BASE - 10.4).abs() < 1e-4);
        assert!((RADIUS_XL - 12.0).abs() < 1e-4);
        assert!((RADIUS_LG - 10.4).abs() < 1e-4);
        assert!((RADIUS_MD - 8.4).abs() < 1e-4);
        assert!((RADIUS_SM - 6.4).abs() < 1e-4);
        for tokens in [UiTokens::light_snow(), UiTokens::dark_midnight()] {
            assert_eq!(tokens.radius_xl(), px(RADIUS_XL));
            assert_eq!(tokens.radius_lg(), px(RADIUS_LG));
            assert_eq!(tokens.radius_md(), px(RADIUS_MD));
            assert_eq!(tokens.radius_sm(), px(RADIUS_SM));
        }
    }

    #[test]
    fn snow_and_midnight_surface_hierarchy_is_distinct() {
        let light = UiTokens::light_snow();
        assert!(!light.is_dark);
        assert!(light.card.l > light.background.l);
        assert!(light.foreground.l < 0.2);

        let dark = UiTokens::dark_midnight();
        assert!(dark.is_dark);
        assert!(dark.card.l > dark.background.l);
        assert!(dark.foreground.l > 0.9);
    }

    #[test]
    fn shadows_are_non_empty_and_outset() {
        for tokens in [UiTokens::light_snow(), UiTokens::dark_midnight()] {
            for shadows in [
                tokens.card_shadow(),
                tokens.soft_card_shadow(),
                tokens.shadow_md(),
                tokens.popover_shadow(),
                tokens.dialog_shadow(),
                tokens.aside_shadow(),
            ] {
                assert!(!shadows.is_empty());
                assert!(shadows.iter().all(|s| !s.inset));
            }
            assert_eq!(tokens.soft_card_shadow().len(), 2);
            assert_eq!(tokens.shadow_md().len(), 2);
            assert_eq!(tokens.popover_shadow().len(), 2);
            let dialog = tokens.dialog_shadow();
            assert_eq!(dialog.len(), 2);
            for (layer, y, spread, alpha) in [(&dialog[0], 25., -12., 0.25), (&dialog[1], 12., -8., 0.15)] {
                assert_eq!(layer.offset, point(px(0.), px(y)));
                assert_eq!(layer.blur_radius, px(y));
                assert_eq!(layer.spread_radius, px(spread));
                assert_eq!(layer.color.a, alpha);
            }
            assert_eq!(tokens.aside_shadow().len(), 2);
        }
    }

    #[test]
    fn list_item_highlights_keep_visible_contrast_on_dark_and_light_surfaces() {
        let dark = UiTokens::dark_midnight();
        let dark_hover = dark.list_item_hover_bg();
        let dark_active = dark.list_item_active_bg();
        assert!(dark_hover.l > 0.8 && dark_hover.a >= 0.10);
        assert!(dark_active.a >= 0.20);
        assert_ne!(dark_hover, dark_active);

        let light = UiTokens::light_snow();
        let light_hover = light.list_item_hover_bg();
        let light_active = light.list_item_active_bg();
        assert!(light_hover.l < 0.2 && (0.05..=0.10).contains(&light_hover.a));
        assert!(light_active.a >= 0.12);
        assert_ne!(light_hover, light_active);
    }
}
