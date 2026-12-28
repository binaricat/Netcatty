use super::*;

/// Convert `#RRGGBB`, `#RGB`, or direct `"H S% L%"` input into a canonical HSL token
/// string (`"221.2 83.2% 53.3%"`) accepted by `AppearanceStore::set_custom_accent`.
pub fn parse_hex_or_hsl_to_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if parse_hsl_token(trimmed).is_some() {
        return Some(trimmed.to_string());
    }
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let (r, g, b) = if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        (r, g, b)
    } else if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut chars = hex.chars();
        let r_ch = chars.next()?;
        let g_ch = chars.next()?;
        let b_ch = chars.next()?;
        let r = u8::from_str_radix(&format!("{r_ch}{r_ch}"), 16).ok()?;
        let g = u8::from_str_radix(&format!("{g_ch}{g_ch}"), 16).ok()?;
        let b = u8::from_str_radix(&format!("{b_ch}{b_ch}"), 16).ok()?;
        (r, g, b)
    } else {
        return None;
    };

    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    let (h, s) = if d.abs() < 1e-6 {
        (0.0, 0.0)
    } else {
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let mut h = if (max - rf).abs() < 1e-6 {
            ((gf - bf) / d) % 6.0
        } else if (max - gf).abs() < 1e-6 {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
        (h, s)
    };
    Some(format!("{h:.1} {:.1}% {:.1}%", s * 100.0, l * 100.0))
}

/// Parse comma- or newline-separated AI model IDs into a deduplicated list.
pub fn parse_models_csv(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split([',', '\n']) {
        let item = part.trim();
        if !item.is_empty() && !out.iter().any(|x| x == item) {
            out.push(item.to_string());
        }
    }
    out
}

/// Normalize a file extension rule (ensuring a leading dot and lowercase ASCII).
pub fn normalize_extension(raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_start_matches('*').trim_start_matches('.');
    if cleaned.is_empty() || cleaned.contains(char::is_whitespace) {
        return None;
    }
    Some(format!(".{}", cleaned.to_ascii_lowercase()))
}



/// Official App Lock auto-lock idle timeouts (`domain/appLock.ts:1`).
pub const APP_LOCK_TIMEOUT_OPTIONS_MINUTES: &[u32] = &[0, 1, 5, 15, 30, 60];

pub fn app_lock_timeout_label(minutes: u32) -> &'static str {
    match minutes {
        0 => "Never",
        1 => "1 minute",
        5 => "5 minutes",
        15 => "15 minutes",
        30 => "30 minutes",
        60 => "1 hour",
        _ => "15 minutes",
    }
}

pub fn app_lock_timeout_minutes_from_str(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if let Ok(n) = trimmed.parse::<u32>() {
        if APP_LOCK_TIMEOUT_OPTIONS_MINUTES.contains(&n) {
            return Some(n);
        }
    }
    match trimmed {
        "Never" => Some(0),
        "1 minute" => Some(1),
        "5 minutes" => Some(5),
        "15 minutes" => Some(15),
        "30 minutes" => Some(30),
        "1 hour" => Some(60),
        _ => None,
    }
}

/// Typed App Lock change/system-unlock error codes (`domain/appLock.ts:20-23`,
/// `AppLockSettingsSection.tsx:79-96`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppLockChangeError {
    EmptyCurrent,
    EmptyNext,
    TooShort,
    Mismatch,
    Incorrect,
    Locked,
    Unsupported,
    Unavailable,
    Failed,
}

pub fn map_app_lock_change_error(err: AppLockChangeError) -> &'static str {
    match err {
        AppLockChangeError::EmptyCurrent => "Enter your current master password.",
        AppLockChangeError::EmptyNext => "Enter a new master password.",
        AppLockChangeError::TooShort => "Password must be at least 4 characters long.",
        AppLockChangeError::Mismatch => "Passwords do not match.",
        AppLockChangeError::Incorrect => "Current master password is incorrect.",
        AppLockChangeError::Locked => "Unlock the app before changing system unlock settings.",
        AppLockChangeError::Unsupported
        | AppLockChangeError::Unavailable
        | AppLockChangeError::Failed => "System unlock is unavailable on this device.",
    }
}

