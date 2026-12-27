//! Keyboard encoding, CJK/voice IME single-commit state machine, bracketed paste,
//! and SGR/X10 mouse event encoding.
//!
//! Regression guards enforced here:
//! - #4304, #4655, #3568, #3444, #2834: suppress raw `KeyDown` while IME preedit is active;
//!   commit text exactly once on `replace_text_in_range`.
//! - #1080, #4331, #3393, #4142, #4363: macOS `Option` as Meta + `Option+Arrow` word jump,
//!   Kitty CSI-u protocol, `Shift+Insert` paste without raw CSI leak, `Ctrl+B` tmux passthrough.
//! - #191, #3776, #3398, #3138: Bracketed Paste framing, alt-screen safety, multiline paste
//!   confirmation threshold, zero-width char sanitization.

pub mod font_zoom;
pub mod kitty;
pub(crate) mod win32;
pub mod serial_character;
pub mod serial_line;
pub mod shortcut_chord;
pub mod telnet_local_echo;

use std::ops::Range;

use bytes::Bytes;
use gpui_kit::{Keystroke, Modifiers};

use crate::engine::TerminalConfig;

/// Action produced by encoding a GPUI `Keystroke`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodedKeyAction {
    /// Forward raw VT/ANSI bytes to the terminal sink (and broadcast peers).
    SendBytes(Bytes),
    /// ConPTY transport packet with separate bytes for history and completion.
    Win32 { record: Bytes, logical: Bytes, epoch: u64 },
    /// Priority out-of-band Ctrl-C (`0x03`) interrupt (#1711).
    Interrupt,
    /// Paste from system clipboard (e.g., `Shift+Insert`, `Cmd+V`, `Ctrl+Shift+V`) without
    /// leaking raw CSI bytes to broadcast peers (#4142).
    Paste,
    PasteSelection,
    /// Copy active selection (`Cmd+C`, `Ctrl+Shift+C`).
    Copy,
    /// Open or focus the floating `TerminalSearchBar` (`Cmd+F`, `Ctrl+Shift+F`).
    OpenSearch,
    /// Suppress keystroke (e.g., mid-IME composition or modifier-only press).
    Ignore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MousePreferences {
    pub right: &'static str,
    pub middle: &'static str,
    pub long_press: bool,
    pub fullscreen_menu: bool,
    pub normalize_text: bool,
    pub word_separators: String,
    pub copy_on_select: bool,
}
impl gpui_kit::Global for MousePreferences {}
impl Default for MousePreferences {
    fn default() -> Self {
        Self::from(&netcatty_domain::models::TerminalSettings::default())
    }
}
impl From<&netcatty_domain::models::TerminalSettings> for MousePreferences {
    fn from(value: &netcatty_domain::models::TerminalSettings) -> Self {
        Self {
            right: match value.right_click_behavior.as_str() {
                "select-word" => "select-word",
                "paste" => "paste",
                _ => "context-menu",
            },
            middle: value.middle_click_action(),
            long_press: value
                .extras
                .get("rightClickLongPressMenu")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            fullscreen_menu: value.show_context_menu_over_fullscreen_apps,
            copy_on_select: value.copy_on_select,
            normalize_text: value.normalize_text_on_copy,
            word_separators: value.word_separators.clone(),
        }
    }
}
impl MousePreferences {
    pub fn publish(self, cx: &mut gpui_kit::App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PastePreferences {
    pub upload_image: bool,
    pub bracketed: bool,
    pub confirm: bool,
    pub minimum: usize,

}
impl gpui_kit::Global for PastePreferences {}
impl From<&netcatty_domain::models::TerminalSettings> for PastePreferences {
    fn from(settings:&netcatty_domain::models::TerminalSettings) -> Self {
        Self {
            upload_image: settings.auto_upload_clipboard_image_on_paste,
            bracketed: !settings.disable_bracketed_paste,
            confirm: settings.confirm_before_multiline_paste,
            minimum: settings.multiline_paste_confirm_min_lines.clamp(1,1000) as usize,

        }
    }
}
impl PastePreferences {
    pub fn publish(self,cx:&mut gpui_kit::App) {
        if cx.try_global::<Self>() != Some(&self) {cx.set_global(self);}
    }
    pub(crate) fn apply(self,config:&mut TerminalConfig) {
        config.disable_bracketed_paste=!self.bracketed;
        config.confirm_before_multiline_paste=self.confirm;
        config.multiline_paste_min_lines=self.minimum;

    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ForcePromptNewLine(pub bool);
impl gpui_kit::Global for ForcePromptNewLine {}
impl ForcePromptNewLine {
    pub fn publish(self, cx: &mut gpui_kit::App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ScrollPreferences {
    scrollback: usize,
    pub(crate) clear_wipes_scrollback: bool,
    input: bool,
    output: bool,
    key_press: bool,
    paste: bool,
    smooth: bool,
}
impl gpui_kit::Global for ScrollPreferences {}
impl From<&netcatty_domain::models::TerminalSettings> for ScrollPreferences {
    fn from(settings: &netcatty_domain::models::TerminalSettings) -> Self {
        Self {
            scrollback: resolved_scrollback(settings.scrollback),
            clear_wipes_scrollback: settings.clear_wipes_scrollback,
            input: settings.scroll_on_input,
            output: settings.scroll_on_output,
            key_press: settings.scroll_on_key_press,
            paste: settings.scroll_on_paste,
            smooth: settings.smooth_scrolling,
        }
    }
}
/// Electron uses zero as the "unlimited" sentinel with a 50k reflow cap.
pub fn resolved_scrollback(rows: u32) -> usize {
    if rows == 0 { 50_000 } else { rows.min(100_000) as usize }
}

impl ScrollPreferences {
    pub fn publish(self, cx: &mut gpui_kit::App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
        }
    }
    pub(crate) fn apply(self, config: &mut TerminalConfig) {
        config.scrollback = self.scrollback;
        config.scroll_on_input = self.input;
        config.scroll_on_output = self.output;
        config.scroll_on_key_press = self.key_press;
        config.scroll_on_paste = self.paste;
        config.smooth_scrolling = self.smooth;
    }
}

/// Meta and word-jump are live preferences. The enhanced Kitty implementation
/// is chosen once when a new terminal session is constructed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardPreferences {
    pub alt_as_meta: bool,
    pub option_arrow_word_jump: bool,
    pub kitty_protocol: bool,
    pub preserve_selection: bool,
    pub shift_enter: Option<String>,
    pub shift_enter_force_text: bool,
}
impl Default for KeyboardPreferences {
    fn default() -> Self {
        Self::from(&netcatty_domain::models::TerminalSettings::default())
    }
}
impl gpui_kit::Global for KeyboardPreferences {}
impl From<&netcatty_domain::models::TerminalSettings> for KeyboardPreferences {
    fn from(value: &netcatty_domain::models::TerminalSettings) -> Self {
        Self {
            alt_as_meta: value.alt_as_meta,
            option_arrow_word_jump: value.option_arrow_word_jump,
            kitty_protocol: value.kitty_keyboard_protocol_enabled,
            preserve_selection: value.preserve_selection_on_input,
            shift_enter_force_text: value.shift_enter_force_text,
            shift_enter: value
                .shift_enter_newline_enabled
                .then(|| decode_shift_enter(&value.shift_enter_newline_text)),
        }
    }
}
impl KeyboardPreferences {
    pub fn publish(self, cx: &mut gpui_kit::App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
        }
    }
    pub fn apply(&self, config: &mut TerminalConfig) {
        config.shift_enter.clone_from(&self.shift_enter);
        config.shift_enter_force_text = self.shift_enter_force_text;
        config.alt_as_meta = self.alt_as_meta;
        config.option_arrow_word_jump = self.option_arrow_word_jump;
    }
}

/// Only the five escapes accepted by shiftEnterText.ts are substituted.
fn decode_shift_enter(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            let replacement = match chars.peek() {
                Some('e') => Some('\x1b'),
                Some('r') => Some('\r'),
                Some('n') => Some('\n'),
                Some('t') => Some('\t'),
                Some('\\') => Some('\\'),
                _ => None,
            };
            if let Some(replacement) = replacement {
                chars.next();
                out.push(replacement);
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Terminal mode flags relevant to key encoding.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyEncodingMode {
    pub app_cursor: bool,
    pub alt_screen: bool,
    pub kitty_mode: alacritty_terminal::term::TermMode,
    pub key_phase: kitty::KeyPhase,
    pub is_macos: bool,
    pub has_selection: bool,
}

#[derive(Clone, Copy)]
pub enum TextInputKind {
    Composition,
    Paste,
}

impl TextInputKind {
    /// Escape sequences stay together. Plain SSH also keeps other terminal controls intact.
    pub fn should_split(self, text: &str, keep_controls: bool) -> bool {
        const MAX_PASTE_CODE_POINTS: usize = 32;
        let mut count = 0;
        for character in text.chars() {
            if character == '\x1b' || (keep_controls && character.is_control()) {
                return false;
            }
            count += 1;
            if matches!(self, Self::Paste) && count > MAX_PASTE_CODE_POINTS {
                return false;
            }
        }
        count > 1
    }
}

/// Single-commit IME composition state machine (#4304, #4655, #3568, #3444, #2834).
#[derive(Debug, Clone, Default)]
pub struct ImeState {
    marked_text: Option<String>,
    selected_range: Range<usize>,
    /// Tracks whether an IME `replace_text_in_range` commit just handled the current keystroke
    /// so any trailing synthetic `KeyDown` cannot double-send.
    committed_in_current_turn: bool,
}

impl ImeState {
    pub fn new() -> Self {
        Self::default()
    }

    /// True while CJK/voice preedit composition is active.
    pub fn is_composing(&self) -> bool {
        self.marked_text
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    }

    pub fn marked_text(&self) -> Option<&str> {
        self.marked_text.as_deref()
    }

    pub fn marked_range_utf16(&self) -> Option<Range<usize>> {
        self.marked_text
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| 0..s.encode_utf16().count())
    }

    pub fn selected_range_utf16(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    /// Called from GPUI `EntityInputHandler::replace_and_mark_text_in_range`.
    pub fn set_marked_text(&mut self, text: &str, selected: Option<Range<usize>>) {
        self.committed_in_current_turn = false;
        if text.is_empty() {
            self.marked_text = None;
            self.selected_range = 0..0;
        } else {
            let utf16_len = text.encode_utf16().count();
            self.marked_text = Some(text.to_string());
            let requested = selected.unwrap_or(utf16_len..utf16_len);
            let start = requested.start.min(utf16_len);
            self.selected_range = start..requested.end.clamp(start, utf16_len);
        }
    }

    /// Called from GPUI `EntityInputHandler::unmark_text`.
    pub fn unmark(&mut self) -> Option<String> {
        self.selected_range = 0..0;
        self.marked_text.take()
    }

    /// Called from GPUI `EntityInputHandler::replace_text_in_range`.
    /// Clears preedit and returns the sanitized committed text exactly once.
    pub fn commit_text(&mut self, text: &str) -> Option<String> {
        self.committed_in_current_turn = self.is_composing();
        self.marked_text = None;
        self.selected_range = 0..0;
        let sanitized = strip_zero_width(text);
        if sanitized.is_empty() {
            None
        } else {
            Some(sanitized)
        }
    }

    pub fn finish_input_turn(&mut self) {
        self.committed_in_current_turn = false;
    }

    /// Returns `true` if a raw `KeyDown` event MUST be ignored because IME owns it (#4304).
    pub fn should_suppress_keydown(&mut self) -> bool {
        if self.is_composing() {
            return true;
        }
        if self.committed_in_current_turn {
            self.committed_in_current_turn = false;
            return true;
        }
        false
    }
}

/// Electron uses JavaScript trim and whitespace boundaries for clipboard
/// decisions. A BOM is whitespace there, but Unicode NEXT LINE is not.
pub(crate) fn clipboard_whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{0085}') || c == '\u{feff}'
}

/// Strip invisible zero-width characters that silently corrupt shell commands (#3138).
pub fn strip_zero_width(input: &str) -> String {
    input
        .chars()
        .filter(|&ch| {
            !matches!(
                ch,
                '\u{00AD}' | '\u{200B}' | '\u{200E}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
            )
        })
        .collect()
}

/// Encode a GPUI `Keystroke` into a terminal action / escape sequence.
pub fn encode_keystroke(
    keystroke: &Keystroke,
    config: &TerminalConfig,
    mode: KeyEncodingMode,
) -> EncodedKeyAction {
    encode_terminal_input(keystroke, config, mode, true)
}

// Standalone consumers retain the platform defaults. A running app has already
// resolved its key bindings before it encodes input for the PTY or its peers.
pub(crate) fn encode_terminal_input(
    keystroke: &Keystroke,
    config: &TerminalConfig,
    mode: KeyEncodingMode,
    platform_defaults: bool,
) -> EncodedKeyAction {
    let mods = keystroke.modifiers;
    let key = keystroke.key.as_str();
    let key_lower = key.to_ascii_lowercase();

    // 1. Shift+Insert ALWAYS pastes and MUST NOT emit raw CSI to broadcast peers (#4142, #4363).
    if key_lower == "insert" && mods.shift && !mods.control && !mods.alt && !mods.platform {
        return EncodedKeyAction::Paste;
    }

    if key_lower == "insert" && mods.control && !mods.shift && !mods.alt && !mods.platform {
        return EncodedKeyAction::Copy;
    }

    // 2. Platform clipboard / search / clear shortcuts.
    if platform_defaults && mode.is_macos && mods.platform && !mods.control && !mods.alt {
        match key_lower.as_str() {
            "x" if mods.shift => return EncodedKeyAction::PasteSelection,
            "v" if !mods.shift => return EncodedKeyAction::Paste,
            "c" if !mods.shift && mode.has_selection => return EncodedKeyAction::Copy,
            "f" if !mods.shift => return EncodedKeyAction::OpenSearch,
            _ => {}
        }
    } else if platform_defaults && !mode.is_macos && mods.control && mods.shift && !mods.alt && !mods.platform {
        match key_lower.as_str() {
            "x" => return EncodedKeyAction::PasteSelection,
            "v" => return EncodedKeyAction::Paste,
            "c" => return EncodedKeyAction::Copy,
            "f" => return EncodedKeyAction::OpenSearch,
            _ => {}
        }
    }

    let mac_option = mode.is_macos && mods.alt && !mods.control && !mods.platform
        && !(config.kitty_keyboard_protocol && mode.kitty_mode.intersects(alacritty_terminal::term::TermMode::KITTY_KEYBOARD_PROTOCOL));
    if mac_option {
        match key_lower.as_str() {
            "left" if !mods.shift && config.option_arrow_word_jump=>return EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1bb")),
            "right" if !mods.shift && config.option_arrow_word_jump=>return EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1bf")),
            "."|"≥" if !mods.shift=>return EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b.")),
            "_"=>return EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b_")),
            "-" if mods.shift=>return EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b_")),
            // CoreBrowserTerminal._isThirdLevelShift leaves these to macOS
            // when Option is not Meta. Navigation keys still reach xterm.
            "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10"
            | "f11" | "f12" if !config.alt_as_meta => return EncodedKeyAction::Ignore,
            _=>{},
        }
    }

    // macOS Terminal convention: Command+Period interrupts like Ctrl+C (#3408), even with selection
    // or Kitty keyboard protocol enabled (snippets and configured shortcuts already had priority).
    if mode.is_macos && is_mac_command_period_interrupt_chord(keystroke) {
        return EncodedKeyAction::Interrupt;
    }

    if let Some(encoded) = kitty::encode(
        keystroke,
        mode.kitty_mode,
        mode.key_phase,
        config.alt_as_meta,
        config.kitty_keyboard_protocol,
    ) {
        return EncodedKeyAction::SendBytes(Bytes::from(encoded));
    }

    // 3. Priority Ctrl+C interrupt (only when no copy chord matched) (#1711).
    if mods.control && !mods.alt && !mods.platform && !mods.shift && key_lower == "c" {
        return EncodedKeyAction::Interrupt;
    }

    if mods.platform && matches!(key_lower.as_str(), "left" | "right" | "down" | "up") {
        return EncodedKeyAction::Ignore;
    }

    let meta = mods.alt && !mods.platform && (!mode.is_macos || config.alt_as_meta);
    // 6. Special navigation / editing / function keys.
    let csi_mod = xterm_modifier_code(mods);
    // xterm reserves modified Insert for platform clipboard handling. Shifted
    // page keys are local scroll gestures in legacy mode only.
    if (key_lower == "insert" && (mods.control || mods.shift))
        || (matches!(key_lower.as_str(), "pageup" | "pagedown") && mods.shift)
    {
        return EncodedKeyAction::Ignore;
    }
    // xterm's Ctrl-only mapping requires Alt to be up. With macOptionIsMeta
    // off, Ctrl+Option+C/D/Z must not become interrupt, EOF or suspend.
    // The Ctrl+Shift physical aliases still apply in this mode. Enhanced
    // protocols have already resolved their own key sequences above.
    if mods.control && !mods.platform && !meta
        && (key.chars().count() == 1 || key_lower == "space")
    {
        if mods.shift {
            return match key {
                "2" | "@" => EncodedKeyAction::SendBytes(Bytes::from_static(b"\0")),
                "6" | "^" => EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1e")),
                "-" | "_" => EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1f")),
                _ => EncodedKeyAction::Ignore,
            };
        }
        if mods.alt {
            return EncodedKeyAction::Ignore;
        }
    }
    let special: Option<Vec<u8>> = match key_lower.as_str() {
        "enter" | "return" => {
            if mods.shift && !mods.control && !mods.alt && !mods.platform {
                Some(
                    config
                        .shift_enter
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("\r")
                        .as_bytes()
                        .to_vec(),
                )
            } else if mods.alt {
                Some(b"\x1b\r".to_vec())
            } else {
                Some(b"\r".to_vec())
            }
        }
        "tab" => {
            if mods.shift {
                Some(b"\x1b[Z".to_vec())
            } else {
                Some(b"\t".to_vec())
            }
        }
        "backspace" => {
            let control = if mods.control { 0x08 } else { 0x7f };
            Some(if mods.alt {
                vec![0x1b, control]
            } else {
                vec![control]
            })
        }
        "escape" => Some(if mods.alt {
            b"\x1b\x1b".to_vec()
        } else {
            b"\x1b".to_vec()
        }),
        "up" => Some(arrow_seq(b'A', csi_mod, mode.app_cursor)),
        "down" => Some(arrow_seq(b'B', csi_mod, mode.app_cursor)),
        "right" => Some(arrow_seq(b'C', csi_mod, mode.app_cursor)),
        "left" => Some(arrow_seq(b'D', csi_mod, mode.app_cursor)),
        "home" => Some(arrow_seq(b'H', csi_mod, mode.app_cursor)),
        "end" => Some(arrow_seq(b'F', csi_mod, mode.app_cursor)),
        "insert" => Some(tilde_seq(2, 1)),
        "delete" => Some(tilde_seq(3, csi_mod)),
        "pageup" => Some(tilde_seq(5, if mods.control { csi_mod } else { 1 })),
        "pagedown" => Some(tilde_seq(6, if mods.control { csi_mod } else { 1 })),
        "f1" => Some(fn_key_seq("P", csi_mod)),
        "f2" => Some(fn_key_seq("Q", csi_mod)),
        "f3" => Some(fn_key_seq("R", csi_mod)),
        "f4" => Some(fn_key_seq("S", csi_mod)),
        "f5" => Some(tilde_seq(15, csi_mod)),
        "f6" => Some(tilde_seq(17, csi_mod)),
        "f7" => Some(tilde_seq(18, csi_mod)),
        "f8" => Some(tilde_seq(19, csi_mod)),
        "f9" => Some(tilde_seq(20, csi_mod)),
        "f10" => Some(tilde_seq(21, csi_mod)),
        "f11" => Some(tilde_seq(23, csi_mod)),
        "f12" => Some(tilde_seq(24, csi_mod)),
        // Platform+Space shortcuts that reach the window must not insert a
        // space or NUL. Configured shortcuts and Kitty already had priority.
        "space" if mods.platform => return EncodedKeyAction::Ignore,
        "space" => {
            if meta {
                Some(vec![0x1b, if mods.control { 0 } else { b' ' }])
            } else if mods.control {
                Some(vec![0x00])
            } else {
                Some(b" ".to_vec())
            }
        }
        _ => None,
    };
    if let Some(seq) = special {
        return EncodedKeyAction::SendBytes(Bytes::from(seq));
    }

    // xterm evaluates Meta symbols before Ctrl+digit/bracket aliases. For
    // example Ctrl+Alt+3 sends ESC 3, whereas Ctrl+3 alone sends ESC.
    if meta && key.len() == 1 {
        let byte = key.as_bytes()[0];
        if let Some(i) = PLAIN_SYMBOLS.iter().position(|&b| b == byte) {
            let symbol = if mods.shift { SHIFTED_SYMBOLS[i] } else { byte };
            return EncodedKeyAction::SendBytes(Bytes::from(vec![0x1b, symbol]));
        }
        if SHIFTED_SYMBOLS.contains(&byte) {
            return EncodedKeyAction::SendBytes(Bytes::from(vec![0x1b, byte]));
        }
    }

    // 7. Control chords (incl. tmux `Ctrl+B` -> `0x02` passthrough #3393).
    if mods.control && !mods.platform {
        if key == "/" && !mods.alt && !mods.shift {
            return EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1f"));
        }
        if let Some(ctrl_byte) = encode_ctrl_char(&key_lower) {
            if meta {
                return EncodedKeyAction::SendBytes(Bytes::from(vec![0x1b, ctrl_byte]));
            }
            return EncodedKeyAction::SendBytes(Bytes::from(vec![ctrl_byte]));
        }
    }

    // 8. Alt / macOS Option as Meta prefix `\x1b<char>` (#1080).
    if meta && !mods.control {
        if key.len() == 1 {
            let ch = if mods.shift {
                key.to_ascii_uppercase()
            } else {
                key.to_string()
            };
            let mut out = vec![0x1b];
            out.extend_from_slice(ch.as_bytes());
            return EncodedKeyAction::SendBytes(Bytes::from(out));
        }
    }

    // 9. Plain printable characters (respecting key_char when present).
    if !mods.control && !mods.platform {
        if let Some(kc) = &keystroke.key_char {
            let cleaned = strip_zero_width(kc);
            if !cleaned.is_empty() {
                return EncodedKeyAction::SendBytes(Bytes::from(cleaned.into_bytes()));
            }
        }
        if key.chars().count() == 1 {
            let ch = if mods.shift {
                key.to_uppercase()
            } else {
                key.to_string()
            };
            return EncodedKeyAction::SendBytes(Bytes::from(ch.into_bytes()));
        }
    }

    EncodedKeyAction::Ignore
}

fn xterm_modifier_code(mods: Modifiers) -> u8 {
    let mut code = 1u8;
    if mods.shift {
        code += 1;
    }
    if mods.alt {
        code += 2;
    }
    if mods.control {
        code += 4;
    }
    if mods.platform {
        code += 8;
    }
    code
}

fn arrow_seq(letter: u8, csi_mod: u8, app_cursor: bool) -> Vec<u8> {
    if csi_mod > 1 {
        format!("\x1b[1;{csi_mod}{}", letter as char).into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', letter]
    } else {
        vec![0x1b, b'[', letter]
    }
}

fn tilde_seq(num: u8, csi_mod: u8) -> Vec<u8> {
    if csi_mod > 1 {
        format!("\x1b[{num};{csi_mod}~").into_bytes()
    } else {
        format!("\x1b[{num}~").into_bytes()
    }
}

fn fn_key_seq(letter: &str, csi_mod: u8) -> Vec<u8> {
    if csi_mod > 1 {
        format!("\x1b[1;{csi_mod}{letter}").into_bytes()
    } else {
        format!("\x1bO{letter}").into_bytes()
    }
}

// GPUI can expose either the base key or the shifted symbol. xterm's legacy
// Meta and Win32 encoders both resolve these physical US punctuation keys.
const PLAIN_SYMBOLS: &[u8; 21] = b"1234567890-=[]\\;',./`";
const SHIFTED_SYMBOLS: &[u8; 21] = b"!@#$%^&*()_+{}|:\"<>?~";

fn encode_ctrl_char(key_lower: &str) -> Option<u8> {
    if key_lower.len() != 1 {
        return None;
    }
    let b = key_lower.as_bytes()[0];
    match b {
        b'a'..=b'z' => Some(b - b'a' + 1),
        b'@' => Some(0x00),
        b'[' | b'3' => Some(0x1b),
        b'\\' | b'4' => Some(0x1c),
        b']' | b'5' => Some(0x1d),
        b'^' | b'6' => Some(0x1e),
        b'_' | b'7' => Some(0x1f),
        b'8' => Some(0x7f),
        _ => None,
    }
}

pub use netcatty_domain::models::terminal_input::{
    normalize_multiline_paste_confirm_min_lines, MULTILINE_PASTE_CONFIRM_MIN_LINES_DEFAULT,
    MULTILINE_PASTE_CONFIRM_MIN_LINES_MIN, MULTILINE_PASTE_CONFIRM_MIN_LINES_MAX,
};

/// Summary of a multiline paste payload (`domain/terminalPasteConfirm.ts:17-22`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultilinePasteInfo {
    pub line_count: usize,
    pub char_count: usize,
}

/// Normalize CRLF / CR line endings to LF for line counting and preview (`domain/terminalPasteConfirm.ts:25-26`).
pub fn normalize_multiline_paste_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Compute line count (excluding a single trailing newline) and UTF-16 char count (`domain/terminalPasteConfirm.ts:44-55`).
pub fn get_multiline_paste_info(text: &str) -> MultilinePasteInfo {
    let normalized = normalize_multiline_paste_text(text);
    MultilinePasteInfo {
        line_count: normalized.split_terminator('\n').count(),
        char_count: text.encode_utf16().count(),
    }
}

/// Decide whether `text` exceeds the configured multiline paste confirmation threshold (`domain/terminalPasteConfirm.ts:57-65`).
pub fn should_confirm_multiline_paste(text: &str, min_lines: Option<f64>) -> bool {
    let threshold = normalize_multiline_paste_confirm_min_lines(min_lines);
    get_multiline_paste_info(text).line_count >= threshold
}

/// Result of preparing clipboard text for terminal paste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteOutcome {
    /// Multiline paste exceeded threshold and requires user confirmation (#3398).
    NeedsConfirm {
        text: String,
        line_count: usize,
        char_count: usize,
    },
    /// Ready-to-send wire bytes (bracketed paste wrapped when appropriate).
    Ready(Bytes),
}

/// Prepare text for terminal paste:
/// - Strips zero-width characters (#3138)
/// - Normalizes CRLF/LF -> CR
/// - Checks multiline paste confirmation threshold (#3398)
/// - Wraps in Bracketed Paste (`\x1b[200~...\x1b[201~`) unless disabled (#191)
/// - Avoids injecting normal-screen cleanup escapes on `ALT_SCREEN` (#3776)
pub fn prepare_paste(
    raw: &str,
    term_bracketed_paste: bool,
    _alt_screen: bool,
    config: &TerminalConfig,
    force_bypass_confirm: bool,
) -> PasteOutcome {
    if !force_bypass_confirm && config.confirm_before_multiline_paste {
        let info = get_multiline_paste_info(raw);
        if info.line_count >= config.multiline_paste_min_lines.clamp(1, 1000) {
            return PasteOutcome::NeedsConfirm {
                char_count: info.char_count,
                line_count: info.line_count,
                text: raw.to_owned(),
            };
        }
    }
    let cleaned = strip_zero_width(raw);
    if cleaned.is_empty(){return PasteOutcome::Ready(Bytes::new());}
    let normalized = cleaned.replace("\r\n", "\r").replace('\n', "\r");
    if term_bracketed_paste && !config.disable_bracketed_paste {
        // Match xterm Clipboard.bracketTextForPaste: only our frame may carry
        // ESC. Keep pasted escape sequences readable, including literal delimiters.
        let safe = normalized.replace('\x1b', "\u{241b}");
        let mut framed = Vec::with_capacity(safe.len() + 12);
        framed.extend_from_slice(b"\x1b[200~");
        framed.extend_from_slice(safe.as_bytes());
        framed.extend_from_slice(b"\x1b[201~");
        PasteOutcome::Ready(Bytes::from(framed))
    } else {
        // Preserve the existing delimiter guard for unframed writes.
        PasteOutcome::Ready(Bytes::from(normalized.replace("\x1b[201~", "").into_bytes()))
    }
}

mod mouse;
pub use mouse::{TermMouseButton, encode_mouse_event};
pub(crate) use mouse::MouseEncoding;

/// Match Electron `isMacCommandPeriodInterruptChord` (`terminalInterruptShortcut.ts`).
pub fn is_mac_command_period_interrupt_chord(keystroke: &Keystroke) -> bool {
    let mods = keystroke.modifiers;
    if !mods.platform || mods.control || mods.alt {
        return false;
    }
    let key = keystroke.key.as_str();
    if key == "." {
        return true;
    }
    if key.len() == 1 && key.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return false;
    }
    !mods.shift && matches!(key, "period" | "\u{3002}" | "\u{044e}")
}

#[cfg(test)]
mod mac_cmd_period_tests {
    use super::*;
    use alacritty_terminal::term::TermMode;

