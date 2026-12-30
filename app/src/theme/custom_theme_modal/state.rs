use super::*;

/// Validate partial hex text while typing (`CustomThemeEditor.tsx:74`: `/^#[0-9a-fA-F]{0,6}$/`).
pub fn is_partial_hex_color_input(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix('#') else {
        return false;
    };
    rest.len() <= 6 && rest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Normalized hex input helper matching `CustomThemeEditor.tsx:72-84`.
/// Returns `Some("#rrggbb")` only for complete `#rgb` or `#rrggbb` inputs.
pub fn normalize_hex_color_input(raw: &str) -> Option<String> {
    let hex = raw.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let b = hex.as_bytes();
            let expanded = format!(
                "#{}{}{}{}{}{}",
                b[0] as char,
                b[0] as char,
                b[1] as char,
                b[1] as char,
                b[2] as char,
                b[2] as char
            );
            Some(expanded)
        }
        6 => Some(raw.to_owned()),
        _ => None,
    }
}

/// Color field key in `TerminalThemeColors` (`CustomThemeEditor.tsx:20-52`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeColorField {
    Background,
    Foreground,
    ForegroundIntense,
    Cursor,
    Selection,
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
}

impl ThemeColorField {
    pub const GENERAL: &'static [Self] = &[
        Self::Background,
        Self::Foreground,
        Self::ForegroundIntense,
        Self::Cursor,
        Self::Selection,
    ];
    pub const NORMAL: &'static [Self] = &[
        Self::Black,
        Self::Red,
        Self::Green,
        Self::Yellow,
        Self::Blue,
        Self::Magenta,
        Self::Cyan,
        Self::White,
    ];
    pub const BRIGHT: &'static [Self] = &[
        Self::BrightBlack,
        Self::BrightRed,
        Self::BrightGreen,
        Self::BrightYellow,
        Self::BrightBlue,
        Self::BrightMagenta,
        Self::BrightCyan,
        Self::BrightWhite,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Background => "Background",
            Self::Foreground => "Foreground",
            Self::ForegroundIntense => "Bold / Intense",
            Self::Cursor => "Cursor",
            Self::Selection => "Selection",
            Self::Black => "Black",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Yellow => "Yellow",
            Self::Blue => "Blue",
            Self::Magenta => "Magenta",
            Self::Cyan => "Cyan",
            Self::White => "White",
            Self::BrightBlack => "Bright Black",
            Self::BrightRed => "Bright Red",
            Self::BrightGreen => "Bright Green",
            Self::BrightYellow => "Bright Yellow",
            Self::BrightBlue => "Bright Blue",
            Self::BrightMagenta => "Bright Magenta",
            Self::BrightCyan => "Bright Cyan",
            Self::BrightWhite => "Bright White",
        }
    }

    pub fn localized_label(self,m:netcatty_ui::i18n::Messages)->&'static str{m.text(match self{
           Self::Background=> "terminal.customTheme.color.background",
           Self::Foreground=> "terminal.customTheme.color.foreground",
           Self::ForegroundIntense=> "terminal.customTheme.color.foregroundIntense",
           Self::Cursor=> "terminal.customTheme.color.cursor",
           Self::Selection=> "terminal.customTheme.color.selection",
           Self::Black=> "terminal.customTheme.color.black",
           Self::Red=> "terminal.customTheme.color.red",
           Self::Green=> "terminal.customTheme.color.green",
           Self::Yellow=> "terminal.customTheme.color.yellow",
           Self::Blue=> "terminal.customTheme.color.blue",
           Self::Magenta=> "terminal.customTheme.color.magenta",
           Self::Cyan=> "terminal.customTheme.color.cyan",
           Self::White=> "terminal.customTheme.color.white",
           Self::BrightBlack=> "terminal.customTheme.color.brightBlack",
           Self::BrightRed=> "terminal.customTheme.color.brightRed",
           Self::BrightGreen=> "terminal.customTheme.color.brightGreen",
           Self::BrightYellow=> "terminal.customTheme.color.brightYellow",
           Self::BrightBlue=> "terminal.customTheme.color.brightBlue",
           Self::BrightMagenta=> "terminal.customTheme.color.brightMagenta",
           Self::BrightCyan=> "terminal.customTheme.color.brightCyan",
           Self::BrightWhite=> "terminal.customTheme.color.brightWhite",
    })}
    pub fn read_from(self, theme: &DomainTerminalTheme) -> String {
        let c = &theme.colors;
        match self {
            Self::Background => c.background.clone(),
            Self::Foreground => c.foreground.clone(),
            Self::ForegroundIntense => c
                .foreground_intense
                .clone()
                .unwrap_or_else(|| c.foreground.clone()),
            Self::Cursor => c.cursor.clone(),
            Self::Selection => c.selection.clone(),
            Self::Black => c.black.clone(),
            Self::Red => c.red.clone(),
            Self::Green => c.green.clone(),
            Self::Yellow => c.yellow.clone(),
            Self::Blue => c.blue.clone(),
            Self::Magenta => c.magenta.clone(),
            Self::Cyan => c.cyan.clone(),
            Self::White => c.white.clone(),
            Self::BrightBlack => c.bright_black.clone(),
            Self::BrightRed => c.bright_red.clone(),
            Self::BrightGreen => c.bright_green.clone(),
            Self::BrightYellow => c.bright_yellow.clone(),
            Self::BrightBlue => c.bright_blue.clone(),
            Self::BrightMagenta => c.bright_magenta.clone(),
            Self::BrightCyan => c.bright_cyan.clone(),
            Self::BrightWhite => c.bright_white.clone(),
        }
    }

    pub fn write_to(self, theme: &mut DomainTerminalTheme, value: Option<String>) {
        let c = &mut theme.colors;
        match self {
            Self::ForegroundIntense => c.foreground_intense = value,
            _ => {
                let Some(v) = value else {
                    return;
                };
                match self {
                    Self::Background => c.background = v,
                    Self::Foreground => c.foreground = v,
                    Self::Cursor => c.cursor = v,
                    Self::Selection => c.selection = v,
                    Self::Black => c.black = v,
                    Self::Red => c.red = v,
                    Self::Green => c.green = v,
                    Self::Yellow => c.yellow = v,
                    Self::Blue => c.blue = v,
                    Self::Magenta => c.magenta = v,
                    Self::Cyan => c.cyan = v,
                    Self::White => c.white = v,
                    Self::BrightBlack => c.bright_black = v,
                    Self::BrightRed => c.bright_red = v,
                    Self::BrightGreen => c.bright_green = v,
                    Self::BrightYellow => c.bright_yellow = v,
                    Self::BrightBlue => c.bright_blue = v,
                    Self::BrightMagenta => c.bright_magenta = v,
                    Self::BrightCyan => c.bright_cyan = v,
                    Self::BrightWhite => c.bright_white = v,
                    Self::ForegroundIntense => unreachable!(),
                }
            }
        }
    }
}

