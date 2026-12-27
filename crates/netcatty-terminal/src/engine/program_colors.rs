use super::*;
use crate::themes::{resolve_ansi_color, TerminalPalette};
use alacritty_terminal::term::color::Colors;
use std::fmt;
use vte::ansi::{Color, NamedColor, Rgb};

/// Xterm reports dark/light from the relative luminance of the current
/// background and foreground, including OSC 10/11 overrides.
pub(super) fn light_scheme(palette: &TerminalPalette, colors: &Colors) -> bool {
    fn linear(channel: f32) -> f32 {
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    }
    let luminance = |key: NamedColor, fallback: gpui_kit::Hsla| {
        let (r, g, b) = if let Some(Rgb { r, g, b }) = colors[key as usize] {
            (r as f32 / 255., g as f32 / 255., b as f32 / 255.)
        } else {
            let rgb = fallback.to_rgb();
            (rgb.r, rgb.g, rgb.b)
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    luminance(NamedColor::Background, palette.background)
        >= luminance(NamedColor::Foreground, palette.foreground)
}

type Reply = Arc<dyn Fn(Rgb) -> String + Send + Sync>;

#[derive(Clone)]
pub struct ProgramColorQuery {
    index: usize,
    override_rgb: Option<Rgb>,
    reply: Reply,
}

impl fmt::Debug for ProgramColorQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProgramColorQuery")
            .field("index", &self.index)
            .field("override_rgb", &self.override_rgb)
            .finish_non_exhaustive()
    }
}
impl PartialEq for ProgramColorQuery {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
            && self.override_rgb == other.override_rgb
            && Arc::ptr_eq(&self.reply, &other.reply)
    }
}
impl Eq for ProgramColorQuery {}

impl ProgramColorQuery {
    pub(super) fn finish(&self, palette: &TerminalPalette) -> String {
        let value = self.override_rgb.unwrap_or_else(|| {
            let color = match self.index {
                0..=255 => resolve_ansi_color(
                    Color::Indexed(self.index as u8),
                    palette,
                    false,
                    false,
                    false,
                ),
                n if n == NamedColor::Foreground as usize => palette.foreground,
                n if n == NamedColor::Cursor as usize => palette.cursor,
                _ => palette.background,
            }
            .to_rgb();
            Rgb {
                r: (color.r * 255.).round() as u8,
                g: (color.g * 255.).round() as u8,
                b: (color.b * 255.).round() as u8,
            }
        });
        (self.reply)(value)
    }
}

/// Alacritty supplies the exact requested reply format and BEL/ST terminator.
/// Capture the active color at its OSC boundary, before a subsequent write
/// in the same network packet can reset it.
#[derive(Default)]
pub(super) struct PendingQueries(Mutex<Vec<(usize, Reply)>>);
impl PendingQueries {
    pub fn add(&self, index: usize, reply: Reply) {
        self.0.lock().push((index, reply));
    }
    pub fn complete(&self, colors: &Colors, proxy: &TermEventProxy) {
        for (index, reply) in self.0.lock().drain(..) {
            proxy.push(TerminalSideEvent::ColorQuery(ProgramColorQuery {
                index,
                reply,
                override_rgb: colors[index],
            }));
        }
    }
}

pub(super) fn extended(color: Color, overrides: &Colors) -> Color {
    match color {
        Color::Indexed(n) if n >= 16 => overrides[n as usize].map(Color::Spec).unwrap_or(color),
        _ => color,
    }
}

impl TerminalRenderSnapshot {
    pub(crate) fn apply_program_colors(&self, palette: &mut TerminalPalette) {
        for &(index, v) in &self.palette_overrides {
            let color =
                gpui_kit::rgb(u32::from(v.r) << 16 | u32::from(v.g) << 8 | u32::from(v.b)).into();
            match index {
                0..=15 => palette.ansi[index] = color,
                n if n == NamedColor::Background as usize => palette.background = color,
                n if n == NamedColor::Foreground as usize => palette.foreground = color,
                n if n == NamedColor::Cursor as usize => palette.cursor = color,
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::{default_dark_theme, default_light_theme, hex_rgb};

    #[test]
    fn terminal_scheme_query_and_watch_are_independent_and_suppress_duplicates() {
        let terminal = TerminalEngine::new(40, 4, 20);
        let replies = || terminal.drain_side_events().into_iter().filter_map(|ev| match ev {
            TerminalSideEvent::PtyWrite(reply) => Some(reply),
            _ => None,
        }).collect::<Vec<_>>();
        let dark = default_dark_theme().palette();
        let light = default_light_theme().palette();
        terminal.set_base_palette(&dark);
        terminal.feed_bytes(b"\x1b[?996n\x1b[?996n\x1b[?2031h");
        assert_eq!(replies(), ["\x1b[?997;1n", "\x1b[?997;1n"]);
        terminal.feed_bytes(b"\x1b]12;#123456\x07\x1b]4;1;#abcdef\x07");
        assert!(replies().is_empty());
        terminal.set_base_palette(&light);
        terminal.set_base_palette(&light);
        assert_eq!(replies(), ["\x1b[?997;2n"]);
        terminal.feed_bytes(b"\x1b[?2031l");
        terminal.set_base_palette(&dark);
        assert!(replies().is_empty());
    }

    #[test]
    fn color_query_uses_the_state_at_its_terminator_and_keeps_bel_or_st() {
        let terminal = TerminalEngine::new(40, 4, 20);
        let original = default_dark_theme().palette();
        terminal.set_base_palette(&original);
        terminal.feed_bytes(b"\x1b]4;234;#1234ab\x07\x1b]4;234;");
        terminal.feed_bytes(b"?\x1b\\\x1b]104;234\x07\x1b]4;234;?\x07");
        let events = terminal.drain_side_events();
        let answers: Vec<_> = events
            .into_iter()
            .filter_map(|evt| match evt {
                TerminalSideEvent::ColorQuery(q) => Some(q.finish(&original)),
                _ => None,
            })
            .collect();
        assert_eq!(
            answers,
            [
                "\x1b]4;234;rgb:1212/3434/abab\x1b\\",
                "\x1b]4;234;rgb:1c1c/1c1c/1c1c\x07"
            ]
        );
        terminal.feed_bytes(b"\x1b]11;#827593\x07");
        let mut overridden = original.clone();
        terminal
            .snapshot(false)
            .apply_program_colors(&mut overridden);
        assert_eq!(overridden.background, hex_rgb(0x827593));
        terminal.set_base_palette(&original);
        let mut same = original.clone();
        terminal.snapshot(false).apply_program_colors(&mut same);
        assert_eq!(same.background, overridden.background);
        let light = default_light_theme().palette();
        terminal.set_base_palette(&light);
        let mut reset = light.clone();
        terminal.snapshot(false).apply_program_colors(&mut reset);
        assert_eq!(reset.background, light.background);
    }
}
