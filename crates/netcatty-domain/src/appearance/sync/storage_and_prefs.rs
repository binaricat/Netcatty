use super::*;

pub const STORAGE_KEY_THEME: &str = "netcatty_theme_v1";
pub const STORAGE_KEY_UI_THEME_LIGHT: &str = "netcatty_ui_theme_light_v1";
pub const STORAGE_KEY_UI_THEME_DARK: &str = "netcatty_ui_theme_dark_v1";
pub const STORAGE_KEY_ACCENT_MODE: &str = "netcatty_accent_mode_v1";
pub const STORAGE_KEY_COLOR: &str = "netcatty_color_v1";
pub const STORAGE_KEY_CUSTOM_THEMES: &str = "netcatty_custom_themes_v1";
pub const STORAGE_KEY_TERM_FOLLOW_APP_THEME: &str = "netcatty_term_follow_app_theme_v1";

pub const DEFAULT_CUSTOM_ACCENT: &str = "221.2 83.2% 53.3%";

/// Core + extended light/dark UI preset IDs (62 each) for validation in `appearanceSync`.
pub const VALID_LIGHT_UI_THEME_IDS: &[&str] = &[
    "snow",
    "pure-white",
    "ivory",
    "mist",
    "mint",
    "sand",
    "lavender",
    "a-cup-of-coffee",
    "abolkog",
    "aurora",
    "ayu",
    "base16-flat",
    "base16-mocha",
    "blue-dolphin",
    "calm-days-sober-nights-sky",
    "catppuccin",
    "chai",
    "chinolor",
    "cyberdyne",
    "desert",
    "django-reborn-again",
    "espresso",
    "eyehealth",
    "flexoki",
    "fox",
    "garbage-oracle",
    "github",
    "gruvbox-material",
    "homebrew",
    "ic-orange-ppl",
    "ikki",
    "kanso-ink",
    "kary-pro-colors",
    "light-purple",
    "mondrian",
    "monochrome",
    "monochrome-stone",
    "monokai-pro-spectrum",
    "monospace",
    "noctis-azureus",
    "noctis-hibernus",
    "noir-essence",
    "nord-midnight",
    "notionish",
    "phonebook",
    "polychrome",
    "purplepeter",
    "rainglow-codecourse",
    "rainglow-crisp",
    "rainglow-lavender",
    "remedy-tilted",
    "rose-pine",
    "selene-selenized",
    "soft-color",
    "tearout",
    "tokyo-night",
    "tomorrow-night-eighties",
    "vaporizer-turquoise",
    "xotopio",
    "yuttari",
    "zenbones-rosebones",
    "zhxo-red",
];

pub const VALID_DARK_UI_THEME_IDS: &[&str] = &[
    "pure-black",
    "midnight",
    "deep-blue",
    "vscode",
    "graphite",
    "obsidian",
    "forest",
    "a-cup-of-coffee",
    "abolkog",
    "aurora",
    "ayu",
    "base16-flat",
    "base16-mocha",
    "blue-dolphin",
    "calm-days-sober-nights-sky",
    "catppuccin",
    "chai",
    "chinolor",
    "cyberdyne",
    "desert",
    "django-reborn-again",
    "espresso",
    "eyehealth",
    "flexoki",
    "fox",
    "garbage-oracle",
    "github",
    "gruvbox-material",
    "homebrew",
    "ic-orange-ppl",
    "ikki",
    "kanso-ink",
    "kary-pro-colors",
    "light-purple",
    "mondrian",
    "monochrome",
    "monochrome-stone",
    "monokai-pro-spectrum",
    "monospace",
    "noctis-azureus",
    "noctis-hibernus",
    "noir-essence",
    "nord-midnight",
    "notionish",
    "phonebook",
    "polychrome",
    "purplepeter",
    "rainglow-codecourse",
    "rainglow-crisp",
    "rainglow-lavender",
    "remedy-tilted",
    "rose-pine",
    "selene-selenized",
    "soft-color",
    "tearout",
    "tokyo-night",
    "tomorrow-night-eighties",
    "vaporizer-turquoise",
    "xotopio",
    "yuttari",
    "zenbones-rosebones",
    "zhxo-red",
];