/// Typed validation for App Lock password setup / change / disable (`AppLockSettingsSection.tsx`).
pub fn validate_app_lock_change_typed(
    mode: AppLockDialogMode,
    verify_current: impl Fn(&str) -> bool,
    current_password: &str,
    new_password: &str,
    confirm_password: &str,
) -> Result<(), AppLockChangeError> {
    match mode {
        AppLockDialogMode::Setup => {
            if new_password.is_empty() {
                return Err(AppLockChangeError::EmptyNext);
            }
            if new_password != confirm_password {
                return Err(AppLockChangeError::Mismatch);
            }
            Ok(())
        }
        AppLockDialogMode::Change => {
            if current_password.is_empty() {
                return Err(AppLockChangeError::EmptyCurrent);
            }
            if !verify_current(current_password) {
                return Err(AppLockChangeError::Incorrect);
            }
            if new_password.is_empty() {
                return Err(AppLockChangeError::EmptyNext);
            }
            if new_password != confirm_password {
                return Err(AppLockChangeError::Mismatch);
            }
            Ok(())
        }
        AppLockDialogMode::Disable => {
            if current_password.is_empty() {
                return Err(AppLockChangeError::EmptyCurrent);
            }
            if !verify_current(current_password) {
                return Err(AppLockChangeError::Incorrect);
            }
            Ok(())
        }
    }
}

/// Validate App Lock password setup / change / disable inputs.
pub fn validate_app_lock_change(
    mode: AppLockDialogMode,
    verify_current: impl Fn(&str) -> bool,
    current_password: &str,
    new_password: &str,
    confirm_password: &str,
) -> Result<(), String> {
    validate_app_lock_change_typed(
        mode,
        verify_current,
        current_password,
        new_password,
        confirm_password,
    )
    .map_err(|e| map_app_lock_change_error(e).to_string())
}

