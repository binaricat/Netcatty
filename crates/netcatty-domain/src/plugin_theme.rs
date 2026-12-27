//! Host-validated palette projection shared by plugin installation and window rendering.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Maximum safe integer revision matching Electron (`Number.MAX_SAFE_INTEGER`).
pub const MAX_SAFE_REVISION: u64 = (1u64 << 53) - 1;

const BASE: [(&str, u32, u32); 15] = [
    ("background", 0xffffff, 0x111827),
    ("foreground", 0x161a1d, 0xf9fafb),
    ("card", 0xffffff, 0x1f2937),
    ("cardForeground", 0x161a1d, 0xf9fafb),
    ("popover", 0xffffff, 0x1f2937),
    ("popoverForeground", 0x161a1d, 0xf9fafb),
    ("secondary", 0xe5e7eb, 0x374151),
    ("secondaryForeground", 0x161a1d, 0xffffff),
    ("muted", 0xf0f2f4, 0x273244),
    ("mutedForeground", 0x374151, 0xe5e7eb),
    ("accent", 0x1d4ed8, 0x93c5fd),
    ("destructive", 0xb91c1c, 0xfca5a5),
    ("destructiveForeground", 0xffffff, 0x111827),
    ("border", 0x6b7280, 0x9ca3af),
    ("input", 0x6b7280, 0x9ca3af),
];
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub colors: BTreeMap<&'static str, u32>,
}
fn luminance(color: u32) -> f64 {
    let channel = |shift| {
        let c = f64::from((color >> shift) & 255u32) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    channel(16) * 0.2126 + channel(8) * 0.7152 + channel(0) * 0.0722
}
fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn parse_color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}
fn base_colors(dark: bool) -> BTreeMap<&'static str, u32> {
    BASE.iter()
        .map(|&(k, l, d)| (k, if dark { d } else { l }))
        .collect()
}
fn project(dark: bool, mut c: BTreeMap<&'static str, u32>) -> Result<Palette, String> {
    let ensure = |a: &str, b: &str, n: f64| {
        if contrast(c[a], c[b]) >= n {
            Ok(())
        } else {
            Err(format!("Insufficient theme contrast between {a} and {b}"))
        }
    };
    for (text, surface) in [
        ("foreground", "background"),
        ("cardForeground", "card"),
        ("popoverForeground", "popover"),
        ("secondaryForeground", "secondary"),
        ("mutedForeground", "muted"),
        ("destructiveForeground", "destructive"),
    ] {
        ensure(text, surface, 4.51)?;
    }
    for surface in ["background", "card", "popover", "secondary", "muted"] {
        for text in ["foreground", "mutedForeground"] {
            ensure(text, surface, 4.51)?;
        }
    }
    for surface in ["background", "card", "popover"] {
        for text in ["accent", "destructive"] {
            ensure(text, surface, 4.51)?;
        }
        for control in ["border", "input"] {
            ensure(control, surface, 3.01)?;
        }
    }
    let accent = c["accent"];
    let foreground = if contrast(accent, 0) >= contrast(accent, 0xffffff) {
        0
    } else {
        0xffffff
    };
    c.extend([
        ("primary", accent),
        ("primaryForeground", foreground),
        ("accentForeground", foreground),
        ("ring", accent),
    ]);
    Ok(Palette { dark, colors: c })
}
pub fn resolve_palette(value: &Value) -> Result<Palette, String> {
    let obj = value.as_object().ok_or("Theme palette must be an object")?;
    if obj.len() != 3 || obj.get("formatVersion").and_then(Value::as_u64) != Some(1) {
        return Err("Invalid theme palette format".into());
    }
    let dark = match obj.get("base").and_then(Value::as_str) {
        Some("dark") => true,
        Some("light") => false,
        _ => return Err("Unknown theme base".into()),
    };
    let colors = obj
        .get("colors")
        .and_then(Value::as_object)
        .ok_or("Missing theme colors")?;
    let mut result = base_colors(dark);
    for (key, value) in colors {
        let entry = result
            .get_mut(key.as_str())
            .ok_or_else(|| format!("Unknown theme color {key}"))?;
        *entry = value
            .as_str()
            .and_then(parse_color)
            .ok_or_else(|| format!("Invalid theme color {key}"))?;
    }
    project(dark, result)
}
pub fn host_palette(dark: bool, high_contrast: bool) -> Palette {
    let mut colors = base_colors(dark);
    if high_contrast {
        let (surface, text, accent) = if dark {
            (0, 0xffffff, 0xffff00)
        } else {
            (0xffffff, 0, 0x000080)
        };
        for key in ["background", "card", "popover"] {
            colors.insert(key, surface);
        }
        for key in [
            "foreground",
            "cardForeground",
            "popoverForeground",
            "border",
            "input",
        ] {
            colors.insert(key, text);
        }
        colors.insert("accent", accent);
    }
    project(dark, colors)
        .expect("official built-in security palette satisfies contrast requirements")
}

/// Host appearance mode used when selecting or resolving a static theme pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

/// Wire-compatible reference to a specific static theme pack entry (Electron `ThemePackReference`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePackRef {
    pub plugin_id: String,
    pub theme_id: String,
    pub version: String,
    pub digest: String,
    pub variant: String,
}

/// Wire-compatible theme choice wrapper (Electron `ThemePackChoice`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePackChoice {
    #[serde(rename = "ref")]
    pub reference: ThemePackRef,
}

/// Persisted light/dark theme selection with optimistic concurrency revision (Electron `ThemePackSelection`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePackSelection {
    pub format_version: u8,
    pub revision: u64,
    pub light: Option<ThemePackChoice>,
    pub dark: Option<ThemePackChoice>,
}

