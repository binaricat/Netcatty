use super::*;

impl CustomThemeStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn load_from_json_values(&mut self, values: &[Value]) {
        self.themes = values
            .iter()
            .filter_map(|v| serde_json::from_value::<TerminalTheme>(v.clone()).ok())
            .map(|mut t| {
                t.is_custom = Some(true);
                t
            })
            .collect();
        self.revision += 1;
    }

    pub fn to_json_values(&self) -> Vec<Value> {
        self.themes
            .iter()
            .filter_map(|t| serde_json::to_value(t).ok())
            .collect()
    }

    pub fn get_custom_themes(&self) -> &[TerminalTheme] {
        &self.themes
    }

    pub fn get_theme_by_id(&self, id: &str) -> Option<&TerminalTheme> {
        self.themes.iter().find(|t| t.id == id)
    }

    /// Return merged `[...builtins, ...custom]` matching `CustomThemeStore.getAllThemes`.
    pub fn get_all_themes(&self, builtins: &[TerminalTheme]) -> Vec<TerminalTheme> {
        let mut all = Vec::with_capacity(builtins.len() + self.themes.len());
        all.extend(builtins.iter().cloned());
        all.extend(self.themes.iter().cloned());
        all
    }

    /// Find a theme by ID across built-ins first, then custom themes (`CustomThemeStore.getThemeById`).
    pub fn find_theme_with_builtins(
        &self,
        builtins: &[TerminalTheme],
        id: &str,
    ) -> Option<TerminalTheme> {
        builtins
            .iter()
            .find(|t| t.id == id)
            .or_else(|| self.themes.iter().find(|t| t.id == id))
            .cloned()
    }

    pub fn add_theme(&mut self, mut theme: TerminalTheme) {
        theme.is_custom = Some(true);
        self.themes.push(theme);
        self.revision += 1;
    }

    pub fn update_theme(&mut self, id: &str, mut updated: TerminalTheme) -> bool {
        updated.is_custom = Some(true);
        if let Some(slot) = self.themes.iter_mut().find(|t| t.id == id) {
            *slot = updated;
            self.revision += 1;
            true
        } else {
            false
        }
    }

    pub fn delete_theme(&mut self, id: &str) -> bool {
        let before = self.themes.len();
        self.themes.retain(|t| t.id != id);
        if self.themes.len() != before {
            self.revision += 1;
            true
        } else {
            false
        }
    }

    pub fn replace_themes(&mut self, themes: Vec<TerminalTheme>) {
        self.themes = themes
            .into_iter()
            .map(|mut t| {
                t.is_custom = Some(true);
                t
            })
            .collect();
        self.revision += 1;
    }
}

// ---------------------------------------------------------------------------
// ActiveChromeTheme (`application/app/activeChromeTheme.ts` + `activeChromeThemeSync.ts`)
// ---------------------------------------------------------------------------

