use super::*;

/// Terminal theme polarity (`'dark' | 'light'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalThemeType {
    Dark,
    Light,
}

impl TerminalThemeType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn from_is_dark(is_dark: bool) -> Self {
        if is_dark {
            Self::Dark
        } else {
            Self::Light
        }
    }
}

/// Accent mode (`'theme' | 'custom'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccentModeKind {
    #[default]
    Theme,
    Custom,
}

impl AccentModeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Custom => "custom",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "theme" => Some(Self::Theme),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Official `TerminalTheme['colors']` wire representation (`domain/models.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalThemeColors {
    pub background: String,
    pub foreground: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground_intense: Option<String>,
    pub cursor: String,
    pub selection: String,
    pub black: String,
    pub red: String,
    pub green: String,
    pub yellow: String,
    pub blue: String,
    pub magenta: String,
    pub cyan: String,
    pub white: String,
    pub bright_black: String,
    pub bright_red: String,
    pub bright_green: String,
    pub bright_yellow: String,
    pub bright_blue: String,
    pub bright_magenta: String,
    pub bright_cyan: String,
    pub bright_white: String,
}

impl TerminalThemeColors {
    pub fn ansi_array(&self) -> [&str; 16] {
        [
            &self.black,
            &self.red,
            &self.green,
            &self.yellow,
            &self.blue,
            &self.magenta,
            &self.cyan,
            &self.white,
            &self.bright_black,
            &self.bright_red,
            &self.bright_green,
            &self.bright_yellow,
            &self.bright_blue,
            &self.bright_magenta,
            &self.bright_cyan,
            &self.bright_white,
        ]
    }
}

/// Official `TerminalTheme` wire representation (`domain/models.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTheme {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub theme_type: TerminalThemeType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_custom: Option<bool>,
    pub colors: TerminalThemeColors,
}

impl TerminalTheme {
    pub fn is_dark(&self) -> bool {
        self.theme_type.is_dark()
    }

    pub fn is_custom_theme(&self) -> bool {
        self.is_custom.unwrap_or(false)
    }
}

/// Minimal session font-size override view matching `Pick<TerminalSession, 'fontSizeOverride' | 'fontSize'>`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFontSizeOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size_override: Option<bool>,
}

/// Partial update to a saved host originating from a live terminal session
/// (`domain/terminalAppearance.ts:TerminalHostUpdate`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TerminalHostUpdate {
    pub id: String,
    pub username: Option<String>,
    pub auth_method: Option<Option<crate::models::HostAuthMethod>>,
    pub password: Option<Option<String>>,
    pub sftp_bookmarks: Option<Option<Vec<crate::models::SftpBookmark>>>,
    pub theme: Option<Option<String>>,
    pub theme_override: Option<Option<bool>>,
    pub font_family: Option<Option<String>>,
    pub font_family_override: Option<Option<bool>>,
    pub font_size: Option<Option<f32>>,
    pub font_size_override: Option<Option<bool>>,
    pub font_weight: Option<Option<u16>>,
    pub font_weight_override: Option<Option<bool>>,
    pub show_line_timestamps: Option<bool>,
}

pub(super) fn has_legacy_string_value(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.trim().is_empty())
}

pub(super) fn has_legacy_f32_value(value: Option<f32>) -> bool {
    value.is_some_and(|v| !v.is_nan())
}

pub(super) fn has_legacy_u16_value(value: Option<u16>) -> bool {
    value.is_some()
}

pub(super) fn has_effective_override(explicit_override: Option<bool>, legacy_value_present: bool) -> bool {
    explicit_override == Some(true) || (explicit_override.is_none() && legacy_value_present)
}

pub fn has_host_theme_override(host: Option<&Host>) -> bool {
    let Some(host) = host else {
        return false;
    };
    has_effective_override(host.theme_override, has_legacy_string_value(host.theme.as_deref()))
}

pub fn has_host_font_family_override(host: Option<&Host>) -> bool {
    let Some(host) = host else {
        return false;
    };
    has_effective_override(
        host.font_family_override,
        has_legacy_string_value(host.font_family.as_deref()),
    )
}

pub fn has_host_font_size_override(host: Option<&Host>) -> bool {
    let Some(host) = host else {
        return false;
    };
    has_effective_override(host.font_size_override, has_legacy_f32_value(host.font_size))
}

pub fn has_host_font_weight_override(host: Option<&Host>) -> bool {
    let Some(host) = host else {
        return false;
    };
    has_effective_override(
        host.font_weight_override,
        has_legacy_u16_value(host.font_weight),
    )
}

