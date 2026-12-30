use super::{
    hsl_from_token, parse_hsl_token, resolve_readable_foreground_for_hsl, AccentMode,
    AppearanceStore, NetcattyTokens, ResolvedThemeMode,
};
use gpui_kit::Context;
use netcatty_domain::plugin_theme::{host_palette, resolve_palette, Palette};
use netcatty_transport::types::PluginManifestSummary;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ThemeRef {
    pub plugin_id: String,
    pub theme_id: String,
    pub version: String,
    pub digest: String,
    pub variant: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub reference: ThemeRef,
    pub label: Value,
    pub plugin: String,
    pub palette: Palette,
}
impl Entry {
    pub fn key(&self) -> String {
        format!("{}/{}", self.reference.plugin_id, self.reference.theme_id)
    }
    pub fn name(&self) -> String {
        let label = self
            .label
            .as_str()
            .or_else(|| self.label.get("en")?.as_str())
            .or_else(|| self.label.get("default")?.as_str())
            .or_else(|| self.label.as_object()?.values().find_map(Value::as_str))
            .unwrap_or(&self.reference.theme_id);
        format!("{} — {} {}", label, self.plugin, self.reference.version)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Choice {
    #[serde(rename = "ref")]
    reference: ThemeRef,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    format_version: u8,
    revision: u64,
    light: Option<Choice>,
    dark: Option<Choice>,
}
impl Default for Selection {
    fn default() -> Self {
        Self {
            format_version: 1,
            revision: 0,
            light: None,
            dark: None,
        }
    }
}
#[derive(Default)]
pub(crate) struct ThemePacks {
    pub entries: Vec<Entry>,
    pub invalid: bool,
    selection: Selection,
    root: Option<PathBuf>,
    pub high_contrast: bool,
    pub load_error: Option<String>,
}
impl ThemePacks {
    fn load(root: &Path) -> Result<Selection, String> {
        match fs::read(root.join("plugin-theme-selection.json")) {
            Ok(data) => {
                let selection: Selection =
                    serde_json::from_slice(&data).map_err(|e| e.to_string())?;
                if selection.format_version != 1 {
                    return Err("Unsupported theme selection format".into());
                }
                Ok(selection)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Selection::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn attach_profile(&mut self, root: &Path) {
        self.root = Some(root.to_owned());
        match Self::load(root) {
            Ok(s) => {
                self.selection = s;
                self.load_error = None
            }
            Err(e) => self.load_error = Some(e),
        }
    }
    pub fn revision(&self) -> u64 {
        self.selection.revision
    }
    pub fn selected(&self, mode: ResolvedThemeMode) -> Option<&ThemeRef> {
        match mode {
            ResolvedThemeMode::Dark => &self.selection.dark,
            ResolvedThemeMode::Light => &self.selection.light,
        }
        .as_ref()
        .map(|c| &c.reference)
    }
    pub fn find(&self, r: &ThemeRef, mode: ResolvedThemeMode) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.reference == *r && e.palette.dark == (mode == ResolvedThemeMode::Dark))
    }
    fn save(
        &mut self,
        mode: ResolvedThemeMode,
        r: Option<ThemeRef>,
        revision: u64,
    ) -> Result<(), String> {
        if r.as_ref().is_some_and(|r| self.find(r, mode).is_none()) {
            return Err("Theme is no longer available".into());
        }
        let root = self
            .root
            .clone()
            .ok_or("Theme settings storage is unavailable")?;
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        if let Some(reference) = r.as_ref() {
            return netcatty_transport::plugin_host::with_active_theme(
                &root.join("plugins"),
                &reference.plugin_id,
                &reference.version,
                &reference.digest,
                || self.write_selection(&root, mode, r.clone(), revision),
            )
            .map_err(|e| e.to_string())?;
        }
        self.write_selection(&root, mode, None, revision)
    }
    fn write_selection(
        &mut self,
        root: &Path,
        mode: ResolvedThemeMode,
        r: Option<ThemeRef>,
        revision: u64,
    ) -> Result<(), String> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(".plugin-theme-selection.lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        let mut current = Self::load(&root)?;
        if current.revision != revision {
            self.selection = current;
            return Err("Theme selection changed; refresh before applying".into());
        }
        current.revision = current
            .revision
            .checked_add(1)
            .ok_or("Theme revision exhausted")?;
        let slot = match mode {
            ResolvedThemeMode::Dark => &mut current.dark,
            ResolvedThemeMode::Light => &mut current.light,
        };
        *slot = r.map(|reference| Choice { reference });
        let bytes = serde_json::to_vec(&current).map_err(|e| e.to_string())?;
        crate::runtime::settings_runtime::write_atomic(
            &root.join("plugin-theme-selection.json"),
            &bytes,
        )
        .map_err(|e| e.to_string())?;
        self.selection = current;
        self.load_error = None;
        Ok(())
    }
}

impl AppearanceStore {
    pub fn set_plugin_theme_catalog(
        &mut self,
        plugins: &[PluginManifestSummary],
        cx: &mut Context<Self>,
    ) {
        let mut entries = Vec::new();
        let mut invalid = false;
        for p in plugins.iter().filter(|p| p.enabled) {
            invalid |= p
                .extras
                .get("themePackDiagnostics")
                .and_then(Value::as_array)
                .is_some_and(|d| !d.is_empty());
            let Some(raw) = p.extras.get("themePackEntries").and_then(Value::as_array) else {
                continue;
            };
            for v in raw {
                if entries.len() >= 256 {
                    invalid = true;
                    break;
                }
                let parse = || -> Option<Entry> {
                    let reference = ThemeRef {
                        plugin_id: p.id.clone(),
                        version: p.version.clone(),
                        theme_id: v["id"].as_str()?.into(),
                        digest: v["digest"].as_str()?.into(),
                        variant: v["variant"].as_str()?.into(),
                    };
                    let palette = resolve_palette(&v["palette"]).ok()?;
                    Some(Entry {
                        reference,
                        palette,
                        label: v["label"].clone(),
                        plugin: p
                            .extras
                            .get("manifestName")
                            .and_then(Value::as_str)
                            .unwrap_or(&p.name)
                            .to_owned(),
                    })
                };
                if let Some(entry) = parse() {
                    entries.push(entry)
                } else {
                    invalid = true
                }
            }
        }
        let old_revision = self.plugin_packs.revision();
        if let Some(root) = self.plugin_packs.root.clone() {
            self.plugin_packs.attach_profile(&root)
        }
        if self.plugin_packs.entries == entries
            && self.plugin_packs.invalid == invalid
            && self.plugin_packs.revision() == old_revision
        {
            return;
        }
        self.plugin_packs.entries = entries;
        self.plugin_packs.invalid = invalid;
        self.recompute_and_apply(cx)
    }
    pub(crate) fn apply_plugin_choice(
        &mut self,
        reference: Option<ThemeRef>,
        revision: u64,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let result = self
            .plugin_packs
            .save(self.resolved_mode(), reference, revision);
        self.recompute_and_apply(cx);
        result
    }
    pub(crate) fn plugin_pack_tokens(&self, preview: Option<&ThemeRef>) -> Option<NetcattyTokens> {
        let mode = self.resolved_mode();
        let reference = preview.or_else(|| self.plugin_packs.selected(mode))?;
        let (id, palette) = if self.plugin_packs.high_contrast {
            (
                "host-high-contrast",
                host_palette(mode == ResolvedThemeMode::Dark, true),
            )
        } else if let Some(entry) = self.plugin_packs.find(reference, mode) {
            ("plugin", entry.palette.clone())
        } else {
            (
                "host-plugin-fallback",
                host_palette(mode == ResolvedThemeMode::Dark, false),
            )
        };
        Some(NetcattyTokens::from_pack_palette(
            mode,
            id,
            &palette,
            self.accent_mode,
            &self.custom_accent,
        ))
    }
}
impl NetcattyTokens {
    pub(crate) fn plugin_security_contrast(&self) -> Option<bool> {
        match self.palette_id {
            "plugin" | "host-plugin-fallback" => Some(false),
            "host-high-contrast" => Some(true),
            _ => None,
        }
    }
    pub(crate) fn security_surface(self) -> Self {
        let Some(high_contrast) = self.plugin_security_contrast() else {
            return self;
        };
        let palette = host_palette(self.resolved_mode == ResolvedThemeMode::Dark, high_contrast);
        Self::from_pack_palette(
            self.resolved_mode,
            "host-security",
            &palette,
            AccentMode::Theme,
            "",
        )
    }
    fn from_pack_palette(
        mode: ResolvedThemeMode,
        id: &'static str,
        palette: &Palette,
        accent: AccentMode,
        custom: &str,
    ) -> Self {
        let mut colors = netcatty_ui::tokens::UiTokens::from_plugin_palette(palette);
        if accent == AccentMode::Custom && parse_hsl_token(custom).is_some() {
            colors.accent = hsl_from_token(custom);
            colors.primary = colors.accent;
            colors.ring = colors.accent;
            colors.accent_foreground =
                hsl_from_token(resolve_readable_foreground_for_hsl(custom, "0 0% 100%"));
            colors.primary_foreground = colors.accent_foreground;
        }
        Self::from_colors(mode, id, colors)
    }
}

pub(super) fn system_high_contrast() -> bool {
    #[cfg(target_os = "macos")]
    {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast()
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST},
        };
        let mut info = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            dwFlags: 0,
            lpszDefaultScheme: std::ptr::null_mut(),
        };
        // The system writes a HIGHCONTRASTW structure of the supplied size.
        unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                info.cbSize,
                (&mut info as *mut HIGHCONTRASTW).cast(),
                0,
            ) != 0
                && info.dwFlags & HCF_HIGHCONTRASTON != 0
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var("GTK_THEME").is_ok_and(|v| v.to_ascii_lowercase().contains("highcontrast"))
            || std::process::Command::new("gsettings")
                .args(["get", "org.gnome.desktop.a11y.interface", "high-contrast"])
                .output()
                .is_ok_and(|o| o.status.success() && o.stdout.trim_ascii() == b"true")
    }
}
impl AppearanceStore {
    pub(crate) fn set_high_contrast(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.plugin_packs.high_contrast != active {
            self.plugin_packs.high_contrast = active;
            self.recompute_and_apply(cx)
        }
    }
    pub(crate) fn refresh_high_contrast(&mut self, cx: &mut Context<Self>) {
        self.set_high_contrast(system_high_contrast(), cx)
    }
}