pub fn theme_fingerprint(theme: &TerminalTheme) -> String {
    format!(
        "{}\0{}\0{}\0{}\0{}",
        theme.id,
        theme.theme_type.as_str(),
        theme.colors.background,
        theme.colors.foreground,
        theme.colors.cursor
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveChromeEditorTab {
    pub id: String,
    pub host_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveChromeLogView {
    pub id: String,
    pub theme_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveChromeSession {
    pub id: String,
    pub host_id: String,
}

pub fn is_editor_tab_id(tab_id: &str) -> bool {
    tab_id.starts_with("editor:")
}

pub fn to_editor_tab_id(editor_id: &str) -> String {
    format!("editor:{editor_id}")
}

pub fn from_editor_tab_id(tab_id: &str) -> &str {
    tab_id.strip_prefix("editor:").unwrap_or(tab_id)
}

pub struct ResolveActiveChromeThemeInput<'a> {
    pub accent_mode: AccentModeKind,
    pub active_tab_id: &'a str,
    pub current_terminal_theme: &'a TerminalTheme,
    pub custom_accent: &'a str,
    pub editor_tabs: &'a [ActiveChromeEditorTab],
    pub follow_app_terminal_theme: bool,
    pub host_by_id: &'a HashMap<String, Host>,
    pub log_views: &'a [ActiveChromeLogView],
    pub session_by_id: &'a HashMap<String, ActiveChromeSession>,
    pub theme_by_id: &'a HashMap<String, TerminalTheme>,
    pub workspace_by_id: &'a HashMap<String, Workspace>,
}

pub fn is_active_chrome_theme_resolvable(
    active_tab_id: &str,
    editor_tabs: &[ActiveChromeEditorTab],
    log_views: &[ActiveChromeLogView],
    session_by_id: &HashMap<String, ActiveChromeSession>,
    workspace_by_id: &HashMap<String, Workspace>,
) -> bool {
    if active_tab_id == "vault" || active_tab_id == "sftp" {
        return true;
    }
    if is_editor_tab_id(active_tab_id) {
        let editor_id = from_editor_tab_id(active_tab_id);
        return editor_tabs.iter().any(|tab| tab.id == editor_id);
    }
    if log_views.iter().any(|item| item.id == active_tab_id) {
        return true;
    }
    if workspace_by_id.contains_key(active_tab_id) {
        return true;
    }
    session_by_id.contains_key(active_tab_id)
}

pub(super) fn resolve_workspace_target_session<'a>(
    workspace: &Workspace,
    session_by_id: &'a HashMap<String, ActiveChromeSession>,
) -> Option<&'a ActiveChromeSession> {
    if let Some(focused_id) = workspace.focused_session_id.as_deref() {
        if let Some(session) = session_by_id.get(focused_id) {
            return Some(session);
        }
    }
    for sid in collect_session_ids(&workspace.root) {
        if let Some(session) = session_by_id.get(&sid) {
            return Some(session);
        }
    }
    None
}

pub fn resolve_active_chrome_theme<F>(
    input: &ResolveActiveChromeThemeInput<'_>,
    resolve_session_appearance: Option<F>,
) -> Option<TerminalTheme>
where
    F: Fn(TerminalAppearanceHostScope<'_>) -> ResolvedAppearance,
{
    if input.active_tab_id == "vault" || input.active_tab_id == "sftp" {
        return None;
    }

    let resolve_host_theme = |host_id: &str| -> TerminalTheme {
        if input.follow_app_terminal_theme {
            return apply_custom_accent_to_terminal_theme(
                input.current_terminal_theme,
                input.accent_mode,
                input.custom_accent,
            );
        }
        let host = input.host_by_id.get(host_id);
        if let Some(ref resolver) = resolve_session_appearance {
            let scope = TerminalAppearanceHostScope {
                host,
                is_ephemeral: host.is_none(),
            };
            return resolver(scope).theme;
        }
        let theme_id = resolve_host_terminal_theme_id(host, &input.current_terminal_theme.id);
        let base = input
            .theme_by_id
            .get(&theme_id)
            .unwrap_or(input.current_terminal_theme);
        apply_custom_accent_to_terminal_theme(base, input.accent_mode, input.custom_accent)
    };

    if is_editor_tab_id(input.active_tab_id) {
        let editor_id = from_editor_tab_id(input.active_tab_id);
        let tab = input.editor_tabs.iter().find(|t| t.id == editor_id)?;
        return Some(resolve_host_theme(&tab.host_id));
    }

    if let Some(log_view) = input.log_views.iter().find(|l| l.id == input.active_tab_id) {
        let base = log_view
            .theme_id
            .as_deref()
            .and_then(|id| input.theme_by_id.get(id))
            .unwrap_or(input.current_terminal_theme);
        return Some(apply_custom_accent_to_terminal_theme(
            base,
            input.accent_mode,
            input.custom_accent,
        ));
    }

    if let Some(workspace) = input.workspace_by_id.get(input.active_tab_id) {
        if input.follow_app_terminal_theme {
            return Some(apply_custom_accent_to_terminal_theme(
                input.current_terminal_theme,
                input.accent_mode,
                input.custom_accent,
            ));
        }

        if workspace.view_mode == WorkspaceViewMode::Focus {
            let focused = resolve_workspace_target_session(workspace, input.session_by_id)?;
            return Some(resolve_host_theme(&focused.host_id));
        }

        let sessions: Vec<&ActiveChromeSession> = collect_session_ids(&workspace.root)
            .into_iter()
            .filter_map(|id| input.session_by_id.get(&id))
            .collect();
        if sessions.is_empty() {
            return None;
        }

        let first_theme = resolve_host_theme(&sessions[0].host_id);
        let all_same = sessions
            .iter()
            .all(|s| resolve_host_theme(&s.host_id).id == first_theme.id);
        if all_same {
            return Some(first_theme);
        }

        let focused = resolve_workspace_target_session(workspace, input.session_by_id)?;
        return Some(resolve_host_theme(&focused.host_id));
    }

    let session = input.session_by_id.get(input.active_tab_id)?;
    Some(resolve_host_theme(&session.host_id))
}

/// Surface-refresh trigger tuple mirroring `application/state/useActiveChromeTheme.ts:253-284`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChromeSurfaceTriggers {
    pub theme: AppThemePreference,
    pub resolved_theme: TerminalThemeType,
    pub light_ui_theme_id: String,
    pub dark_ui_theme_id: String,
    pub accent_mode: AccentModeKind,
    pub custom_accent: String,
    pub plugin_theme_revision: u64,
}

/// Effect emitted by `ActiveChromeThemeCoordinator` when syncing active chrome theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveChromeThemeEffect {
    Noop,
    ApplyTerminalChrome {
        theme: TerminalTheme,
        fingerprint: String,
        native_theme_source: &'static str,
        top_tabs_vars: BTreeMap<&'static str, String>,
    },
    RestoreAppTheme,
}