/// Interactive state for `CustomThemeEditor` / `CustomThemeModal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomThemeModalState {
    pub open: bool,
    pub is_new: bool,
    pub original_theme: DomainTerminalTheme,
    pub editing_theme: DomainTerminalTheme,
    pub error: Option<String>,
}

impl CustomThemeModalState {
    pub fn open_new_from_base(base: &DomainTerminalTheme, now_ms: i64) -> Self {
        let mut theme = base.clone();
        theme.id = format!("custom-{now_ms}");
        theme.name = format!("{} (Custom)", base.name);
        theme.is_custom = Some(true);
        Self {
            open: true,
            is_new: true,
            original_theme:theme.clone(),
            editing_theme: theme,
            error:None,
        }
    }

    pub fn open_edit(theme: &DomainTerminalTheme) -> Self {
        let mut copy = theme.clone();
        copy.is_custom = Some(true);
        Self {
            open: true,
            is_new: false,
            original_theme:copy.clone(),
            editing_theme: copy,
            error:None,
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Capture-phase Escape handler (`CustomThemeModal.tsx:133-144`):
    /// skips when App Lock overlay is active; otherwise cancels modal.
    pub fn handle_escape(&mut self, app_lock_active: bool) -> bool {
        if !self.open || app_lock_active {
            return false;
        }
        self.close();
        true
    }

    pub fn update_name(&mut self, name: impl Into<String>) {
        self.editing_theme.name = name.into();
    }

    /// Toggle `foregroundIntense` Switch (`CustomThemeEditor.tsx:163-166`).
    pub fn set_foreground_intense_enabled(&mut self, enabled: bool) {
        if enabled {
            self.editing_theme.colors.foreground_intense =
                Some(self.editing_theme.colors.foreground.clone());
        } else {
            self.editing_theme.colors.foreground_intense = None;
        }
    }

    pub fn set_color(&mut self, field: ThemeColorField, hex: &str) -> bool {
        let Some(normalized) = normalize_hex_color_input(hex) else {
            return false;
        };
        field.write_to(&mut self.editing_theme, Some(normalized));
        true
    }

    pub fn toggle_type(&mut self) {
        self.editing_theme.theme_type = match self.editing_theme.theme_type {
            TerminalThemeType::Dark => TerminalThemeType::Light,
            TerminalThemeType::Light => TerminalThemeType::Dark,
        };
    }


}

/// Active tab inside `ThemeCustomizeModal` (`ThemeCustomizeModal.tsx:27`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeCustomizeTab {
    #[default]
    Theme,
    Font,
    Custom,
}

/// Full state for `ThemeCustomizeModal` with original values snapshot for Cancel revert
/// and draft custom themes diffing on Save (`ThemeCustomizeModal.tsx:296-521`).
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeCustomizeModalState {
    pub open: bool,
    pub active_tab: ThemeCustomizeTab,
    pub selected_theme_id: String,
    pub selected_font_id: String,
    pub font_size: f32,
    pub original_theme_id: Option<String>,
    pub display_theme_id: Option<String>,
    pub original_font_id: String,
    pub original_font_size: f32,
    pub inherited_font_family:bool,
    pub inherited_font_size:bool,
    pub original_custom_themes: Vec<DomainTerminalTheme>,
    pub draft_custom_themes: Vec<DomainTerminalTheme>,
    pub child_editor: Option<CustomThemeModalState>,
}

/// Result of `ThemeCustomizeModalState::cancel_and_revert()` (`ThemeCustomizeModal.tsx:495-506`).
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeCustomizeRevert {
    pub theme_id: Option<String>,
    pub font_id: String,
    pub font_size: f32,
}

impl ThemeCustomizeModalState {
    pub fn open_with(
        current_theme_id: Option<String>,
        display_theme_id: Option<String>,
        current_font_id: String,
        current_font_size: f32,
        custom_themes: Vec<DomainTerminalTheme>,
    ) -> Self {
        let resolved = current_theme_id
            .clone()
            .or_else(|| display_theme_id.clone())
            .unwrap_or_else(|| all_themes()[0].id.clone());
        let cloned: Vec<DomainTerminalTheme> = custom_themes
            .into_iter()
            .map(|mut t| {
                t.is_custom = Some(true);
                t
            })
            .collect();
        Self {
            open: true,
            active_tab: ThemeCustomizeTab::Theme,
            selected_theme_id: resolved,
            selected_font_id: current_font_id.clone(),
            font_size: current_font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
            original_theme_id: current_theme_id,
            display_theme_id,
            original_font_id: current_font_id,
            original_font_size: current_font_size,
            inherited_font_family:false,
            inherited_font_size:false,
            original_custom_themes: cloned.clone(),
            draft_custom_themes: cloned,
            child_editor: None,
        }
    }

