use super::*;

/// Global handle exposing the shared `Entity<AppearanceStore>` to components that only
/// receive `&mut App` (e.g. `WindowedToolSlot` in side panels). Installed automatically by
/// `init_appearance`.
#[derive(Clone)]
pub struct AppearanceStoreHandle(pub Entity<AppearanceStore>);

impl Global for AppearanceStoreHandle {}

/// Shared live Appearance state observed by both the main window and the standalone
/// Settings window so theme, accent, opacity, frosted-glass, and terminal appearance
/// changes apply immediately across app chrome and terminal canvases/bars.
pub struct AppearanceStore {
    pub main_palette_revision: u64,
    pub(crate) plugin_packs: plugin_packs::ThemePacks,
    pub theme_mode: ThemeModePreference,
    pub system_mode: ResolvedThemeMode,
    pub light_ui_theme_id: String,
    pub dark_ui_theme_id: String,
    pub accent_mode: AccentMode,
    pub custom_accent: String,
    pub custom_accent_version: u64,
    pub window_opacity: f32,
    preferred_opacity: f32,
    pub window_background_blur: bool,
    pub ui_language: &'static str,
    pub ui_font_family: SharedString,
    pub ui_font_family_id: String,
    // Terminal appearance state (synchronized into `GlobalTerminalAppearance`)
    pub follow_app_terminal_theme: bool,
    pub terminal_theme_id: String,
    pub terminal_theme_dark_id: String,
    pub terminal_theme_light_id: String,
    pub terminal_font_family: String,
    pub terminal_font_size: f32,
    pub terminal_font_weight: u16,
    pub terminal_text_options:netcatty_terminal::themes::typography::TerminalTextOptions,
    pub(super) custom_theme_store: CustomThemeStore,
    pub(super) custom_theme_baseline:Vec<serde_json::Value>,
    pub(super) custom_themes_persist_dir: Option<std::path::PathBuf>,
    pub(super) favorite_theme_ids: Vec<String>,
    pub(super) user_intent: ThemeUserIntent,
    pub(super) revision: u64,
    pub(super) tokens: NetcattyTokens,
}

#[allow(dead_code)]
impl AppearanceStore {
    pub fn new(system_mode: ResolvedThemeMode) -> Self {
        let resolved = resolve_theme_mode(DEFAULT_THEME_MODE, system_mode);
        let initial_id = default_ui_theme_id(resolved);
        let tokens = NetcattyTokens::resolve(
            resolved,
            initial_id,
            DEFAULT_ACCENT_MODE,
            DEFAULT_CUSTOM_ACCENT,
        );
        Self {
            main_palette_revision: 0,
            plugin_packs: Default::default(),
            theme_mode: DEFAULT_THEME_MODE,
            system_mode,
            light_ui_theme_id: DEFAULT_LIGHT_UI_THEME.to_string(),
            dark_ui_theme_id: DEFAULT_DARK_UI_THEME.to_string(),
            accent_mode: DEFAULT_ACCENT_MODE,
            custom_accent: DEFAULT_CUSTOM_ACCENT.to_string(),
            custom_accent_version: 0,
            window_opacity: DEFAULT_WINDOW_OPACITY,
            preferred_opacity: 0.85,
            window_background_blur: DEFAULT_WINDOW_BACKGROUND_BLUR,
            ui_language: netcatty_domain::locale::preferred_system_language(),
            ui_font_family: UI_FONT_FAMILY.into(),
            ui_font_family_id:"mona-sans".into(),
            follow_app_terminal_theme: true,
            terminal_theme_id: "netcatty-dark".to_string(),
            terminal_theme_dark_id: TERMINAL_THEME_AUTO.to_string(),
            terminal_theme_light_id: TERMINAL_THEME_AUTO.to_string(),
            terminal_font_family: "auto".to_string(),
            terminal_font_size: DEFAULT_FONT_SIZE,
            terminal_font_weight: 400,terminal_text_options:Default::default(),
            custom_theme_store: CustomThemeStore::new(),
            custom_theme_baseline:Vec::new(),
            custom_themes_persist_dir: None,
            favorite_theme_ids: Vec::new(),
            user_intent: ThemeUserIntent::Idle,
            revision: 1,
            tokens,
        }
    }