/// Stateful coordinator porting `application/state/activeChromeThemeSync.ts` and
/// `application/state/useActiveChromeTheme.ts` (fingerprint short-circuit, plugin theme
/// suppression, tab coalescing, instant switch, and cleanup).
#[derive(Debug, Clone, Default)]
pub struct ActiveChromeThemeCoordinator {
    pub(super) applied_fingerprint: Option<String>,
    pub(super) pending_tab_id: Option<String>,
    pub(super) prev_triggers: Option<ChromeSurfaceTriggers>,
    pub top_tabs_store: super::super::tokens::TopTabsChromeThemeStore,
    pub css_cache: super::super::tokens::ChromeThemeCssCache,
}

impl ActiveChromeThemeCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn applied_fingerprint(&self) -> Option<&str> {
        self.applied_fingerprint.as_deref()
    }

    /// Coalesce rapid tab switches (mirroring `notifyActiveChromeThemeForTab`).
    pub fn notify_tab_switch(&mut self, active_tab_id: impl Into<String>) {
        self.pending_tab_id = Some(active_tab_id.into());
    }

    pub fn take_pending_tab_id(&mut self) -> Option<String> {
        self.pending_tab_id.take()
    }

    /// Apply chrome theme for `active_tab_id` matching `applyChromeThemeForTab` + `syncActiveChromeTheme`.
    pub fn sync_for_tab<F>(
        &mut self,
        input: &ResolveActiveChromeThemeInput<'_>,
        resolve_session_appearance: Option<F>,
        plugin_theme_active: bool,
        app_theme_pref: AppThemePreference,
        triggers: Option<&ChromeSurfaceTriggers>,
    ) -> ActiveChromeThemeEffect
    where
        F: Fn(TerminalAppearanceHostScope<'_>) -> ResolvedAppearance,
    {
        if input.active_tab_id == "vault" || input.active_tab_id == "sftp" {
            self.top_tabs_store.clear();
        }
        if !is_active_chrome_theme_resolvable(
            input.active_tab_id,
            input.editor_tabs,
            input.log_views,
            input.session_by_id,
            input.workspace_by_id,
        ) {
            return ActiveChromeThemeEffect::Noop;
        }
        let resolved = if plugin_theme_active {
            None
        } else {
            resolve_active_chrome_theme(input, resolve_session_appearance)
        };
        let refresh_surfaces = match (triggers, &self.prev_triggers) {
            (Some(next), Some(prev)) => next != prev,
            (Some(_), None) => false,
            (None, _) => false,
        };
        if let Some(t) = triggers {
            self.prev_triggers = Some(t.clone());
        }
        self.sync_active_chrome_theme(resolved, app_theme_pref, refresh_surfaces)
    }

    pub fn sync_active_chrome_theme(
        &mut self,
        active_theme: Option<TerminalTheme>,
        app_theme_pref: AppThemePreference,
        refresh_surfaces: bool,
    ) -> ActiveChromeThemeEffect {
        let next_fp = active_theme.as_ref().map(theme_fingerprint);
        if next_fp == self.applied_fingerprint && !(active_theme.is_some() && refresh_surfaces) {
            return ActiveChromeThemeEffect::Noop;
        }

        if let Some(theme) = active_theme {
            let fp = next_fp.unwrap();
            let _ = self.css_cache.get_or_build(&theme);
            self.top_tabs_store.apply(&theme);
            self.applied_fingerprint = Some(fp.clone());
            // Preserve "system" when app theme is System so OS preference events stay live.
            let native_theme_source = if app_theme_pref == AppThemePreference::System {
                "system"
            } else {
                theme.theme_type.as_str()
            };
            return ActiveChromeThemeEffect::ApplyTerminalChrome {
                top_tabs_vars: self.top_tabs_store.vars.clone(),
                theme,
                fingerprint: fp,
                native_theme_source,
            };
        }

        self.top_tabs_store.clear();
        self.applied_fingerprint = None;
        ActiveChromeThemeEffect::RestoreAppTheme
    }

    pub fn cleanup(&mut self) -> ActiveChromeThemeEffect {
        self.top_tabs_store.clear();
        self.applied_fingerprint = None;
        self.pending_tab_id = None;
        ActiveChromeThemeEffect::RestoreAppTheme
    }
}

