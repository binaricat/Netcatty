use crate::engine::{CursorShape, TerminalConfig};
use netcatty_domain::{appearance::find_terminal_font, models::TerminalSettings};

#[derive(Debug, Clone, PartialEq)]
pub struct TerminalTextOptions {
    pub fallback_font: String,
    pub bold_weight: u16,
    pub smoothing: bool,
    pub ligatures: bool,
    pub bold_as_bright: bool,
    pub line_padding: f32,
    pub minimum_contrast: u8,
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    pub highlight_cursor_line: bool,
    pub cursor_width: u8,
}
impl From<&TerminalSettings> for TerminalTextOptions {
    fn from(s: &TerminalSettings) -> Self {
        Self {
            fallback_font: s.fallback_font.clone(),
            bold_weight: s.font_weight_bold,
            smoothing: s.font_smoothing,
            ligatures: s.font_ligatures,
            bold_as_bright: s.draw_bold_in_bright_colors,
            line_padding: s.line_padding.clamp(0., 10.),
            minimum_contrast: s.minimum_contrast_ratio.round().clamp(1., 21.) as u8,
            cursor_shape: CursorShape::parse(&s.cursor_shape),
            cursor_blink: s.cursor_blink,
            highlight_cursor_line: s.highlight_cursor_line,
            cursor_width: normalize_cursor_width(s.cursor_bar_width),
        }
    }
}
impl Default for TerminalTextOptions {
    fn default() -> Self {
        Self::from(&TerminalSettings::default())
    }
}
impl TerminalTextOptions {
    pub fn apply(&self, c: &mut TerminalConfig) {
        let id = find_terminal_font(&c.font_family)
            .map(|f| f.id)
            .unwrap_or(&c.font_family);
        c.cjk_font_family = if self.fallback_font.trim().is_empty()
            || self.fallback_font.eq_ignore_ascii_case("auto")
        {
            recommended_cjk(id).to_owned()
        } else {
            self.fallback_font.trim().to_owned()
        };
        c.font_weight_bold = self.bold_weight;
        c.font_ligatures = self.ligatures;
        c.draw_bold_in_bright_colors = self.bold_as_bright;
        c.font_smoothing = self.smoothing;
        c.line_padding = self.line_padding;
        c.minimum_contrast = self.minimum_contrast.clamp(1, 21);
        c.cursor_shape = self.cursor_shape;
        c.cursor_blink = self.cursor_blink;
        c.highlight_cursor_line = self.highlight_cursor_line;
        c.cursor_bar_width = f32::from(self.cursor_width);
    }
}
pub fn normalize_cursor_width(value: f32) -> u8 {
    if value.is_finite() {
        value.round().clamp(1., 4.) as u8
    } else {
        2
    }
}

fn recommended_cjk(id: &str) -> &'static str {
    match id {
        "source-code-pro" => "Source Han Mono SC",
        "dejavu-sans-mono" | "liberation-mono" | "inconsolata" | "roboto-mono" | "ubuntu-mono" => {
            "Noto Sans Mono CJK SC"
        }
        "fira-code" | "fira-mono" | "jetbrains-mono" | "cascadia-code" | "cascadia-mono"
        | "ibm-plex-mono" | "iosevka" | "ioskeley-mono" | "mononoki" | "menlo" | "monaco"
        | "consolas" | "courier-new" | "victor-mono" | "space-mono" | "hack" | "go-mono" => {
            "Sarasa Mono SC"
        }
        _ if cfg!(target_os = "macos") => "Sarasa Mono SC",
        _ if cfg!(target_os = "windows") => "SimSun",
        _ => "Noto Sans Mono CJK SC",
    }
}
pub(crate) fn fallback_stack(config: &TerminalConfig) -> gpui_kit::FontFallbacks {
    let mut fonts = Vec::<String>::new();
    for family in [
        "JetBrains Mono",
        &config.cjk_font_family,
        "Sarasa Mono SC",
        "Sarasa Mono TC",
        "Maple Mono CN",
        "LXGW WenKai Mono",
        "Noto Sans Mono CJK SC",
        "Source Han Mono SC",
        "NSimSun",
        "SimSun",
        &config.nerd_font_family,
        "Symbols Nerd Font Mono",
        "Symbols Nerd Font",
        "monospace",
    ] {
        if !family.is_empty()
            && !family.eq_ignore_ascii_case(&config.font_family)
            && !fonts.iter().any(|s| s.eq_ignore_ascii_case(family))
        {
            fonts.push(family.to_owned());
        }
    }
    gpui_kit::FontFallbacks::from_fonts(fonts)
}

/// Electron ships these three JetBrains Mono faces and resolves requested bold
/// weights against that table before it asks the platform to shape text.
pub(crate) fn requested_bold_weight(family: &str, normal: u16, desired: u16) -> u16 {
    if desired <= normal {
        return normal;
    }
    if family != "JetBrains Mono" {
        return desired;
    }
    [400u16, 500, 600]
        .into_iter()
        .filter(|&weight| weight > normal)
        .min_by_key(|&weight| weight.abs_diff(desired))
        .unwrap_or(normal)
}

#[cfg(test)]
mod weights {
    use super::*;
    #[test]
    fn bold_uses_the_available_face_without_becoming_lighter_than_normal() {
        assert_eq!(requested_bold_weight("JetBrains Mono", 400, 900), 600);
        assert_eq!(requested_bold_weight("JetBrains Mono", 400, 550), 500);
        assert_eq!(requested_bold_weight("JetBrains Mono", 600, 900), 600);
        assert_eq!(requested_bold_weight("Menlo", 700, 400), 700);
        assert_eq!(requested_bold_weight("Menlo", 400, 900), 900);
    }
}