pub fn clear_host_theme_override(host: &Host) -> Host {
    let mut next = host.clone();
    next.theme = None;
    next.theme_override = Some(false);
    next
}

pub fn clear_host_font_family_override(host: &Host) -> Host {
    let mut next = host.clone();
    next.font_family = None;
    next.font_family_override = Some(false);
    next
}

pub fn clear_host_font_size_override(host: &Host) -> Host {
    let mut next = host.clone();
    next.font_size = None;
    next.font_size_override = Some(false);
    next
}

pub fn clear_host_font_weight_override(host: &Host) -> Host {
    let mut next = host.clone();
    next.font_weight = None;
    next.font_weight_override = Some(false);
    next
}

/// Merge a full host snapshot originating from a terminal session into `saved_host`,
/// preserving `id`, `protocol`, `port`, and `mosh_enabled` from `saved_host`
/// (`domain/terminalAppearance.ts:mergeTerminalHostUpdate`).
pub fn merge_terminal_host_snapshot(saved_host: &Host, terminal_host_update: &Host) -> Host {
    let mut next = terminal_host_update.clone();
    next.id = saved_host.id.clone();
    next.protocol = saved_host.protocol.clone();
    next.port = saved_host.port;
    next.mosh_enabled = saved_host.mosh_enabled;
    next
}

/// Merge a partial `TerminalHostUpdate` into `saved_host`, preserving unrelated
/// saved host fields as well as `id`, `protocol`, `port`, and `mosh_enabled`.
pub fn merge_terminal_host_update(
    saved_host: &Host,
    update: &TerminalHostUpdate,
) -> Host {
    let mut next = saved_host.clone();
    if let Some(ref username) = update.username {
        next.username = username.clone();
    }
    if let Some(ref auth_method) = update.auth_method {
        next.auth_method = *auth_method;
    }
    if let Some(ref password) = update.password {
        next.password = password.clone();
    }
    if let Some(ref bookmarks) = update.sftp_bookmarks {
        next.sftp_bookmarks = bookmarks.clone();
    }
    if let Some(ref theme) = update.theme {
        next.theme = theme.clone();
    }
    if let Some(theme_override) = update.theme_override {
        next.theme_override = theme_override;
    }
    if let Some(ref font_family) = update.font_family {
        next.font_family = font_family.clone();
    }
    if let Some(font_family_override) = update.font_family_override {
        next.font_family_override = font_family_override;
    }
    if let Some(font_size) = update.font_size {
        next.font_size = font_size;
    }
    if let Some(font_size_override) = update.font_size_override {
        next.font_size_override = font_size_override;
    }
    if let Some(font_weight) = update.font_weight {
        next.font_weight = font_weight;
    }
    if let Some(font_weight_override) = update.font_weight_override {
        next.font_weight_override = font_weight_override;
    }
    if let Some(show_ts) = update.show_line_timestamps {
        next.show_line_timestamps = Some(show_ts);
    }
    next
}

pub fn resolve_host_terminal_theme_id(host: Option<&Host>, default_theme_id: &str) -> String {
    if has_host_theme_override(host) {
        if let Some(theme) = host.and_then(|h| h.theme.as_deref()).filter(|t| !t.is_empty()) {
            return theme.to_string();
        }
    }
    default_theme_id.to_string()
}

pub fn resolve_host_terminal_font_family_id(
    host: Option<&Host>,
    default_font_family_id: &str,
) -> String {
    if has_host_font_family_override(host) {
        if let Some(font) = host
            .and_then(|h| h.font_family.as_deref())
            .filter(|f| !f.is_empty())
        {
            return font.to_string();
        }
    }
    default_font_family_id.to_string()
}

pub fn resolve_host_terminal_font_size(host: Option<&Host>, default_font_size: f32) -> f32 {
    if has_host_font_size_override(host) {
        if let Some(size) = host.and_then(|h| h.font_size) {
            return size;
        }
    }
    default_font_size
}

pub fn resolve_host_terminal_font_weight(host: Option<&Host>, default_font_weight: u16) -> u16 {
    if has_host_font_weight_override(host) {
        if let Some(weight) = host.and_then(|h| h.font_weight) {
            return weight;
        }
    }
    default_font_weight
}

pub fn has_session_font_size_override(session: Option<&SessionFontSizeOverride>) -> bool {
    let Some(session) = session else {
        return false;
    };
    has_effective_override(
        session.font_size_override,
        has_legacy_f32_value(session.font_size),
    )
}