/// Scoped top-tabs theme ID resolver (`components/terminalTopTabsTheme.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopTabsSidePanelTab {
    Sftp,
    Scripts,
    History,
    Theme,
    Ai,
}

pub fn get_scoped_top_tabs_theme_id<F>(
    active_side_panel_tab: Option<TopTabsSidePanelTab>,
    active_theme_preview_id: Option<&str>,
    active_workspace: Option<&Workspace>,
    follow_app_terminal_theme: bool,
    is_visible: bool,
    preview_target_session_id: Option<&str>,
    previewed_or_visible_theme_id: &str,
    resolve_session_theme_id: F,
) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    if active_side_panel_tab == Some(TopTabsSidePanelTab::Theme) {
        if preview_target_session_id.is_some() {
            if let Some(preview_id) = active_theme_preview_id.filter(|s| !s.is_empty()) {
                return Some(preview_id.to_string());
            }
        }
    }

    if !is_visible || follow_app_terminal_theme {
        return None;
    }

    let Some(workspace) = active_workspace else {
        return Some(previewed_or_visible_theme_id.to_string());
    };

    if workspace.view_mode == WorkspaceViewMode::Focus {
        return None;
    }

    let session_ids = collect_session_ids(&workspace.root);
    if session_ids.len() < 2 {
        return None;
    }

    let mut first_theme_id: Option<String> = None;
    for sid in session_ids {
        let Some(theme_id) = resolve_session_theme_id(&sid) else {
            continue;
        };
        match &first_theme_id {
            None => first_theme_id = Some(theme_id),
            Some(first) if *first != theme_id => {
                return Some(previewed_or_visible_theme_id.to_string());
            }
            Some(_) => {}
        }
    }

    None
}

// ---------------------------------------------------------------------------
// TerminalThemeScheduler (`components/terminal/terminalThemeScheduler.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct TerminalThemeScheduler {
    pub(super) pending_by_session: BTreeMap<String, TerminalTheme>,
    pub(super) flush_scheduled: bool,
}

