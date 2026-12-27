use super::{significant, Cell, Width};
use std::collections::BTreeSet;
const DARK: [u32; 16] = [
    0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
    0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
];
#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Ansi(u8),
    Rgb(u32),
}
impl Color {
    fn indexed(n: u8) -> Self {
        if n < 16 {
            return Self::Ansi(n);
        }
        let n = u32::from(n);
        if n >= 232 {
            return Self::Rgb((8 + 10 * (n - 232)) * 0x010101);
        }
        let n = n - 16;
        let level = |v| if v == 0 { 0 } else { 55 + 40 * v };
        Self::Rgb((level(n / 36) << 16) | (level(n % 36 / 6) << 8) | level(n % 6))
    }
    fn css(self, keep_pair: bool, foreground: bool, extras: &mut BTreeSet<u32>) -> String {
        match self {
            Self::Ansi(i) if !keep_pair => format!("var(--ansi-{i}, #{:06x})", DARK[i as usize]),
            Self::Ansi(i) => format!("#{:06x}", DARK[i as usize]),
            Self::Rgb(c) if foreground && !keep_pair => {
                extras.insert(c);
                format!("var(--term-custom-{c:06x}, #{c:06x})")
            }
            Self::Rgb(c) => format!("#{c:06x}"),
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Style {
    fg: Option<Color>,
    bg: Option<Color>,
    bold: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}
impl Style {
    pub fn apply(&mut self, values: &[Option<usize>]) {
        let mut i = 0;
        while i < values.len() {
            let code = values[i].unwrap_or(0);
            i += 1;
            match code {
                0 => *self = Self::default(),
                1 | 22 => self.bold = code == 1,
                3 | 23 => self.italic = code == 3,
                4 | 24 => self.underline = code == 4,
                7 | 27 => self.inverse = code == 7,
                30..=37 => self.fg = Some(Color::Ansi((code - 30) as u8)),
                40..=47 => self.bg = Some(Color::Ansi((code - 40) as u8)),
                90..=97 => self.fg = Some(Color::Ansi((code - 82) as u8)),
                100..=107 => self.bg = Some(Color::Ansi((code - 92) as u8)),
                39 => self.fg = None,
                49 => self.bg = None,
                38 | 48 => {
                    let c = match values.get(i) {
                        Some(Some(2)) => {
                            i += 4;
                            values.get(i - 3..i).and_then(|rgb| {
                                let r = u8::try_from(rgb[0]?).ok()?;
                                let g = u8::try_from(rgb[1]?).ok()?;
                                let b = u8::try_from(rgb[2]?).ok()?;
                                Some(Color::Rgb(u32::from_be_bytes([0, r, g, b])))
                            })
                        }
                        Some(Some(5)) => {
                            i += 2;
                            values
                                .get(i - 1)
                                .copied()
                                .flatten()
                                .and_then(|v| u8::try_from(v).ok())
                                .map(Color::indexed)
                        }
                        _ => None,
                    };
                    if let Some(c) = c {
                        if code == 38 {
                            self.fg = Some(c);
                        } else {
                            self.bg = Some(c);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    fn css(&self, extras: &mut BTreeSet<u32>) -> String {
        let pair = self.bg.is_some() || (self.inverse && self.fg.is_some());
        let (fg, bg) = if self.inverse {
            (self.bg, self.fg)
        } else {
            (self.fg, self.bg)
        };
        let mut items = vec![];
        let fg = fg
            .map(|c| c.css(pair, true, extras))
            .or_else(|| {
                self.inverse.then(|| {
                    if pair {
                        "#1e1e1e"
                    } else {
                        "var(--term-default-bg, #1e1e1e)"
                    }
                    .into()
                })
            })
            .or_else(|| pair.then(|| "#d4d4d4".into()));
        let bg = bg.map(|c| c.css(pair, false, extras)).or_else(|| {
            self.inverse.then(|| {
                if pair {
                    "#d4d4d4"
                } else {
                    "var(--term-default-fg, #d4d4d4)"
                }
                .into()
            })
        });
        if let Some(v) = fg {
            items.push(format!("color: {v}"));
        }
        if let Some(v) = bg {
            items.push(format!("background-color: {v}"));
        }
        if self.bold {
            items.push("font-weight: 700".into());
        }
        if self.italic {
            items.push("font-style: italic".into());
        }
        if self.underline {
            items.push("text-decoration: underline".into());
        }
        items.join("; ")
    }
}
pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}
pub(super) fn line_html(line: &[Cell], extras: &mut BTreeSet<u32>) -> String {
    let Some(end) = line.iter().rposition(significant) else {
        return String::new();
    };
    let mut html = String::new();
    for run in line[..=end].chunk_by(|a, b| a.style == b.style) {
        let text = run
            .iter()
            .filter(|c| c.width != Width::Continuation)
            .map(|c| c.text.as_str())
            .collect::<String>();
        if text.is_empty() {
            continue;
        }
        let css = run[0].style.css(extras);
        if css.is_empty() {
            html.push_str(&escape(&text));
        } else {
            html.push_str(&format!(r#"<span style="{css}">{}</span>"#, escape(&text)));
        }
    }
    html
}
fn light(c: u32) -> u32 {
    let values = [c >> 16, (c >> 8) & 255, c & 255];
    let linear = values.map(|v| {
        let v = f64::from(v) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let light = linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722;
    let max = 1.05 / 4.5 - 0.05;
    if light <= max {
        return c;
    }
    let [r, g, b] = linear.map(|v| {
        let v = v * max / light;
        let srgb = if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (srgb * 255.).floor() as u8
    });
    u32::from_be_bytes([0, r, g, b])
}
pub(super) fn document(content: &str, host: &str, date: &str, extras: BTreeSet<u32>) -> String {
    let light = extras
        .iter()
        .map(|c| format!("--term-custom-{c:06x}: #{:06x};", light(*c)))
        .collect::<Vec<_>>()
        .join("\n      ");
    let dark = extras
        .iter()
        .map(|c| format!("--term-custom-{c:06x}: #{c:06x};"))
        .collect::<Vec<_>>()
        .join("\n        ");
    // Substitute template placeholders in one pass, keeping user-supplied text inert.
    let host = escape(if host.is_empty() { "Unknown" } else { host });
    let date = escape(date);
    let mut result = String::new();
    let mut template = include_str!("document.html");
    while let Some(pos) = template.find("${") {
        result.push_str(&template[..pos]);
        let tail = &template[pos + 2..];
        let (key, next) = tail.split_once('}').unwrap();
        result.push_str(match key {
            "safeHostLabel" => &host,
            "safeDateStr" => &date,
            "extendedPalette.light" => &light,
            "extendedPalette.dark" => &dark,
            "htmlContent || \"\"" => content,
            _ => unreachable!("known HTML template field"),
        });
        template = next;
    }
    result.push_str(template);
    result
}

impl Style {
    pub(super) fn replay_sgr(self, output: &mut String) {
        if self == Self::default() { return; }
        let mut codes = Vec::new();
        for (active, code) in [(self.bold, "1"), (self.italic, "3"), (self.underline, "4"), (self.inverse, "7")] {
            if active { codes.push(code.to_owned()); }
        }
        for (color, base) in [(self.fg, 30), (self.bg, 40)] {
            match color {
                Some(Color::Ansi(n)) => codes.push((base + n % 8 + if n >= 8 { 60 } else { 0 }).to_string()),
                Some(Color::Rgb(c)) => codes.push(format!("{};2;{};{};{}",base+8,c>>16,(c>>8)&255,c&255)),
                None => {}
            }
        }
        output.push_str("\x1b[");
        output.push_str(&codes.join(";"));
        output.push('m');
    }
}