    pub fn resolved_mode(&self) -> ResolvedThemeMode {
        resolve_theme_mode(self.theme_mode, self.system_mode)
    }

    pub fn active_palette_id(&self) -> &str {
        match self.resolved_mode() {
            ResolvedThemeMode::Light => &self.light_ui_theme_id,
            ResolvedThemeMode::Dark => &self.dark_ui_theme_id,
        }
    }

    pub fn active_palette(&self) -> &'static UiThemePreset {
        resolve_ui_theme(self.resolved_mode(), self.active_palette_id())
    }

    pub fn tokens(&self) -> NetcattyTokens {
        self.tokens
    }

    pub fn custom_themes(&self) -> &[DomainTerminalTheme] {
        self.custom_theme_store.get_custom_themes()
    }

    pub fn favorite_theme_ids(&self) -> &[String] {
        &self.favorite_theme_ids
    }

    pub fn theme_user_intent(&self) -> &ThemeUserIntent {
        &self.user_intent
    }

    pub fn appearance_settings_snapshot(&self) -> TerminalAppearanceSettings {
        TerminalAppearanceSettings {
            terminal_theme_id: self.terminal_theme_id.clone(),
            terminal_theme_dark_id: self.terminal_theme_dark_id.clone(),
            terminal_theme_light_id: self.terminal_theme_light_id.clone(),
            follow_app_terminal_theme: self.follow_app_terminal_theme,
            resolved_theme: match self.resolved_mode() {
                ResolvedThemeMode::Dark => TerminalThemeType::Dark,
                ResolvedThemeMode::Light => TerminalThemeType::Light,
            },
            light_ui_theme_id: self.light_ui_theme_id.clone(),
            dark_ui_theme_id: self.dark_ui_theme_id.clone(),
            accent_mode: match self.accent_mode {
                AccentMode::Theme => AccentModeKind::Theme,
                AccentMode::Custom => AccentModeKind::Custom,
            },
            custom_accent: self.custom_accent.clone(),
        }
    }

    /// Resolve global terminal appearance from the live store state.
    pub fn resolved_global_terminal_appearance(&self) -> ResolvedTerminalAppearance {
        let settings = self.appearance_settings_snapshot();
        terminal_appearance::resolved_from_settings_and_intent(
            None,
            &settings,
            &self.user_intent,
            self.custom_theme_store.get_custom_themes(),
        )
    }

    /// Resolve terminal appearance for an optional host from the live store state.
    pub fn resolved_terminal_appearance_for_host(
        &self,
        host: Option<&Host>,
    ) -> ResolvedTerminalAppearance {
        let settings = self.appearance_settings_snapshot();
        terminal_appearance::resolved_from_settings_and_intent(
            host,
            &settings,
            &self.user_intent,
            self.custom_theme_store.get_custom_themes(),
        )
    }

    pub fn window_opacity_pct(&self) -> u8 {
        (self.window_opacity * 100.0).round().clamp(50.0, 100.0) as u8
    }

    pub fn window_background_appearance(&self) -> WindowBackgroundAppearance {
        window_background_appearance_for(self.window_background_blur, self.window_opacity)
    }

    pub(crate) fn observe_window_opacity<V: 'static>(
        appearance: &Entity<Self>,
        window: &mut gpui_kit::Window,
        cx: &mut Context<V>,
    ) -> gpui_kit::Subscription {
        // A palette or font change must not reconfigure native surfaces or do X11 I/O.
        let mut previous = (1.0, WindowBackgroundAppearance::Opaque);
        let mut apply = move |store: &Self, window: &gpui_kit::Window| {
            let opacity = clamp_window_opacity(store.window_opacity);
            let background = store.window_background_appearance();
            if previous == (opacity, background) {
                return;
            }
            if previous.1 != background {
                window.set_background_appearance(background);
            }
            #[cfg(target_os = "macos")]
            macos_opacity::apply(window, opacity, background == WindowBackgroundAppearance::Blurred);
            #[cfg(target_os = "windows")]
            windows_opacity::apply(window, opacity);
            #[cfg(target_os = "linux")]
            if let Err(error) = linux_opacity::apply(window, opacity) {
                eprintln!("Could not set X11 window opacity: {error}");
                return;
            }
            previous = (opacity, background);
        };
        apply(appearance.read(cx), window);
        cx.observe_in(appearance, window, move |_, store, window, cx| {
            apply(store.read(cx), window);
            window.refresh();
            cx.notify();
        })
    }

    pub fn effective_ui_font_family(&self) -> SharedString {
        if self.ui_font_family_id=="system-ui" || (cfg!(target_os="macos") && self.ui_font_family_id=="sf-pro") {
            ".SystemUIFont".into()
        } else {
            self.ui_font_family.clone()
        }
    }

    pub(super) fn publish_global_terminal_appearance(&mut self, cx: &mut App) {
        self.revision = self.revision.saturating_add(1);
        let global = terminal_appearance::build_global_terminal_appearance(self, self.revision);
        cx.set_global(global);
    }

    pub(super) fn recompute_and_apply(&mut self, cx: &mut Context<Self>) {
        let resolved = self.resolved_mode();
        let palette_id = self.active_palette_id().to_string();
        self.tokens = self.plugin_pack_tokens(None).unwrap_or_else(|| NetcattyTokens::resolve(
            resolved,
            &palette_id,
            self.accent_mode,
            &self.custom_accent,
        ));
        apply_theme(&self.tokens, &self.effective_ui_font_family(), cx);
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_theme_mode(&mut self, mode: ThemeModePreference, cx: &mut Context<Self>) {
        if self.theme_mode == mode {
            return;
        }
        self.theme_mode = mode;
        self.recompute_and_apply(cx);
    }

    /// Update the live OS appearance detected from GPUI `window.appearance()`.
    pub fn sync_system_mode(&mut self, system_mode: ResolvedThemeMode, cx: &mut Context<Self>) {
        if self.system_mode == system_mode {
            return;
        }
        self.system_mode = system_mode;
        if self.theme_mode == ThemeModePreference::System {
            self.recompute_and_apply(cx);
        }
    }

    pub fn set_palette_for_active_mode(&mut self, palette_id: &str, cx: &mut Context<Self>) {
        match self.resolved_mode() {
            ResolvedThemeMode::Light => {
                if self.light_ui_theme_id == palette_id {
                    return;
                }
                self.light_ui_theme_id = palette_id.to_string();
            }
            ResolvedThemeMode::Dark => {
                if self.dark_ui_theme_id == palette_id {
                    return;
                }
                self.dark_ui_theme_id = palette_id.to_string();
            }
        }
        self.recompute_and_apply(cx);
    }

    pub fn restore_default_palette_for_active_mode(&mut self, cx: &mut Context<Self>) {
        let default_id = default_ui_theme_id(self.resolved_mode());
        self.set_palette_for_active_mode(default_id, cx);
    }

    pub fn set_accent_mode(&mut self, mode: AccentMode, cx: &mut Context<Self>) {
        if self.accent_mode == mode {
            return;
        }
        self.accent_mode = mode;
        self.recompute_and_apply(cx);
    }

    pub fn set_custom_accent(&mut self, hsl_token: &str, cx: &mut Context<Self>) {
        if parse_hsl_token(hsl_token).is_none() {
            return;
        }
        let hsl_token = hsl_token.trim();
        if self.custom_accent == hsl_token {
            return;
        }
        self.custom_accent = hsl_token.to_string();
        self.custom_accent_version = self.custom_accent_version.saturating_add(1);
        self.recompute_and_apply(cx);
    }

    /// Apply an incoming versioned custom-accent update using the official monotonic guard
    /// (`customAccentSync.ts:shouldApplyCustomAccentRecord`) so stale IPC/drag echoes are dropped.
    pub fn set_custom_accent_versioned(
        &mut self,
        hsl_token: &str,
        version: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        if parse_hsl_token(hsl_token).is_none() {
            return false;
        }
        let changed = self.accept_accent_record(netcatty_domain::appearance::CustomAccentRecord {
            color: hsl_token.trim().to_owned(),
            version,
        });
        if changed {
            self.recompute_and_apply(cx);
        }
        changed
    }

    fn accent_record(&self) -> netcatty_domain::appearance::CustomAccentRecord {
        netcatty_domain::appearance::CustomAccentRecord {
            color: self.custom_accent.clone(),
            version: self.custom_accent_version,
        }
    }

    pub(crate) fn persisted_custom_accent(&self) -> Option<String> {
        if self.custom_accent.trim().is_empty() {
            return None;
        }
        Some(netcatty_domain::appearance::serialize_custom_accent_record(&self.accent_record()))
    }

    fn accept_accent_record(&mut self, incoming: netcatty_domain::appearance::CustomAccentRecord) -> bool {
        if !netcatty_domain::appearance::should_apply_custom_accent_record(&self.accent_record(), &incoming) {
            return false;
        }
        self.custom_accent = incoming.color;
        self.custom_accent_version = incoming.version;
        true
    }

    pub fn set_follow_app_terminal_theme(&mut self, follow: bool, cx: &mut Context<Self>) {
        if self.follow_app_terminal_theme == follow {
            return;
        }
        self.follow_app_terminal_theme = follow;
        self.user_intent = ThemeUserIntent::Idle;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_terminal_theme_id(&mut self, theme_id: impl Into<String>, cx: &mut Context<Self>) {
        let next = theme_id.into();
        if self.follow_app_terminal_theme {
            if let Some(sel) =
                netcatty_domain::appearance::get_follow_app_terminal_theme_selection_update(&next)
            {
                match sel.app_theme {
                    TerminalThemeType::Light => {
                        self.theme_mode = ThemeModePreference::Light;
                        self.light_ui_theme_id = sel.ui_theme_id;
                    }
                    TerminalThemeType::Dark => {
                        self.theme_mode = ThemeModePreference::Dark;
                        self.dark_ui_theme_id = sel.ui_theme_id;
                    }
                }
                self.user_intent = ThemeUserIntent::Idle;
                self.recompute_and_apply(cx);
                return;
            }
        }
        let current_slot = match self.resolved_mode() {
            ResolvedThemeMode::Dark => &mut self.terminal_theme_dark_id,
            ResolvedThemeMode::Light => &mut self.terminal_theme_light_id,
        };
        if self.terminal_theme_id == next && current_slot == TERMINAL_THEME_AUTO {
            return;
        }
        self.terminal_theme_id = next;
        *current_slot = TERMINAL_THEME_AUTO.to_owned();
        self.user_intent = ThemeUserIntent::Idle;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn manual_theme_id(&self, mode: ResolvedThemeMode) -> &str {
        let selected = match mode {
            ResolvedThemeMode::Dark => &self.terminal_theme_dark_id,
            ResolvedThemeMode::Light => &self.terminal_theme_light_id,
        };
        if selected.is_empty() || selected == TERMINAL_THEME_AUTO { &self.terminal_theme_id } else { selected }
    }

    pub fn manual_preview_theme(
        &self,
        mode: ResolvedThemeMode,
        cx: &App,
    ) -> netcatty_terminal::themes::TerminalTheme {
        let catalog = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
        catalog
            .find_theme(self.manual_theme_id(mode))
            .or_else(|| catalog.find_theme(&self.terminal_theme_id))
            .unwrap_or_else(netcatty_terminal::themes::default_dark_theme)
    }

    pub fn select_manual_theme(&mut self, mode: ResolvedThemeMode, id: String, cx: &mut Context<Self>) {
        if self.follow_app_terminal_theme { return; }
        match mode {
            ResolvedThemeMode::Dark => self.terminal_theme_dark_id.clone_from(&id),
            ResolvedThemeMode::Light => self.terminal_theme_light_id.clone_from(&id),
        }
        if self.resolved_mode() == mode { self.terminal_theme_id = id; }
        self.user_intent = ThemeUserIntent::Idle;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_terminal_theme_dark_id(
        &mut self,
        theme_id: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let next = theme_id.into();
        if self.terminal_theme_dark_id == next {
            return;
        }
        self.terminal_theme_dark_id = next;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_terminal_theme_light_id(
        &mut self,
        theme_id: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let next = theme_id.into();
        if self.terminal_theme_light_id == next {
            return;
        }
        self.terminal_theme_light_id = next;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_terminal_font_family(&mut self, family: impl Into<String>, cx: &mut Context<Self>) {
        let family = family.into();
        let next = netcatty_domain::appearance::find_terminal_font(&family)
            .map(|font| font.id.to_owned())
            .unwrap_or(family);
        if self.terminal_font_family == next {
            return;
        }
        self.terminal_font_family = next;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_terminal_text_options(
        &mut self,
        next: netcatty_terminal::themes::typography::TerminalTextOptions,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_text_options != next {
            self.terminal_text_options = next;
            self.publish_global_terminal_appearance(cx);
            cx.notify();
        }
    }

    pub fn set_terminal_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let clamped = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        if (self.terminal_font_size - clamped).abs() < 1e-3 {
            return;
        }
        self.terminal_font_size = clamped;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_terminal_font_weight(&mut self, weight: u16, cx: &mut Context<Self>) {
        let clamped = weight.clamp(100, 900);
        if self.terminal_font_weight == clamped {
            return;
        }
        self.terminal_font_weight = clamped;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    pub fn set_theme_user_intent(&mut self, intent: ThemeUserIntent, cx: &mut Context<Self>) {
        if self.user_intent == intent {
            return;
        }
        self.user_intent = intent;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
    }

    /// Override the settings persistence directory (primarily for isolated tests).
    pub fn set_custom_themes_persist_dir(&mut self, dir: std::path::PathBuf) {
        self.custom_themes_persist_dir = Some(dir);
    }

    pub(super) fn save_custom_theme_changes(
        &mut self,
        mut next: CustomThemeStore,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(root) = &self.custom_themes_persist_dir {
            let mut rt =
                crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.clone())
                    .map_err(|e| e.to_string())?;
            let proposed = crate::runtime::settings_runtime::apply_custom_theme_edits(
                &self.custom_theme_baseline,
                &self.custom_theme_store.to_json_values(),
                next.to_json_values(),
            );
            let merged = rt
                .save_custom_theme_changes(self.custom_theme_baseline.clone(), proposed)
                .map_err(|e| e.to_string())?;
            next.load_from_json_values(&merged);
            self.custom_theme_baseline = merged;
        }
        self.custom_theme_store = next;
        self.publish_global_terminal_appearance(cx);
        cx.notify();
        Ok(())
    }
    pub fn add_custom_theme(
        &mut self,
        theme: DomainTerminalTheme,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.custom_themes().iter().any(|t| t.id == theme.id) {
            return Err("A theme with this ID already exists.".into());
        }
        let mut next = self.custom_theme_store.clone();
        next.add_theme(theme);
        self.save_custom_theme_changes(next, cx)
    }
    pub fn update_custom_theme(
        &mut self,
        id: &str,
        theme: DomainTerminalTheme,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut next = self.custom_theme_store.clone();
        if !next.update_theme(id, theme) {
            return Err("The theme has been removed.".into());
        }
        self.save_custom_theme_changes(next, cx)
    }
    pub fn save_edited_custom_theme(
        &mut self,
        original: &DomainTerminalTheme,
        edited: DomainTerminalTheme,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let current = self
            .custom_themes()
            .iter()
            .find(|t| t.id == edited.id)
            .ok_or("The theme has been removed.")?;
        let encode = |v: &DomainTerminalTheme| serde_json::to_value(v).map_err(|e| e.to_string());
        let merged = crate::runtime::merge_fields::merge_field(
            "",
            Some(&encode(original)?),
            Some(&encode(&edited)?),
            Some(&encode(current)?),
        )
        .map_err(|e| e.to_string())?
        .ok_or("The theme has been removed.")?;
        let value = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        self.update_custom_theme(&edited.id, value, cx)
    }
    pub fn delete_custom_theme(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let mut next = self.custom_theme_store.clone();
        next.delete_theme(id);
        self.save_custom_theme_changes(next, cx)?;
        if self.terminal_theme_id == id {
            self.terminal_theme_id = "netcatty-dark".into();
            self.publish_global_terminal_appearance(cx);
            cx.notify()
        }
        Ok(())
    }
    pub fn save_custom_theme_batch(
        &mut self,
        original: &[DomainTerminalTheme],
        draft: &[DomainTerminalTheme],
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if original == draft {
            return Ok(());
        }
        let encode =
            |rows: &[DomainTerminalTheme]| serde_json::to_value(rows).map_err(|e| e.to_string());
        let merged = crate::runtime::merge_fields::merge_field(
            "customTerminalThemes",
            Some(&encode(original)?),
            Some(&encode(draft)?),
            Some(&encode(self.custom_themes())?),
        )
        .map_err(|e| e.to_string())?
        .ok_or("The theme list has been removed.")?;
        let themes = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        let mut next = self.custom_theme_store.clone();
        next.replace_themes(themes);
        self.save_custom_theme_changes(next, cx)
    }

    /// Reload custom themes from `SettingsRuntime` on disk (cross-window / sync refresh).
    pub fn sync_custom_themes_from_disk(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.custom_themes_persist_dir.as_deref() else {
            return false;
        };
        let Ok(values) = load_custom_themes_from_settings_runtime(Some(path)) else {
            return false;
        };
        let prev = self.custom_theme_store.get_custom_themes().to_vec();
        self.custom_theme_store.load_from_json_values(&values);
        self.custom_theme_baseline = values;
        if self.custom_theme_store.get_custom_themes() != prev.as_slice() {
            self.publish_global_terminal_appearance(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn toggle_favorite_theme(&mut self, theme_id: &str, cx: &mut Context<Self>) {
        if let Some(pos) = self.favorite_theme_ids.iter().position(|id| id == theme_id) {
            self.favorite_theme_ids.remove(pos);
        } else {
            self.favorite_theme_ids.push(theme_id.to_string());
        }
        cx.notify();
    }

    /// Rehydrate live `AppearanceStore` from persisted `AppSettings` (e.g. startup or cloud sync)
    /// and broadcast `GlobalTerminalAppearance` immediately.
    pub fn write_terminal_settings(&self, settings: &mut AppSettings) {
        settings.terminal_theme.clone_from(&self.terminal_theme_id);
        settings.terminal_theme_dark = Some(self.terminal_theme_dark_id.clone());
        settings.terminal_theme_light = Some(self.terminal_theme_light_id.clone());
        settings.follow_app_terminal_theme = self.follow_app_terminal_theme;
        settings.terminal_font_family.clone_from(&self.terminal_font_family);
        settings.terminal_font_size = self.terminal_font_size;
        settings.terminal_settings.font_weight = self.terminal_font_weight;
        settings.custom_terminal_themes = self.custom_theme_store.to_json_values();
    }

    pub fn sync_from_app_settings(&mut self, settings: &AppSettings, cx: &mut Context<Self>) {
        self.theme_mode = match settings.theme.as_str() {
            "light" => ThemeModePreference::Light,
            "dark" => ThemeModePreference::Dark,
            _ => ThemeModePreference::System,
        };
        if !settings.light_ui_theme_id.is_empty() {
            self.light_ui_theme_id = settings.light_ui_theme_id.clone();
        }
        if !settings.dark_ui_theme_id.is_empty() {
            self.dark_ui_theme_id = settings.dark_ui_theme_id.clone();
        }
        self.accent_mode = if settings.accent_mode == "custom" {
            AccentMode::Custom
        } else {
            AccentMode::Theme
        };
        if let Some(ref accent) = settings.custom_accent {
            let record = netcatty_domain::appearance::parse_custom_accent_record(
                &serde_json::Value::String(accent.clone()),
            );
            self.accept_accent_record(record);
        }
        self.window_opacity = clamp_window_opacity(settings.window_opacity);
        self.preferred_opacity = netcatty_domain::appearance::window_opacity::preferred(settings);
        self.window_background_blur = settings.window_background_blur;
        self.follow_app_terminal_theme = settings.follow_app_terminal_theme;
        if !settings.terminal_theme.is_empty() {
            self.terminal_theme_id = settings.terminal_theme.clone();
        }
        self.terminal_theme_dark_id = settings
            .terminal_theme_dark
            .clone()
            .unwrap_or_else(|| TERMINAL_THEME_AUTO.to_string());
        self.terminal_theme_light_id = settings
            .terminal_theme_light
            .clone()
            .unwrap_or_else(|| TERMINAL_THEME_AUTO.to_string());
        if !settings.terminal_font_family.is_empty() {
            self.terminal_font_family = settings.terminal_font_family.clone();
        }
        self.terminal_font_size = settings
            .terminal_font_size
            .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.terminal_font_weight = settings.terminal_settings.font_weight.clamp(100, 900);
        self.terminal_text_options=(&settings.terminal_settings).into();
        netcatty_terminal::WorkspaceFocusStyle::publish(&settings.workspace_focus_style, cx);
        crate::chrome::settings::font_zoom::publish(Some(settings), cx);
        netcatty_terminal::view::DisconnectedNoticeMode::publish(&settings.terminal_settings.disconnected_notice_mode, cx);
        netcatty_terminal::input::KeyboardPreferences::from(&settings.terminal_settings).publish(cx);
        netcatty_terminal::input::MousePreferences::from(&settings.terminal_settings).publish(cx);
        netcatty_terminal::input::PastePreferences::from(&settings.terminal_settings).publish(cx);
        netcatty_terminal::view::PasswordAssistMode::publish((&settings.terminal_settings).password_prompt_assist.as_str(),cx);
        netcatty_terminal::session_title::Mode::parse(&settings.terminal_settings.dynamic_tab_title_mode).publish(cx);
        netcatty_terminal::input::ForcePromptNewLine(settings.terminal_settings.force_prompt_new_line).publish(cx);
        netcatty_terminal::input::ScrollPreferences::from(&settings.terminal_settings).publish(cx);
        netcatty_terminal::view::HiddenTabs::publish(&settings.terminal_settings, cx);
        self.sync_ui_font_family(&settings.ui_font_family_id, cx);
        self.custom_theme_store
            .load_from_json_values(&settings.custom_terminal_themes);
        self.custom_theme_baseline=settings.custom_terminal_themes.clone();
        self.recompute_and_apply(cx);
    }

    pub(crate) fn toggled_opacity(&self) -> f32 {
        if self.window_opacity < 1. { 1. } else { self.preferred_opacity }
    }

    pub fn set_window_opacity(&mut self, opacity: f32, cx: &mut Context<Self>) {
        let clamped = clamp_window_opacity(opacity);
        if (self.window_opacity - clamped).abs() < 1e-4 {
            return;
        }
        if clamped < 1. {
            self.preferred_opacity = clamped;
        }
        self.window_opacity = clamped;
        cx.notify();
    }

    pub fn set_window_background_blur(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.window_background_blur == enabled {
            return;
        }
        self.window_background_blur = enabled;
        cx.notify();
    }

    pub fn set_ui_language(&mut self, lang: &'static str, cx: &mut Context<Self>) {
        self.ui_language = lang;
        cx.set_global(netcatty_ui::i18n::Messages::for_locale(lang));
        cx.refresh_windows();
        cx.notify();
    }

    pub(super) fn sync_ui_font_family(&mut self, value: &str, cx: &App) {
        if self.ui_font_family_id == value {
            return;
        }
        let installed = if value.starts_with("local-") {
            crate::assets::prepare_font_access(cx)();
            cx.text_system().all_font_names()
        } else {
            Vec::new()
        };
        let choice = ui_fonts::resolve(value, &installed);
        self.ui_font_family_id = choice.id;
        self.ui_font_family = choice.name.into();
    }

    pub fn set_ui_font_family(&mut self, value: &str, cx: &mut Context<Self>) {
        self.sync_ui_font_family(value, cx);
        self.recompute_and_apply(cx);
    }

}

/// Atomically persist `CustomThemeStore` into `SettingsRuntime` (`settings.json`).
/// In `#[cfg(test)]` without an explicit `dir`, skips touching the host user's settings directory.
#[cfg(test)]
pub(super) fn persist_custom_themes_to_settings_runtime(
    dir: Option<&std::path::Path>,
    store: &CustomThemeStore,
) -> Result<(), String> {
    let mut rt = match dir {
        Some(d) => crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(d.to_path_buf())
            .map_err(|e| e.to_string())?,
        None => {
            #[cfg(test)]
            {
                return Ok(());
            }
            #[cfg(not(test))]
            {
                crate::runtime::settings_runtime::SettingsRuntime::open_default()
                    .map_err(|e| e.to_string())?
            }
        }
    };
    let json_values = store.to_json_values();
    rt.update_settings(|s| {
        s.custom_terminal_themes = json_values;
    })
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Read persisted `custom_terminal_themes` from `SettingsRuntime` (`settings.json`).
pub fn load_custom_themes_from_settings_runtime(
    dir: Option<&std::path::Path>,
) -> Result<Vec<serde_json::Value>, String> {
    let rt = match dir {
        Some(d) => crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(d.to_path_buf())
            .map_err(|e| e.to_string())?,
        None => crate::runtime::settings_runtime::SettingsRuntime::open_default()
            .map_err(|e| e.to_string())?,
    };
    Ok(rt.settings().custom_terminal_themes.clone())
}

/// Keep all desktop windows on the same system preference while respecting an explicit app mode.
pub(crate) fn watch_desktop_appearance(
    appearance: &Entity<AppearanceStore>,
    window: &gpui_kit::Window,
    _cx: &mut App,
) -> gpui_kit::Subscription {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    appearance.update(_cx, |store, _cx| {
        store.sync_system_mode(resolved_mode_from_window_appearance(window.appearance()), _cx);
    });
    let appearance = appearance.clone();
    window.observe_window_appearance(move |window, cx| {
        appearance.update(cx, |store, cx| {
            store.sync_system_mode(resolved_mode_from_window_appearance(window.appearance()), cx);
            store.refresh_high_contrast(cx);
        });
        window.refresh();
    })
}

pub fn init_appearance(cx: &mut App) -> Entity<AppearanceStore> {
    let system_mode = resolved_mode_from_window_appearance(cx.window_appearance());
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let system_mode = initial_desktop_mode(system_mode);
    let entity = cx.new(|_| {
        let mut store = AppearanceStore::new(system_mode);
        store.plugin_packs.high_contrast = plugin_packs::system_high_contrast();
        store
    });
    let (tokens, font, initial_global) = {
        let store = entity.read(cx);
        (
            store.tokens(),
            store.effective_ui_font_family(),
            terminal_appearance::build_global_terminal_appearance(store, 1),
        )
    };
    apply_theme(&tokens, &font, cx);
    cx.set_global(netcatty_ui::i18n::Messages::for_locale(entity.read(cx).ui_language));
    cx.set_global(AppearanceStoreHandle(entity.clone()));
    cx.set_global(initial_global);
    entity
}
