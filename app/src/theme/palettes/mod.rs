//! Official Netcatty built-in UI theme palettes.
//!
//! Ported directly from `netcatty-ref/infrastructure/config/uiThemes.ts`
//! (7 core + 55 extended light palettes = 62 light; 7 core + 55 extended dark
//! palettes = 62 dark) and `SettingsAppearanceTab.tsx` (18 official accent swatches).

/// Official `UiThemeTokens` (HSL component strings without `hsl()` wrapper, e.g. `"220 28% 10%"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiThemeTokens {
    pub background: &'static str,
    pub foreground: &'static str,
    pub card: &'static str,
    pub card_foreground: &'static str,
    pub popover: &'static str,
    pub popover_foreground: &'static str,
    pub primary: &'static str,
    pub primary_foreground: &'static str,
    pub secondary: &'static str,
    pub secondary_foreground: &'static str,
    pub muted: &'static str,
    pub muted_foreground: &'static str,
    pub accent: &'static str,
    pub accent_foreground: &'static str,
    pub destructive: &'static str,
    pub destructive_foreground: &'static str,
    pub border: &'static str,
    pub input: &'static str,
    pub ring: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiThemeCollection {
    Core,
    Extended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiThemePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub collection: UiThemeCollection,
    pub tokens: UiThemeTokens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccentColorPreset {
    pub name: &'static str,
    pub hsl: &'static str,
}

/// Official accent swatches from `SettingsAppearanceTab.tsx`.
pub const OFFICIAL_ACCENT_PRESETS: &[AccentColorPreset] = &[
    AccentColorPreset { name: "Sky", hsl: "199 89% 48%" },
    AccentColorPreset { name: "Blue", hsl: "221.2 83.2% 53.3%" },
    AccentColorPreset { name: "Indigo", hsl: "234 89% 62%" },
    AccentColorPreset { name: "Violet", hsl: "262.1 83.3% 57.8%" },
    AccentColorPreset { name: "Purple", hsl: "271 81% 56%" },
    AccentColorPreset { name: "Fuchsia", hsl: "292 84% 61%" },
    AccentColorPreset { name: "Pink", hsl: "330 81% 60%" },
    AccentColorPreset { name: "Rose", hsl: "346.8 77.2% 49.8%" },
    AccentColorPreset { name: "Red", hsl: "0 84.2% 60.2%" },
    AccentColorPreset { name: "Orange", hsl: "24.6 95% 53.1%" },
    AccentColorPreset { name: "Amber", hsl: "38 92% 50%" },
    AccentColorPreset { name: "Yellow", hsl: "48 96% 53%" },
    AccentColorPreset { name: "Lime", hsl: "84 81% 44%" },
    AccentColorPreset { name: "Green", hsl: "142.1 76.2% 36.3%" },
    AccentColorPreset { name: "Emerald", hsl: "160 84% 39%" },
    AccentColorPreset { name: "Teal", hsl: "173 80% 40%" },
    AccentColorPreset { name: "Cyan", hsl: "189 94% 43%" },
    AccentColorPreset { name: "Slate", hsl: "215 16% 47%" },
];

#[cfg(test)]
pub const CORE_LIGHT_COUNT: usize = 7;
#[cfg(test)]
pub const EXTENDED_LIGHT_COUNT: usize = 55;
#[cfg(test)]
pub const CORE_DARK_COUNT: usize = 7;
#[cfg(test)]
pub const EXTENDED_DARK_COUNT: usize = 55;

mod light_part1;
mod light_part2;
mod dark_part1;
mod dark_part2;

pub const LIGHT_UI_THEMES: &[UiThemePreset] = &[
    light_part1::PRESET_0,
    light_part1::PRESET_1,
    light_part1::PRESET_2,
    light_part1::PRESET_3,
    light_part1::PRESET_4,
    light_part1::PRESET_5,
    light_part1::PRESET_6,
    light_part1::PRESET_7,
    light_part1::PRESET_8,
    light_part1::PRESET_9,
    light_part1::PRESET_10,
    light_part1::PRESET_11,
    light_part1::PRESET_12,
    light_part1::PRESET_13,
    light_part1::PRESET_14,
    light_part1::PRESET_15,
    light_part1::PRESET_16,
    light_part1::PRESET_17,
    light_part1::PRESET_18,
    light_part1::PRESET_19,
    light_part1::PRESET_20,
    light_part1::PRESET_21,
    light_part1::PRESET_22,
    light_part1::PRESET_23,
    light_part1::PRESET_24,
    light_part1::PRESET_25,
    light_part1::PRESET_26,
    light_part1::PRESET_27,
    light_part1::PRESET_28,
    light_part1::PRESET_29,
    light_part1::PRESET_30,
    light_part2::PRESET_31,
    light_part2::PRESET_32,
    light_part2::PRESET_33,
    light_part2::PRESET_34,
    light_part2::PRESET_35,
    light_part2::PRESET_36,
    light_part2::PRESET_37,
    light_part2::PRESET_38,
    light_part2::PRESET_39,
    light_part2::PRESET_40,
    light_part2::PRESET_41,
    light_part2::PRESET_42,
    light_part2::PRESET_43,
    light_part2::PRESET_44,
    light_part2::PRESET_45,
    light_part2::PRESET_46,
    light_part2::PRESET_47,
    light_part2::PRESET_48,
    light_part2::PRESET_49,
    light_part2::PRESET_50,
    light_part2::PRESET_51,
    light_part2::PRESET_52,
    light_part2::PRESET_53,
    light_part2::PRESET_54,
    light_part2::PRESET_55,
    light_part2::PRESET_56,
    light_part2::PRESET_57,
    light_part2::PRESET_58,
    light_part2::PRESET_59,
    light_part2::PRESET_60,
    light_part2::PRESET_61,
];

pub const DARK_UI_THEMES: &[UiThemePreset] = &[
    dark_part1::PRESET_0,
    dark_part1::PRESET_1,
    dark_part1::PRESET_2,
    dark_part1::PRESET_3,
    dark_part1::PRESET_4,
    dark_part1::PRESET_5,
    dark_part1::PRESET_6,
    dark_part1::PRESET_7,
    dark_part1::PRESET_8,
    dark_part1::PRESET_9,
    dark_part1::PRESET_10,
    dark_part1::PRESET_11,
    dark_part1::PRESET_12,
    dark_part1::PRESET_13,
    dark_part1::PRESET_14,
    dark_part1::PRESET_15,
    dark_part1::PRESET_16,
    dark_part1::PRESET_17,
    dark_part1::PRESET_18,
    dark_part1::PRESET_19,
    dark_part1::PRESET_20,
    dark_part1::PRESET_21,
    dark_part1::PRESET_22,
    dark_part1::PRESET_23,
    dark_part1::PRESET_24,
    dark_part1::PRESET_25,
    dark_part1::PRESET_26,
    dark_part1::PRESET_27,
    dark_part1::PRESET_28,
    dark_part1::PRESET_29,
    dark_part1::PRESET_30,
    dark_part2::PRESET_31,
    dark_part2::PRESET_32,
    dark_part2::PRESET_33,
    dark_part2::PRESET_34,
    dark_part2::PRESET_35,
    dark_part2::PRESET_36,
    dark_part2::PRESET_37,
    dark_part2::PRESET_38,
    dark_part2::PRESET_39,
    dark_part2::PRESET_40,
    dark_part2::PRESET_41,
    dark_part2::PRESET_42,
    dark_part2::PRESET_43,
    dark_part2::PRESET_44,
    dark_part2::PRESET_45,
    dark_part2::PRESET_46,
    dark_part2::PRESET_47,
    dark_part2::PRESET_48,
    dark_part2::PRESET_49,
    dark_part2::PRESET_50,
    dark_part2::PRESET_51,
    dark_part2::PRESET_52,
    dark_part2::PRESET_53,
    dark_part2::PRESET_54,
    dark_part2::PRESET_55,
    dark_part2::PRESET_56,
    dark_part2::PRESET_57,
    dark_part2::PRESET_58,
    dark_part2::PRESET_59,
    dark_part2::PRESET_60,
    dark_part2::PRESET_61,
];

#[cfg(test)]
pub fn core_light_ui_themes() -> &'static [UiThemePreset] {
    &LIGHT_UI_THEMES[..CORE_LIGHT_COUNT]
}

#[cfg(test)]
pub fn extended_light_ui_themes() -> &'static [UiThemePreset] {
    &LIGHT_UI_THEMES[CORE_LIGHT_COUNT..]
}

#[cfg(test)]
pub fn core_dark_ui_themes() -> &'static [UiThemePreset] {
    &DARK_UI_THEMES[..CORE_DARK_COUNT]
}

#[cfg(test)]
pub fn extended_dark_ui_themes() -> &'static [UiThemePreset] {
    &DARK_UI_THEMES[CORE_DARK_COUNT..]
}