pub fn is_valid_theme_mode(value: &str) -> bool {
    matches!(value, "light" | "dark" | "system")
}

pub fn is_valid_ui_theme_id(mode: TerminalThemeType, id: &str) -> bool {
    match mode {
        TerminalThemeType::Light => VALID_LIGHT_UI_THEME_IDS.contains(&id),
        TerminalThemeType::Dark => VALID_DARK_UI_THEME_IDS.contains(&id),
    }
}

pub fn is_valid_hsl_token(value: &str) -> bool {
    parse_hsl_token(value).is_some()
}

// ---------------------------------------------------------------------------
// CustomAccentSync (`application/state/customAccentSync.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomAccentMutationSource {
    Local,
    Incoming,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomAccentRecord {
    pub color: String,
    pub version: u64,
}

impl Default for CustomAccentRecord {
    fn default() -> Self {
        Self {
            color: DEFAULT_CUSTOM_ACCENT.to_string(),
            version: 0,
        }
    }
}

pub(super) fn normalize_accent_color(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if is_valid_hsl_token(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

pub fn parse_custom_accent_record(raw: &Value) -> CustomAccentRecord {
    match raw {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') {
                if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                    return parse_custom_accent_record(&parsed);
                }
            }
            if let Some(color) = normalize_accent_color(trimmed) {
                return CustomAccentRecord { color, version: 0 };
            }
            CustomAccentRecord::default()
        }
        Value::Object(map) => {
            let color = map
                .get("color")
                .and_then(Value::as_str)
                .and_then(normalize_accent_color)
                .unwrap_or_else(|| DEFAULT_CUSTOM_ACCENT.to_string());
            let version = map
                .get("version")
                .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()))
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| v.floor() as u64)
                .unwrap_or(0);
            CustomAccentRecord { color, version }
        }
        _ => CustomAccentRecord::default(),
    }
}

pub fn serialize_custom_accent_record(record: &CustomAccentRecord) -> String {
    let color = normalize_accent_color(&record.color)
        .unwrap_or_else(|| DEFAULT_CUSTOM_ACCENT.to_string());
    serde_json::json!({
        "color": color,
        "version": record.version,
    })
    .to_string()
}

pub fn should_apply_custom_accent_record(
    current: &CustomAccentRecord,
    incoming: &CustomAccentRecord,
) -> bool {
    if incoming.version > current.version {
        return true;
    }
    if incoming.version < current.version {
        return false;
    }
    if incoming.version == 0 && current.version == 0 {
        return incoming.color != current.color;
    }
    false
}

pub fn should_broadcast_custom_accent_change(
    mutation_source: CustomAccentMutationSource,
    persist_mounted: bool,
) -> (bool, CustomAccentMutationSource) {
    if mutation_source == CustomAccentMutationSource::Incoming {
        return (false, CustomAccentMutationSource::Local);
    }
    (persist_mounted, CustomAccentMutationSource::Local)
}

// ---------------------------------------------------------------------------
// AppearanceSync (`application/state/appearanceSync.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppThemePreference {
    Light,
    Dark,
    System,
}