    fn stroke(key: &str, platform: bool, shift: bool, control: bool, alt: bool) -> Keystroke {
        Keystroke {
            modifiers: Modifiers {
                platform,
                shift,
                control,
                alt,
                ..Default::default()
            },
            key: key.to_owned(),
            key_char: None,
        }
    }

    #[test]
    fn matches_cmd_period_and_rejects_other_modifiers_or_keys() {
        assert!(is_mac_command_period_interrupt_chord(&stroke(".", true, false, false, false)));
        // AZERTY Shift+. produces "."
        assert!(is_mac_command_period_interrupt_chord(&stroke(".", true, true, false, false)));
        // Non-Latin layout period when unshifted
        assert!(is_mac_command_period_interrupt_chord(&stroke("period", true, false, false, false)));
        assert!(is_mac_command_period_interrupt_chord(&stroke("\u{3002}", true, false, false, false)));
        assert!(!is_mac_command_period_interrupt_chord(&stroke(">", true, true, false, false)));
        assert!(!is_mac_command_period_interrupt_chord(&stroke(",", true, false, false, false)));
        assert!(!is_mac_command_period_interrupt_chord(&stroke(".", true, false, true, false)));
        assert!(!is_mac_command_period_interrupt_chord(&stroke(".", true, false, false, true)));
        assert!(!is_mac_command_period_interrupt_chord(&stroke(".", false, false, false, false)));
    }

    #[test]
    fn encodes_cmd_period_as_interrupt_on_macos_even_with_selection_or_kitty() {
        let mut cfg = TerminalConfig::default();
        cfg.kitty_keyboard_protocol = true;
        let mac_mode = KeyEncodingMode {
            is_macos: true,
            has_selection: true,
            kitty_mode: TermMode::KITTY_KEYBOARD_PROTOCOL,
            ..Default::default()
        };
        assert_eq!(
            encode_terminal_input(&stroke(".", true, false, false, false), &cfg, mac_mode, false),
            EncodedKeyAction::Interrupt,
        );
        let linux_mode = KeyEncodingMode {
            is_macos: false,
            ..mac_mode
        };
        assert_ne!(
            encode_terminal_input(&stroke(".", true, false, false, false), &cfg, linux_mode, false),
            EncodedKeyAction::Interrupt,
        );
    }
}
