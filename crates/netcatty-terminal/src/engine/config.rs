use super::*;

/// Cursor rendering shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CursorShape {
    #[default]
    Block,
    Bar,
    Underline,
}

impl CursorShape {
    pub fn parse(value:&str) -> Self {
        match value { "underline"=>Self::Underline, "bar"=>Self::Bar, _=>Self::Block }
    }
    pub(super) fn vt(self)->vte::ansi::CursorShape {
        match self { Self::Underline=>vte::ansi::CursorShape::Underline,Self::Bar=>vte::ansi::CursorShape::Beam,Self::Block=>vte::ansi::CursorShape::Block }
    }
}

/// Multi-line snippet / compose run mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MultiLineRunMode {
    #[default]
    Paste,
    LineDelay,
}

/// OSC 52 clipboard access policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Osc52Policy {
    Off,
    #[default]
    WriteOnly,
    ReadWrite,
    Prompt,
}

impl Osc52Policy {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Self::Off,
            "read-write" | "readwrite" => Self::ReadWrite,
            "prompt" => Self::Prompt,
            _ => Self::WriteOnly,
        }
    }
}

/// OSC 9/777/99 notification mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum OscNotificationMode {
    Off,
    Unfocused,
    #[default]
    Always,
}

impl OscNotificationMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Self::Off,
            "unfocused" => Self::Unfocused,
            _ => Self::Always,
        }
    }
}

/// Modifier required to click hyperlinks in the terminal canvas (`TerminalSettings.linkModifier`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LinkModifier {
    #[default]
    None,
    Ctrl,
    Alt,
    Meta,
}

impl LinkModifier {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Self::None,
            "ctrl" | "control" => Self::Ctrl,
            "alt" | "option" => Self::Alt,
            _ => Self::Meta,
        }
    }

    pub fn matches_modifiers(self, mods: gpui_kit::Modifiers) -> bool {
        match self {
            Self::None => true,
            Self::Ctrl => mods.control,
            Self::Alt => mods.alt,
            Self::Meta => mods.platform,
        }
    }
}

/// Primary title mode for the terminal host info bar (`TerminalSettings.hostInfoBarTitleMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HostInfoBarTitleMode {
    #[default]
    Address,
    Label,
}

impl HostInfoBarTitleMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "label" => Self::Label,
            _ => Self::Address,
        }
    }
}

fn default_font_smoothing()->bool{true}
fn default_enabled() -> bool { true }

fn default_stats_interval() -> u32 { 5 }

/// Configuration for a `TerminalEngine` / `TerminalView`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalConfig {
    /// Device-local preference key, never part of exported terminal settings.
    #[serde(skip)]
    pub encoding_preference_key: Option<String>,
    #[serde(default)]
    pub inline_images: netcatty_domain::terminal_images::ImageOptions,
    pub scrollback: usize,
    pub font_family: String,
    pub cjk_font_family: String,
    pub nerd_font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_weight_bold: u16,
    pub font_ligatures: bool,
    #[serde(default="default_font_smoothing")]
    pub font_smoothing:bool,
    pub line_padding: f32,
    pub minimum_contrast:u8,
    pub draw_bold_in_bright_colors: bool,
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    pub cursor_bar_width: f32,
    pub highlight_cursor_line: bool,
    pub alt_as_meta: bool,
    pub shift_enter: Option<String>,
    pub shift_enter_force_text: bool,
    pub option_arrow_word_jump: bool,
    pub kitty_keyboard_protocol: bool,
    pub copy_on_select: bool,
    pub normalize_text_on_copy: bool,
    pub disable_bracketed_paste: bool,
    pub confirm_before_multiline_paste: bool,
    pub multiline_paste_min_lines: usize,
    pub scroll_on_input: bool,
    pub scroll_on_output: bool,
    pub scroll_on_key_press: bool,
    pub smooth_scrolling: bool,
    pub scroll_on_paste: bool,
    /// Per regression #2381: MUST default to `false` so non-zero exit output stays readable.
    pub auto_close_on_exit: bool,
    pub show_host_info_bar: bool,
    #[serde(default)]
    pub host_info_bar_title_mode: HostInfoBarTitleMode,
    pub show_server_stats: bool,
    #[serde(default = "default_stats_interval")]
    pub server_stats_refresh_interval: u32,
    pub show_line_timestamps: bool,
    pub show_context_menu_over_fullscreen_apps: bool,
    pub word_separators: String,
    pub osc52_clipboard: Osc52Policy,
    pub osc_notifications: OscNotificationMode,
    pub keyword_highlight_enabled: bool,
    #[serde(default)]
    pub link_modifier: LinkModifier,
    #[serde(default = "default_enabled")]
    pub link_browser_internal: bool,
    #[serde(default = "default_enabled")]
    pub context_chips_enabled: bool,
}

impl TerminalConfig {
    pub(super) fn scrolls_for_input(&self, bytes: &[u8]) -> bool {
        if bytes == [3] {
            return self.scroll_on_input || self.scroll_on_key_press;
        }
        if !bytes.contains(&0x1b) && bytes.iter().any(|b| *b >= 0x20 && *b != 0x7f) {
            self.scroll_on_input
        } else {
            self.scroll_on_key_press
        }
    }
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            encoding_preference_key: None,
            inline_images: Default::default(),
            scrollback: 3_000,
            font_family: "JetBrains Mono".to_string(),
            cjk_font_family: "Sarasa Mono SC".to_string(),
            nerd_font_family: "Symbols Nerd Font Mono".to_string(),
            font_size: 13.0,
            font_weight: 400,
            font_weight_bold: 700,
            font_ligatures: true,
            font_smoothing:true,
            line_padding: 0.0,
            minimum_contrast:1,
            draw_bold_in_bright_colors: true,
            cursor_shape: CursorShape::Block,
            cursor_blink: true,
            cursor_bar_width: 2.0,
            highlight_cursor_line: false,
            alt_as_meta: false,
            option_arrow_word_jump: false,
            shift_enter_force_text: false,
            shift_enter:Some("\x1b\r".to_owned()),
            kitty_keyboard_protocol: false,
            copy_on_select: false,
            normalize_text_on_copy: true,
            disable_bracketed_paste: false,
            confirm_before_multiline_paste: false,
            multiline_paste_min_lines: crate::input::MULTILINE_PASTE_CONFIRM_MIN_LINES_DEFAULT,
            scroll_on_input: true,
            scroll_on_output: false,
            scroll_on_key_press: false,
            smooth_scrolling: false,
            scroll_on_paste: true,
            auto_close_on_exit: false,
            show_host_info_bar: true,
            host_info_bar_title_mode: HostInfoBarTitleMode::Address,
            show_server_stats: true,
            server_stats_refresh_interval: default_stats_interval(),
            show_line_timestamps: false,
            show_context_menu_over_fullscreen_apps: false,
            word_separators: " ()[]{}'\"".to_string(),
            osc52_clipboard: Osc52Policy::WriteOnly,
            osc_notifications: OscNotificationMode::Always,
            keyword_highlight_enabled: true,
            link_modifier: LinkModifier::None,
            link_browser_internal: true,
            context_chips_enabled: true,
        }
    }
}