impl Default for ThemePackSelection {
    fn default() -> Self {
        Self {
            format_version: 1,
            revision: 0,
            light: None,
            dark: None,
        }
    }
}

impl ThemePackSelection {
    pub fn selected(&self, mode: ThemeMode) -> Option<&ThemePackRef> {
        match mode {
            ThemeMode::Light => self.light.as_ref().map(|c| &c.reference),
            ThemeMode::Dark => self.dark.as_ref().map(|c| &c.reference),
        }
    }
}

/// Optimistic update request matching Electron `ThemePackApplyRequest`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeApplyRequest {
    pub expected_revision: u64,
    pub mode: ThemeMode,
    pub choice: Option<ThemePackChoice>,
}

/// Validated catalog entry available for theme selection and resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemePackCatalogEntry {
    pub reference: ThemePackRef,
    pub palette: Palette,
    pub enabled: bool,
}

/// Rejection reasons when applying a static theme pack selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeApplyError {
    UnsupportedFormatVersion(u8),
    RevisionMismatch { current: u64, expected: u64 },
    RevisionExhausted,
    ThemeUnavailable,
    BaseMismatch,
}

impl std::fmt::Display for ThemeApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedFormatVersion(v) => {
                write!(f, "Unsupported theme selection format version {v}")
            }
            Self::RevisionMismatch { .. } => {
                write!(f, "Theme selection changed; refresh before applying")
            }
            Self::RevisionExhausted => write!(f, "Theme revision exhausted"),
            Self::ThemeUnavailable => write!(f, "Theme is no longer available"),
            Self::BaseMismatch => write!(f, "Theme palette base does not match requested mode"),
        }
    }
}

impl std::error::Error for ThemeApplyError {}

/// Outcome of resolving the active palette for a host mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedThemePalette {
    /// Active plugin theme pack entry matched and applied.
    Plugin {
        palette: Palette,
        reference: ThemePackRef,
    },
    /// Selected plugin theme was disabled, uninstalled, upgraded, or overridden by high contrast.
    HostFallback {
        palette: Palette,
        high_contrast: bool,
    },
    /// No plugin theme is selected for this mode; host default palette applies.
    HostDefault {
        palette: Palette,
        high_contrast: bool,
    },
}

impl ResolvedThemePalette {
    pub fn palette(&self) -> &Palette {
        match self {
            Self::Plugin { palette, .. }
            | Self::HostFallback { palette, .. }
            | Self::HostDefault { palette, .. } => palette,
        }
    }
}

/// Apply an optimistic theme selection change matching Electron `themeService.cjs:173-212`.
///
/// Enforces:
/// - `current.format_version == 1`
/// - `current.revision == request.expected_revision` (optimistic revision guard)
/// - `current.revision < MAX_SAFE_REVISION`
/// - When selecting a plugin theme, the exact `(pluginId, themeId, version, digest, variant)`
///   must exist in `catalog`, be enabled, and match the requested light/dark mode.
pub fn apply_theme_selection(
    current: &ThemePackSelection,
    request: &ThemeApplyRequest,
    catalog: &[ThemePackCatalogEntry],
) -> Result<ThemePackSelection, ThemeApplyError> {
    if current.format_version != 1 {
        return Err(ThemeApplyError::UnsupportedFormatVersion(
            current.format_version,
        ));
    }
    if current.revision != request.expected_revision {
        return Err(ThemeApplyError::RevisionMismatch {
            current: current.revision,
            expected: request.expected_revision,
        });
    }
    if current.revision >= MAX_SAFE_REVISION {
        return Err(ThemeApplyError::RevisionExhausted);
    }
    if let Some(choice) = &request.choice {
        let entry = catalog
            .iter()
            .find(|entry| entry.enabled && entry.reference == choice.reference)
            .ok_or(ThemeApplyError::ThemeUnavailable)?;
        if entry.palette.dark != request.mode.is_dark() {
            return Err(ThemeApplyError::BaseMismatch);
        }
    }
    let mut next = current.clone();
    next.revision += 1;
    match request.mode {
        ThemeMode::Light => next.light = request.choice.clone(),
        ThemeMode::Dark => next.dark = request.choice.clone(),
    }
    Ok(next)
}

/// Resolve the active palette for `mode`, falling back to `host_palette` whenever the selected
/// plugin theme is disabled, uninstalled, upgraded (digest/version mismatch), or when
/// system high-contrast mode is active.
pub fn resolve_active_palette(
    selection: &ThemePackSelection,
    mode: ThemeMode,
    high_contrast: bool,
    catalog: &[ThemePackCatalogEntry],
    preview: Option<&ThemePackRef>,
) -> ResolvedThemePalette {
    let target = preview.or_else(|| selection.selected(mode));
    if high_contrast {
        let palette = host_palette(mode.is_dark(), true);
        return if target.is_some() {
            ResolvedThemePalette::HostFallback {
                palette,
                high_contrast: true,
            }
        } else {
            ResolvedThemePalette::HostDefault {
                palette,
                high_contrast: true,
            }
        };
    }
    let Some(reference) = target else {
        return ResolvedThemePalette::HostDefault {
            palette: host_palette(mode.is_dark(), false),
            high_contrast: false,
        };
    };
    if let Some(entry) = catalog
        .iter()
        .find(|entry| entry.enabled && entry.reference == *reference && entry.palette.dark == mode.is_dark())
    {
        ResolvedThemePalette::Plugin {
            palette: entry.palette.clone(),
            reference: entry.reference.clone(),
        }
    } else {
        ResolvedThemePalette::HostFallback {
            palette: host_palette(mode.is_dark(), false),
            high_contrast: false,
        }
    }
}

#[cfg(test)]
#[path = "plugin_theme_tests.rs"]
mod tests;