impl TerminalThemeScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn schedule(&mut self, session_id: impl Into<String>, theme: TerminalTheme) {
        self.pending_by_session.insert(session_id.into(), theme);
        self.flush_scheduled = true;
    }

    pub fn cancel(&mut self, session_id: &str) {
        self.pending_by_session.remove(session_id);
    }

    pub fn is_flush_scheduled(&self) -> bool {
        self.flush_scheduled
    }

    pub fn pending_count(&self) -> usize {
        self.pending_by_session.len()
    }

    /// Flush all queued theme updates immediately (mirroring microtask flush, never waiting for idle).
    pub fn flush<F>(&mut self, mut apply: F)
    where
        F: FnMut(&str, &TerminalTheme),
    {
        self.flush_scheduled = false;
        let entries: Vec<(String, TerminalTheme)> =
            std::mem::take(&mut self.pending_by_session).into_iter().collect();
        for (session_id, theme) in entries {
            apply(&session_id, &theme);
        }
    }

    pub fn reset(&mut self) {
        self.pending_by_session.clear();
        self.flush_scheduled = false;
    }
}

// ---------------------------------------------------------------------------
// .itermcolors XML parser (`infrastructure/parsers/itermcolorsParser.ts`)
// ---------------------------------------------------------------------------

pub(super) fn float_to_hex(value: f64) -> String {
    let clamped = value.clamp(0.0, 1.0);
    let byte = (clamped * 255.0).round() as u8;
    format!("{byte:02x}")
}

pub(super) fn is_dark_background_hex(hex: &str) -> bool {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    if h.len() < 6 {
        return true;
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0) as f64 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0) as f64 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0) as f64 / 255.0;
    (0.2126 * r + 0.7152 * g + 0.0722 * b) < 0.5
}

pub(super) fn parse_iterm_color_dict(dict: roxmltree::Node<'_, '_>) -> Option<String> {
    let mut components = [0.; 3];
    let mut found = 0usize;
    for key in dict.children().filter(|n| n.has_tag_name("key")) {
        let Some(label) = key.text() else { continue };
        let Some(channel) = (match label.trim() {
            "Red Component" => Some(0),
            "Green Component" => Some(1),
            "Blue Component" => Some(2),
            _ => None,
        }) else {
            continue;
        };
        let Some(value) = key.next_sibling_element() else {
            continue;
        };
        // A plist real is read with parseFloat by the Electron importer.
        static NUMBER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"^[+-]?(?:Infinity|(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)",
            )
            .unwrap()
        });
        let text = value.text().unwrap_or("0");
        let Some(raw) = NUMBER
            .find(text.trim_start())
            .and_then(|prefix| prefix.as_str().parse::<f64>().ok())
        else {
            continue;
        };
        components[channel] = match value.tag_name().name() {
            "real" => raw,
            "integer" => raw / 255.,
            _ => continue,
        };
        found += 1;
    }
    (found >= 3).then(|| {
        format!(
            "#{}{}{}",
            float_to_hex(components[0]),
            float_to_hex(components[1]),
            float_to_hex(components[2])
        )
    })
}