/// Port of `domain/terminalCjkFonts.ts:13-83` (`RECOMMENDED_CJK_FONT_FAMILIES` &
/// `buildTerminalCjkFontOptions`).
pub const RECOMMENDED_CJK_FONT_FAMILIES: &[&str] = &[
    "Sarasa Mono SC",
    "Sarasa Mono TC",
    "Maple Mono CN",
    "Source Han Mono SC",
    "Noto Sans Mono CJK SC",
    "LXGW WenKai Mono",
    "SimSun",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalCjkFontOptionKind {
    Auto,
    Recommended,
    Installed,
    Unverified,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCjkFontOption {
    pub value: String,
    pub kind: TerminalCjkFontOptionKind,
}

pub fn build_terminal_cjk_font_options(
    installed_families: Option<&[&str]>,
    selected_value: &str,
    available_recommended_families: &[&str],
) -> Vec<TerminalCjkFontOption> {
    let trimmed_selected = selected_value.trim();
    let selected_key = trimmed_selected.to_ascii_lowercase();
    let preserve_selected = |family: &str| -> String {
        if !trimmed_selected.is_empty() && family.trim().to_ascii_lowercase() == selected_key {
            selected_value.to_string()
        } else {
            family.to_string()
        }
    };

    let mut installed_by_lower: BTreeMap<String, String> = BTreeMap::new();
    if let Some(families) = installed_families {
        for raw in families {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            installed_by_lower
                .entry(trimmed.to_ascii_lowercase())
                .or_insert_with(|| trimmed.to_string());
        }
    }

    let available_recommended: HashSet<String> = available_recommended_families
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();

    let mut options = vec![TerminalCjkFontOption {
        value: String::new(),
        kind: TerminalCjkFontOptionKind::Auto,
    }];

    for &family in RECOMMENDED_CJK_FONT_FAMILIES {
        let key = family.to_ascii_lowercase();
        if !installed_by_lower.contains_key(&key) && !available_recommended.contains(&key) {
            continue;
        }
        options.push(TerminalCjkFontOption {
            value: preserve_selected(family),
            kind: TerminalCjkFontOptionKind::Recommended,
        });
        installed_by_lower.remove(&key);
    }

    let mut remaining: Vec<String> = installed_by_lower.into_values().collect();
    remaining.sort_by(|a,b|netcatty_domain::collation::compare(a,b));
    for value in remaining {
        options.push(TerminalCjkFontOption {
            value: preserve_selected(&value),
            kind: TerminalCjkFontOptionKind::Installed,
        });
    }

    let already_visible = options
        .iter()
        .any(|o| o.value.trim().to_ascii_lowercase() == selected_key);
    if !trimmed_selected.is_empty() && !already_visible {
        options.push(TerminalCjkFontOption {
            value: selected_value.to_string(),
            kind: if installed_families.is_none() {
                TerminalCjkFontOptionKind::Unverified
            } else {
                TerminalCjkFontOptionKind::Unavailable
            },
        });
    }

    options
}

/// Real OS binary probe for `ExternalEditorSettingsSection` (`settings-127`):
/// checks `PATH` and known macOS `.app` bundle CLI paths instead of fabricating `"(from PATH)"`.
pub fn detect_installed_editor(preset: &str) -> Option<String> {
    crate::external_editor::detect(crate::external_editor::preset_id(preset)).map(|p| p.to_string_lossy().into_owned())
}

/// Returns `true` when `preset` corresponds to a known editor that can be probed on disk.
pub fn is_probeable_editor_preset(preset: &str) -> bool {
    matches!(
        crate::external_editor::preset_id(preset),
        "zed" | "vscode" | "cursor" | "windsurf"
    )
}

/// Build the user-visible terminal theme gallery list (`04a-055`/`169`/`170`/`171`/`201`):
/// uses the 184 `user_visible_themes()` (excluding the 14 hidden `ui-*` themes) PLUS
/// user custom themes from `AppearanceStore::custom_themes()`.
#[cfg(test)]
pub fn build_terminal_theme_gallery(
    custom_themes: &[netcatty_domain::appearance::TerminalTheme],
) -> Vec<netcatty_terminal::themes::TerminalTheme> {
    let mut themes: Vec<netcatty_terminal::themes::TerminalTheme> =
        netcatty_terminal::themes::user_visible_themes().to_vec();
    for ct in custom_themes {
        if !themes.iter().any(|t| t.id == ct.id) {
            themes.push(crate::theme::terminal_appearance::domain_to_renderer_theme(ct));
        }
    }
    themes
}

/// Populate the process-wide local shell cache (intended for background threads).
pub(crate) fn warm_local_shells_cache() -> Vec<netcatty_transport::LocalShellInfo> {
    discover_local_shells()
}


/// Format a byte size into human-readable units (`0 B`, `12.4 KB`, `3.2 MB`, `1.1 GB`).
pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

/// Open a local directory in the OS file manager (`open` on macOS, `xdg-open` on Linux, `explorer` on Windows).
pub fn open_directory_in_os(path: &Path) -> Result<(), String> {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("explorer");
        c.arg(path);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open folder {}: {e}", path.display()))
}

/// Electron derives the fixed part from the effective primary for this scheme.
/// Dormant, overridden and imported bindings can differ from the factory label.
pub fn special_suffix_for_binding(label: &str) -> Option<&'static str> {
    ["[1...9]", "arrows"].into_iter().find(|suffix| label.contains(*suffix))
}

pub fn is_modifier_key_name(key: &str) -> bool {
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "shift" | "control" | "ctrl" | "alt" | "option" | "platform" | "meta" | "command" | "super" | "win"
    )
}

/// Format a modifier-only chord for special suffix bindings (`[1...9]` or `arrows`),
/// matching `SettingsShortcutsTab.tsx:111-126`.
pub fn format_special_suffix_chord(
    modifiers: &Modifiers,
    is_macos: bool,
    suffix: &str,
) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if is_macos {
        if modifiers.platform {
            parts.push("⌘");
        }
        if modifiers.control {
            parts.push("⌃");
        }
        if modifiers.alt {
            parts.push("⌥");
        }
        if modifiers.shift {
            parts.push("Shift");
        }
    } else {
        if modifiers.control {
            parts.push("Ctrl");
        }
        if modifiers.alt {
            parts.push("Alt");
        }
        if modifiers.shift {
            parts.push("Shift");
        }
        if modifiers.platform {
            parts.push("Win");
        }
    }
    if parts.is_empty() {
        suffix.to_string()
    } else {
        format!("{} + {suffix}", parts.join(" + "))
    }
}

/// Format a modifier-only chord for `switch-tab-1-9` (official `SettingsShortcutsTab.test.tsx`).
#[cfg(test)]
pub fn format_modifier_only_tab_shortcut(modifiers: &Modifiers, is_macos: bool) -> Option<String> {
    if !modifiers.platform && !modifiers.control && !modifiers.alt && !modifiers.shift {
        return None;
    }
    Some(format_special_suffix_chord(modifiers, is_macos, "[1...9]"))
}