impl AppThemePreference {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceState {
    pub theme: AppThemePreference,
    pub light_ui_theme_id: String,
    pub dark_ui_theme_id: String,
    pub accent_mode: AccentModeKind,
    pub custom_accent: String,
    pub custom_accent_version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceRenderSnapshot {
    pub theme: AppThemePreference,
    pub resolved_theme: TerminalThemeType,
    pub light_ui_theme_id: String,
    pub dark_ui_theme_id: String,
    pub accent_mode: AccentModeKind,
    pub custom_accent: String,
    pub custom_accent_version: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceSyncEvent {
    pub key: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredAppearanceValues {
    pub theme: Value,
    pub light_ui_theme_id: Value,
    pub dark_ui_theme_id: Value,
    pub accent_mode: Value,
    pub custom_accent: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceStorageEventResolution {
    pub handled: bool,
    pub next: AppearanceState,
}

pub fn has_persisted_appearance_changed(
    previous: &AppearanceRenderSnapshot,
    current: &AppearanceRenderSnapshot,
) -> bool {
    previous.theme != current.theme
        || previous.light_ui_theme_id != current.light_ui_theme_id
        || previous.dark_ui_theme_id != current.dark_ui_theme_id
        || previous.accent_mode != current.accent_mode
        || previous.custom_accent != current.custom_accent
        || previous.custom_accent_version != current.custom_accent_version
}

pub fn resolve_incoming_appearance_value<T, F>(
    incoming: Option<&AppearanceSyncEvent>,
    key: &str,
    stored_value: &Value,
    current_value: T,
    parse_valid: F,
) -> T
where
    F: Fn(&Value) -> Option<T>,
{
    if let Some(ev) = incoming {
        if ev.key == key {
            if let Some(valid) = parse_valid(&ev.value) {
                return valid;
            }
        }
        // Keyed IPC updates keep current in-memory value for non-matching keys.
        return current_value;
    }
    parse_valid(stored_value).unwrap_or(current_value)
}

pub fn resolve_appearance_sync_state(
    current: &AppearanceState,
    stored: &StoredAppearanceValues,
    incoming: Option<&AppearanceSyncEvent>,
) -> AppearanceState {
    let theme = resolve_incoming_appearance_value(
        incoming,
        STORAGE_KEY_THEME,
        &stored.theme,
        current.theme,
        |v| v.as_str().and_then(AppThemePreference::parse),
    );
    let light_ui_theme_id = resolve_incoming_appearance_value(
        incoming,
        STORAGE_KEY_UI_THEME_LIGHT,
        &stored.light_ui_theme_id,
        current.light_ui_theme_id.clone(),
        |v| {
            v.as_str()
                .filter(|s| is_valid_ui_theme_id(TerminalThemeType::Light, s))
                .map(str::to_string)
        },
    );
    let dark_ui_theme_id = resolve_incoming_appearance_value(
        incoming,
        STORAGE_KEY_UI_THEME_DARK,
        &stored.dark_ui_theme_id,
        current.dark_ui_theme_id.clone(),
        |v| {
            v.as_str()
                .filter(|s| is_valid_ui_theme_id(TerminalThemeType::Dark, s))
                .map(str::to_string)
        },
    );
    let accent_mode = resolve_incoming_appearance_value(
        incoming,
        STORAGE_KEY_ACCENT_MODE,
        &stored.accent_mode,
        current.accent_mode,
        |v| v.as_str().and_then(AccentModeKind::parse),
    );

    let current_accent_record = CustomAccentRecord {
        color: current.custom_accent.clone(),
        version: current.custom_accent_version,
    };
    let incoming_accent_raw = incoming
        .filter(|ev| ev.key == STORAGE_KEY_COLOR)
        .map(|ev| &ev.value);
    let resolved_accent_record = if let Some(raw) = incoming_accent_raw {
        parse_custom_accent_record(raw)
    } else if incoming.is_some() {
        current_accent_record.clone()
    } else {
        parse_custom_accent_record(&stored.custom_accent)
    };
    let next_accent_record =
        if should_apply_custom_accent_record(&current_accent_record, &resolved_accent_record) {
            resolved_accent_record
        } else {
            current_accent_record
        };

    AppearanceState {
        theme,
        light_ui_theme_id,
        dark_ui_theme_id,
        accent_mode,
        custom_accent: next_accent_record.color,
        custom_accent_version: next_accent_record.version,
    }
}

pub fn resolve_appearance_storage_event(
    current: &AppearanceState,
    key: Option<&str>,
    new_value: Option<&str>,
) -> AppearanceStorageEventResolution {
    let Some(key) = key else {
        return AppearanceStorageEventResolution {
            handled: false,
            next: current.clone(),
        };
    };
    if key == STORAGE_KEY_THEME {
        let mut next = current.clone();
        if let Some(theme) = new_value.and_then(AppThemePreference::parse) {
            next.theme = theme;
        }
        return AppearanceStorageEventResolution {
            handled: true,
            next,
        };
    }
    if key == STORAGE_KEY_UI_THEME_LIGHT {
        let mut next = current.clone();
        if let Some(val) = new_value.filter(|v| is_valid_ui_theme_id(TerminalThemeType::Light, v)) {
            next.light_ui_theme_id = val.to_string();
        }
        return AppearanceStorageEventResolution {
            handled: true,
            next,
        };
    }
    if key == STORAGE_KEY_UI_THEME_DARK {
        let mut next = current.clone();
        if let Some(val) = new_value.filter(|v| is_valid_ui_theme_id(TerminalThemeType::Dark, v)) {
            next.dark_ui_theme_id = val.to_string();
        }
        return AppearanceStorageEventResolution {
            handled: true,
            next,
        };
    }
    if key == STORAGE_KEY_ACCENT_MODE {
        let mut next = current.clone();
        if let Some(mode) = new_value.and_then(AccentModeKind::parse) {
            next.accent_mode = mode;
        }
        return AppearanceStorageEventResolution {
            handled: true,
            next,
        };
    }
    if key == STORAGE_KEY_COLOR {
        let Some(raw_str) = new_value else {
            return AppearanceStorageEventResolution {
                handled: true,
                next: current.clone(),
            };
        };
        let incoming = parse_custom_accent_record(&Value::String(raw_str.to_string()));
        let current_record = CustomAccentRecord {
            color: current.custom_accent.clone(),
            version: current.custom_accent_version,
        };
        if !should_apply_custom_accent_record(&current_record, &incoming) {
            return AppearanceStorageEventResolution {
                handled: true,
                next: current.clone(),
            };
        }
        let mut next = current.clone();
        next.custom_accent = incoming.color;
        next.custom_accent_version = incoming.version;
        return AppearanceStorageEventResolution {
            handled: true,
            next,
        };
    }
    AppearanceStorageEventResolution {
        handled: false,
        next: current.clone(),
    }
}

// ---------------------------------------------------------------------------
// AppearanceChromeStore (`application/state/appearanceChromeStore.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceChromeSnapshot {
    pub accent_mode: AccentModeKind,
    pub custom_accent: String,
}

impl Default for AppearanceChromeSnapshot {
    fn default() -> Self {
        Self {
            accent_mode: AccentModeKind::Theme,
            custom_accent: String::new(),
        }
    }
}

pub(super) type StoreListener = Arc<dyn Fn(&AppearanceChromeSnapshot) + Send + Sync>;

/// External store notifying subscribers ONLY when `accent_mode` or `custom_accent` changes.
#[derive(Default)]
pub struct AppearanceChromeStore {
    pub(super) snapshot: AppearanceChromeSnapshot,
    pub(super) next_id: u64,
    pub(super) listeners: BTreeMap<u64, StoreListener>,
}

impl AppearanceChromeStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_snapshot(&self) -> &AppearanceChromeSnapshot {
        &self.snapshot
    }

    pub fn publish(&mut self, next: AppearanceChromeSnapshot) -> bool {
        if self.snapshot == next {
            return false;
        }
        self.snapshot = next;
        let snap = self.snapshot.clone();
        let listeners: Vec<StoreListener> = self.listeners.values().cloned().collect();
        for listener in listeners {
            listener(&snap);
        }
        true
    }

    pub fn subscribe(&mut self, listener: StoreListener) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.listeners.insert(id, listener);
        id
    }

    pub fn unsubscribe(&mut self, id: u64) {
        self.listeners.remove(&id);
    }
}

// ---------------------------------------------------------------------------
// CustomThemeStore (`application/state/customThemeStore.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct CustomThemeStore {
    pub(super) themes: Vec<TerminalTheme>,
    pub(super) revision: u64,
}