pub fn apply_session_font_size_to_host(
    host: &Host,
    session: Option<&SessionFontSizeOverride>,
) -> Host {
    if !has_session_font_size_override(session) {
        return host.clone();
    }
    let Some(font_size) = session.and_then(|s| s.font_size) else {
        return host.clone();
    };
    let mut next = host.clone();
    next.font_size = Some(font_size);
    next.font_size_override = Some(true);
    next
}

pub fn clear_session_font_size_override(
    _session: &SessionFontSizeOverride,
) -> SessionFontSizeOverride {
    SessionFontSizeOverride {
        font_size: None,
        font_size_override: Some(false),
    }
}

/// Sentinel stored in per-mode manual terminal theme settings.
pub const TERMINAL_THEME_AUTO: &str = "auto";

/// Core light UI theme preset ID -> matching terminal theme ID (7 entries).
pub const CORE_LIGHT_UI_TO_TERMINAL_THEME: &[(&str, &str)] = &[
    ("snow", "ui-snow"),
    ("pure-white", "ui-pure-white"),
    ("ivory", "ui-ivory"),
    ("mist", "ui-mist"),
    ("mint", "ui-mint"),
    ("sand", "ui-sand"),
    ("lavender", "ui-lavender"),
];

/// Core dark UI theme preset ID -> matching terminal theme ID (7 entries).
pub const CORE_DARK_UI_TO_TERMINAL_THEME: &[(&str, &str)] = &[
    ("pure-black", "ui-pure-black"),
    ("midnight", "ui-midnight"),
    ("deep-blue", "ui-deep-blue"),
    ("vscode", "ui-vscode"),
    ("graphite", "ui-graphite"),
    ("obsidian", "ui-obsidian"),
    ("forest", "ui-forest"),
];

/// Extended/system light UI theme preset ID -> matching terminal theme ID (55 entries).
pub const SYSTEM_LIGHT_UI_TO_TERMINAL_THEME: &[(&str, &str)] = &[
    ("a-cup-of-coffee", "system-a-cup-of-coffee-light"),
    ("abolkog", "system-abolkog-light"),
    ("aurora", "system-aurora-light"),
    ("ayu", "system-ayu-light"),
    ("base16-flat", "system-base16-flat-light"),
    ("base16-mocha", "system-base16-mocha-light"),
    ("blue-dolphin", "system-blue-dolphin-light"),
    ("calm-days-sober-nights-sky", "system-calm-days-sober-nights-sky-light"),
    ("catppuccin", "system-catppuccin-light"),
    ("chai", "system-chai-light"),
    ("chinolor", "system-chinolor-light"),
    ("cyberdyne", "system-cyberdyne-light"),
    ("desert", "system-desert-light"),
    ("django-reborn-again", "system-django-reborn-again-light"),
    ("espresso", "system-espresso-light"),
    ("eyehealth", "system-eyehealth-light"),
    ("flexoki", "system-flexoki-light"),
    ("fox", "system-fox-light"),
    ("garbage-oracle", "system-garbage-oracle-light"),
    ("github", "system-github-light"),
    ("gruvbox-material", "system-gruvbox-material-light"),
    ("homebrew", "system-homebrew-light"),
    ("ic-orange-ppl", "system-ic-orange-ppl-light"),
    ("ikki", "system-ikki-light"),
    ("kanso-ink", "system-kanso-ink-light"),
    ("kary-pro-colors", "system-kary-pro-colors-light"),
    ("light-purple", "system-light-purple-light"),
    ("mondrian", "system-mondrian-light"),
    ("monochrome", "system-monochrome-light"),
    ("monochrome-stone", "system-monochrome-stone-light"),
    ("monokai-pro-spectrum", "system-monokai-pro-spectrum-light"),
    ("monospace", "system-monospace-light"),
    ("noctis-azureus", "system-noctis-azureus-light"),
    ("noctis-hibernus", "system-noctis-hibernus-light"),
    ("noir-essence", "system-noir-essence-light"),
    ("nord-midnight", "system-nord-midnight-light"),
    ("notionish", "system-notionish-light"),
    ("phonebook", "system-phonebook-light"),
    ("polychrome", "system-polychrome-light"),
    ("purplepeter", "system-purplepeter-light"),
    ("rainglow-codecourse", "system-rainglow-codecourse-light"),
    ("rainglow-crisp", "system-rainglow-crisp-light"),
    ("rainglow-lavender", "system-rainglow-lavender-light"),
    ("remedy-tilted", "system-remedy-tilted-light"),
    ("rose-pine", "system-rose-pine-light"),
    ("selene-selenized", "system-selene-selenized-light"),
    ("soft-color", "system-soft-color-light"),
    ("tearout", "system-tearout-light"),
    ("tokyo-night", "system-tokyo-night-light"),
    ("tomorrow-night-eighties", "system-tomorrow-night-eighties-light"),
    ("vaporizer-turquoise", "system-vaporizer-turquoise-light"),
    ("xotopio", "system-xotopio-light"),
    ("yuttari", "system-yuttari-light"),
    ("zenbones-rosebones", "system-zenbones-rosebones-light"),
    ("zhxo-red", "system-zhxo-red-light"),
];