/// Pure keydown/keyup state machine for `SettingsShortcutsTab.tsx:94-150`:
/// - For special-suffix bindings (`switch-tab-1-9` / `move-focus`), pressing modifier keys
///   stages `pending_modifier_binding` and waits until ALL modifiers are released on `keyup`
///   before committing (so `Ctrl + Alt` is captured intact).
/// - Pressing a non-modifier key while recording a special-suffix binding commits immediately
///   while preserving the `[1...9]` / `arrows` suffix.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ShortcutRecorderState {
    pub recording_id: Option<&'static str>,
    pub suffix: Option<&'static str>,
    pub pending_modifier_binding: Option<String>,
}

impl ShortcutRecorderState {
    pub fn handle_key_down(&mut self, ks: &Keystroke, is_macos: bool) -> Option<String> {
        self.recording_id?;
        let key_lower = ks.key.trim().to_ascii_lowercase();
        if key_lower == "escape" {
            self.recording_id = None;
            self.pending_modifier_binding = None;
            return None;
        }
        if let Some(suffix) = self.suffix {
            let full = format_special_suffix_chord(&ks.modifiers, is_macos, suffix);
            if is_modifier_key_name(&ks.key) {
                self.pending_modifier_binding = Some(full);
                return None;
            }
            self.recording_id = None;
            self.pending_modifier_binding = None;
            return Some(full);
        }
        if is_modifier_key_name(&ks.key) {
            return None;
        }
        let formatted = format_recorded_keystroke(ks, is_macos)?;
        self.recording_id = None;
        self.pending_modifier_binding = None;
        Some(formatted)
    }

    pub fn handle_key_up(&mut self, ks: &Keystroke) -> Option<String> {
        self.recording_id?;
        self.suffix?;
        if self.pending_modifier_binding.is_none() || !is_modifier_key_name(&ks.key) {
            return None;
        }
        // Wait until ALL modifiers are released so multi-modifier chords (`Ctrl + Alt`) stay intact.
        if ks.modifiers.platform
            || ks.modifiers.control
            || ks.modifiers.alt
            || ks.modifiers.shift
        {
            return None;
        }
        self.recording_id = None;
        self.pending_modifier_binding.take()
    }
}

/// Format a recorded GPUI `Keystroke` into a human-readable shortcut badge matching
/// `domain/models/keyBindings.ts:121-158` (`keyEventToString`).
/// Returns `None` for bare modifier presses or `escape` (which cancels recording).
pub fn format_recorded_keystroke(ks: &Keystroke, is_macos: bool) -> Option<String> {
    let key = ks.key.trim();
    if key.is_empty() {
        return None;
    }
    let key_lower = key.to_ascii_lowercase();
    if key_lower == "escape" || is_modifier_key_name(key) {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    if is_macos {
        if ks.modifiers.platform {
            parts.push("⌘".to_string());
        }
        if ks.modifiers.control {
            parts.push("⌃".to_string());
        }
        if ks.modifiers.alt {
            parts.push("⌥".to_string());
        }
        if ks.modifiers.shift {
            parts.push("Shift".to_string());
        }
    } else {
        if ks.modifiers.control {
            parts.push("Ctrl".to_string());
        }
        if ks.modifiers.alt {
            parts.push("Alt".to_string());
        }
        if ks.modifiers.shift {
            parts.push("Shift".to_string());
        }
        if ks.modifiers.platform {
            parts.push("Win".to_string());
        }
    }
    let display_key = match key_lower.as_str() {
        "backspace" => "⌫".to_string(),
        "delete" => "Del".to_string(),
        "enter" => "↵".to_string(),
        "tab" => "⇥".to_string(),
        "space" => "Space".to_string(),
        "pageup" => "PageUp".to_string(),
        "pagedown" => "PageDown".to_string(),
        "up" | "arrowup" => "↑".to_string(),
        "down" | "arrowdown" => "↓".to_string(),
        "left" | "arrowleft" => "←".to_string(),
        "right" | "arrowright" => "→".to_string(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    };
    parts.push(display_key);
    Some(parts.join(" + "))
}