    pub fn apply_child_action(&mut self, action: CustomThemeModalAction) -> Option<(String, bool)> {
        let editor = self.child_editor.as_mut()?;
        match action {
            CustomThemeModalAction::UpdateName(name) => editor.update_name(name),
            CustomThemeModalAction::ToggleType => editor.toggle_type(),
            CustomThemeModalAction::ToggleForegroundIntense(enabled) => {
                editor.set_foreground_intense_enabled(enabled)
            }
            CustomThemeModalAction::PickColor(field, value) => {
                editor.set_color(field, &value);
            }
            CustomThemeModalAction::Cancel => self.child_editor = None,
            CustomThemeModalAction::Delete(id) => {
                let (id, reset) = self.delete_draft_theme(&id);
                return id.map(|id| (id, reset));
            }
            CustomThemeModalAction::Save => {
                let theme = editor.editing_theme.clone();
                let id = theme.id.clone();
                let select = editor.is_new || self.selected_theme_id == id;
                if editor.is_new {
                    self.draft_custom_themes.push(theme)
                } else if let Some(entry) = self.draft_custom_themes.iter_mut().find(|t| t.id == id)
                {
                    *entry = theme;
                }
                self.child_editor = None;
                if select {
                    self.selected_theme_id = id.clone();
                    return Some((id, false));
                }
            }
        }
        None
    }