/// Parse an `.itermcolors` Apple Plist XML string into a `TerminalTheme`
/// (`infrastructure/parsers/itermcolorsParser.ts:parseItermcolors`).
pub fn parse_itermcolors(xml: &str, name: &str) -> Option<TerminalTheme> {
    // Apple's exported plist includes a DOCTYPE. roxmltree does not fetch external DTDs.
    let document=roxmltree::Document::parse_with_options(xml,roxmltree::ParsingOptions{allow_dtd:true,..Default::default()}).ok()?;
    let root=document.root_element();
    if !root.has_tag_name("plist"){return None}
    let dict=root.children().find(|n|n.has_tag_name("dict"))?;
    let mut map=HashMap::new();
    for name in dict.children().filter(|n|n.has_tag_name("key")){
        let Some(key)=name.text().map(str::trim) else{continue};
        if let Some(color)=name.next_sibling_element().filter(|n|n.has_tag_name("dict")){
            let field = match key {
                "Ansi 0 Color" => Some("black"),
                "Ansi 1 Color" => Some("red"),
                "Ansi 2 Color" => Some("green"),
                "Ansi 3 Color" => Some("yellow"),
                "Ansi 4 Color" => Some("blue"),
                "Ansi 5 Color" => Some("magenta"),
                "Ansi 6 Color" => Some("cyan"),
                "Ansi 7 Color" => Some("white"),
                "Ansi 8 Color" => Some("brightBlack"),
                "Ansi 9 Color" => Some("brightRed"),
                "Ansi 10 Color" => Some("brightGreen"),
                "Ansi 11 Color" => Some("brightYellow"),
                "Ansi 12 Color" => Some("brightBlue"),
                "Ansi 13 Color" => Some("brightMagenta"),
                "Ansi 14 Color" => Some("brightCyan"),
                "Ansi 15 Color" => Some("brightWhite"),
                "Background Color" => Some("background"),
                "Foreground Color" => Some("foreground"),
                "Bold Color" => Some("foregroundIntense"),
                "Cursor Color" => Some("cursor"),
                "Selection Color" => Some("selection"),
                _ => None,
            };
            if let Some(field) = field {
                if let Some(hex) = parse_iterm_color_dict(color) {
                    map.insert(field, hex);
                }
            }
        }
    }

    let background = map.remove("background")?;
    let foreground = map.remove("foreground")?;
    let is_dark = is_dark_background_hex(&background);
    let default_selection = if is_dark { "#264f78" } else { "#add6ff" };

    let colors = TerminalThemeColors {
        background: background.clone(),
        foreground: foreground.clone(),
        foreground_intense: map.remove("foregroundIntense"),
        cursor: map.remove("cursor").unwrap_or_else(|| foreground.clone()),
        selection: map
            .remove("selection")
            .unwrap_or_else(|| default_selection.to_string()),
        black: map.remove("black").unwrap_or_else(|| "#000000".to_string()),
        red: map.remove("red").unwrap_or_else(|| "#cc0000".to_string()),
        green: map.remove("green").unwrap_or_else(|| "#00cc00".to_string()),
        yellow: map.remove("yellow").unwrap_or_else(|| "#cccc00".to_string()),
        blue: map.remove("blue").unwrap_or_else(|| "#0000cc".to_string()),
        magenta: map.remove("magenta").unwrap_or_else(|| "#cc00cc".to_string()),
        cyan: map.remove("cyan").unwrap_or_else(|| "#00cccc".to_string()),
        white: map.remove("white").unwrap_or_else(|| "#cccccc".to_string()),
        bright_black: map
            .remove("brightBlack")
            .unwrap_or_else(|| "#666666".to_string()),
        bright_red: map
            .remove("brightRed")
            .unwrap_or_else(|| "#ff0000".to_string()),
        bright_green: map
            .remove("brightGreen")
            .unwrap_or_else(|| "#00ff00".to_string()),
        bright_yellow: map
            .remove("brightYellow")
            .unwrap_or_else(|| "#ffff00".to_string()),
        bright_blue: map
            .remove("brightBlue")
            .unwrap_or_else(|| "#0000ff".to_string()),
        bright_magenta: map
            .remove("brightMagenta")
            .unwrap_or_else(|| "#ff00ff".to_string()),
        bright_cyan: map
            .remove("brightCyan")
            .unwrap_or_else(|| "#00ffff".to_string()),
        bright_white: map
            .remove("brightWhite")
            .unwrap_or_else(|| "#ffffff".to_string()),
    };

    let slug: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let timestamp = chrono::Utc::now().timestamp_millis();
    let id = format!("custom-{slug}-{timestamp}");

    Some(TerminalTheme {
        id,
        name: name.to_string(),
        theme_type: TerminalThemeType::from_is_dark(is_dark),
        is_custom: Some(true),
        colors,
    })
}