/// Extended/system dark UI theme preset ID -> matching terminal theme ID (55 entries).
pub const SYSTEM_DARK_UI_TO_TERMINAL_THEME: &[(&str, &str)] = &[
    ("a-cup-of-coffee", "system-a-cup-of-coffee-dark"),
    ("abolkog", "system-abolkog-dark"),
    ("aurora", "system-aurora-dark"),
    ("ayu", "system-ayu-dark"),
    ("base16-flat", "system-base16-flat-dark"),
    ("base16-mocha", "system-base16-mocha-dark"),
    ("blue-dolphin", "system-blue-dolphin-dark"),
    ("calm-days-sober-nights-sky", "system-calm-days-sober-nights-sky-dark"),
    ("catppuccin", "system-catppuccin-dark"),
    ("chai", "system-chai-dark"),
    ("chinolor", "system-chinolor-dark"),
    ("cyberdyne", "system-cyberdyne-dark"),
    ("desert", "system-desert-dark"),
    ("django-reborn-again", "system-django-reborn-again-dark"),
    ("espresso", "system-espresso-dark"),
    ("eyehealth", "system-eyehealth-dark"),
    ("flexoki", "system-flexoki-dark"),
    ("fox", "system-fox-dark"),
    ("garbage-oracle", "system-garbage-oracle-dark"),
    ("github", "system-github-dark"),
    ("gruvbox-material", "system-gruvbox-material-dark"),
    ("homebrew", "system-homebrew-dark"),
    ("ic-orange-ppl", "system-ic-orange-ppl-dark"),
    ("ikki", "system-ikki-dark"),
    ("kanso-ink", "system-kanso-ink-dark"),
    ("kary-pro-colors", "system-kary-pro-colors-dark"),
    ("light-purple", "system-light-purple-dark"),
    ("mondrian", "system-mondrian-dark"),
    ("monochrome", "system-monochrome-dark"),
    ("monochrome-stone", "system-monochrome-stone-dark"),
    ("monokai-pro-spectrum", "system-monokai-pro-spectrum-dark"),
    ("monospace", "system-monospace-dark"),
    ("noctis-azureus", "system-noctis-azureus-dark"),
    ("noctis-hibernus", "system-noctis-hibernus-dark"),
    ("noir-essence", "system-noir-essence-dark"),
    ("nord-midnight", "system-nord-midnight-dark"),
    ("notionish", "system-notionish-dark"),
    ("phonebook", "system-phonebook-dark"),
    ("polychrome", "system-polychrome-dark"),
    ("purplepeter", "system-purplepeter-dark"),
    ("rainglow-codecourse", "system-rainglow-codecourse-dark"),
    ("rainglow-crisp", "system-rainglow-crisp-dark"),
    ("rainglow-lavender", "system-rainglow-lavender-dark"),
    ("remedy-tilted", "system-remedy-tilted-dark"),
    ("rose-pine", "system-rose-pine-dark"),
    ("selene-selenized", "system-selene-selenized-dark"),
    ("soft-color", "system-soft-color-dark"),
    ("tearout", "system-tearout-dark"),
    ("tokyo-night", "system-tokyo-night-dark"),
    ("tomorrow-night-eighties", "system-tomorrow-night-eighties-dark"),
    ("vaporizer-turquoise", "system-vaporizer-turquoise-dark"),
    ("xotopio", "system-xotopio-dark"),
    ("yuttari", "system-yuttari-dark"),
    ("zenbones-rosebones", "system-zenbones-rosebones-dark"),
    ("zhxo-red", "system-zhxo-red-dark"),
];

pub(super) fn lookup_pair(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

pub(super) fn lookup_core_ui_to_terminal(ui_theme_id: &str) -> Option<&'static str> {
    lookup_pair(CORE_LIGHT_UI_TO_TERMINAL_THEME, ui_theme_id)
        .or_else(|| lookup_pair(CORE_DARK_UI_TO_TERMINAL_THEME, ui_theme_id))
}