    pub fn select_theme(&mut self, theme_id: impl Into<String>) {
        self.selected_theme_id = theme_id.into();
        self.child_editor = None;
    }

    pub fn step_font_size(&mut self, delta: f32) -> f32 {
        self.font_size = (self.font_size + delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.font_size
    }

    /// Import an `.itermcolors` XML string into `draft_custom_themes`, select it,
    /// and switch to the Theme tab (`ThemeCustomizeModal.tsx:407-432`).
    pub fn import_itermcolors_xml(&mut self, xml: &str, name: &str) -> Option<String> {
        let mut parsed = parse_itermcolors(xml, name)?;
        parsed.is_custom = Some(true);
        let base_id = parsed.id.clone();
        if self.draft_custom_themes.iter().any(|t| t.id == parsed.id) {
            let mut suffix = 2usize;
            while self
                .draft_custom_themes
                .iter()
                .any(|t| t.id == format!("{base_id}-{suffix}"))
            {
                suffix += 1;
            }
            parsed.id = format!("{base_id}-{suffix}");
        }
        let id = parsed.id.clone();
        self.draft_custom_themes.push(parsed);
        self.selected_theme_id = id.clone();
        self.active_tab = ThemeCustomizeTab::Theme;
        Some(id)
    }

    /// Delete a draft custom theme with exact fallback selection (`ThemeCustomizeModal.tsx:449-465`).
    /// Returns `(fallback_theme_id, should_reset_to_inherited)`.
    pub fn delete_draft_theme(&mut self, theme_id: &str) -> (Option<String>, bool) {
        self.draft_custom_themes.retain(|t| t.id != theme_id);
        self.child_editor = None;
        if self.selected_theme_id != theme_id {
            return (None, false);
        }
        let orig = self.original_theme_id.as_deref();
        let disp = self.display_theme_id.as_deref();
        let fallback = if let Some(o) = orig.filter(|o| *o != theme_id) {
            o.to_string()
        } else if let Some(d) = disp.filter(|d| *d != theme_id) {
            d.to_string()
        } else {
            user_visible_themes()[0].id.clone()
        };
        let should_reset = orig.is_none() && disp.is_some_and(|d| d != theme_id);
        self.selected_theme_id = fallback.clone();
        (Some(fallback), should_reset)
    }

    /// Handle Escape key (`ThemeCustomizeModal.tsx:509-516` & `CustomThemeModal.tsx:133-144`):
    /// if child editor is open, closes ONLY child editor; otherwise cancels & reverts parent modal.
    pub fn handle_escape(&mut self) -> Option<ThemeCustomizeRevert> {
        if let Some(ref mut child) = self.child_editor {
            if child.open {
                child.close();
                self.child_editor = None;
                return None;
            }
        }
        Some(self.cancel_and_revert())
    }

    pub fn cancel_and_revert(&mut self) -> ThemeCustomizeRevert {
        self.open = false;
        self.child_editor = None;
        self.draft_custom_themes = self.original_custom_themes.clone();
        self.font_size = self.original_font_size;
        self.selected_font_id = self.original_font_id.clone();
        ThemeCustomizeRevert {
            theme_id: self.original_theme_id.clone(),
            font_id: self.original_font_id.clone(),
            font_size: self.original_font_size,
        }
    }

    pub fn current_preview_theme(&self) -> DomainTerminalTheme {
        if let Some(ref child) = self.child_editor {
            if child.open {
                return child.editing_theme.clone();
            }
        }
        if let Some(builtin) = theme_by_id(&self.selected_theme_id) {
            return renderer_to_domain_theme(&builtin);
        }
        if let Some(custom) = self
            .draft_custom_themes
            .iter()
            .find(|t| t.id == self.selected_theme_id)
        {
            return custom.clone();
        }
        renderer_to_domain_theme(&all_themes()[0])
    }
}

