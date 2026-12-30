//! Streaming connection-history capture. Keep original shell output until a
//! destructive clear, then render cursor edits on a separate bounded screen.
use super::{significant, Line, Renderer, Style, Width};

const MAX_ESCAPE: usize = 4096;
const MAX_ROWS: usize = 1000;

#[derive(Default)]
enum State {
    #[default]
    Text,
    Escape,
    Intermediate,
    Csi,
    DiscardCsi,
    String {
        osc: bool,
        esc: bool,
    },
}

#[derive(Default)]
pub struct ReplayLog {
    state: State,
    sequence: String,
    alternate: bool,
    home: String,
    after_home: String,
    overflow: bool,
    style: Style,
    before_home: Style,
    visible: bool,
    newline: bool,
    separator: bool,
    screen: Option<Renderer>,
    cells: usize,
    limit: usize,
}

impl ReplayLog {
    pub fn new(alternate: bool, max_cells: usize) -> Self {
        Self {
            alternate,
            limit: max_cells.clamp(1, 100_000),
            ..Self::default()
        }
    }

    pub fn append(&mut self, input: &str) -> String {
        let mut out = String::new();
        let mut start = 0;
        for (i, c) in input.char_indices() {
            if matches!(self.state, State::Text) && !matches!(c, '\x1b' | '\u{80}'..='\u{9f}') {
                continue;
            }
            if start < i {
                self.text(&input[start..i], &mut out);
            }
            start = i + c.len_utf8();
            match self.state {
                State::String { osc, esc } => {
                    self.state = if c == '\u{9c}' || (osc && c == '\x07') || (esc && c == '\\') {
                        State::Text
                    } else {
                        State::String {
                            osc,
                            esc: c == '\x1b',
                        }
                    };
                }
                State::DiscardCsi => {
                    if ('@'..='~').contains(&c) {
                        self.state = State::Text;
                    }
                }
                State::Csi => {
                    if ('@'..='~').contains(&c) {
                        self.state = State::Text;
                        let mut seq = std::mem::take(&mut self.sequence);
                        seq.push(c);
                        self.csi(&seq, c, &mut out);
                    } else if self.sequence.len() >= MAX_ESCAPE {
                        self.sequence.clear();
                        self.state = State::DiscardCsi;
                    } else {
                        self.sequence.push(c);
                    }
                }
                State::Intermediate => {
                    if !(' '..='/').contains(&c) {
                        self.state = State::Text;
                    }
                }
                State::Escape => {
                    self.state = State::Text;
                    match c {
                        '[' => {
                            self.sequence.push_str("\x1b[");
                            self.state = State::Csi;
                        }
                        ']' | 'P' | 'X' | '^' | '_' => {
                            self.state = State::String {
                                osc: c == ']',
                                esc: false,
                            }
                        }
                        'c' => {
                            self.alternate = false;
                            self.clear(true, false, &mut out);
                        }
                        ' '..='/' if self.screen.is_some() => self.state = State::Intermediate,
                        _ => self.text(&format!("\x1b{c}"), &mut out),
                    }
                }
                State::Text => match c {
                    '\x1b' => self.state = State::Escape,
                    '\u{9b}' => {
                        self.sequence.push(c);
                        self.state = State::Csi;
                    }
                    '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => {
                        self.state = State::String {
                            osc: c == '\u{9d}',
                            esc: false,
                        }
                    }
                    _ => self.text(&input[i..start], &mut out),
                },
            }
        }
        if start < input.len() {
            self.text(&input[start..], &mut out);
        }
        out
    }

    fn flush_home(&mut self, out: &mut String) {
        if !self.home.is_empty() {
            out.push_str(&self.home);
            out.push_str(&self.after_home);
            self.newline = false;
            self.discard_home();
        }
    }

    fn discard_home(&mut self) {
        self.home.clear();
        self.after_home.clear();
        self.overflow = false;
    }

    fn text(&mut self, text: &str, out: &mut String) {
        if self.alternate {
            return;
        }
        if self.screen.is_none() {
            self.flush_home(out);
            out.push_str(text);
            self.visible = true;
            self.newline = text.ends_with(['\r', '\n']);
        } else {
            self.paint(text, out);
        }
    }

    fn csi(&mut self, raw: &str, cmd: char, out: &mut String) {
        let params = &raw[2..raw.len() - 1];
        let values: Vec<_> = params
            .trim_start_matches(['?', '>', '<', '='])
            .split(';')
            .map(|s| s.parse::<usize>().ok())
            .collect();
        let first = values[0].unwrap_or(0);
        if matches!(cmd, 'h' | 'l')
            && params.contains('?')
            && values.iter().any(|n| matches!(n, Some(47 | 1047 | 1049)))
        {
            self.alternate = cmd == 'h';
            if self.alternate && !self.home.is_empty() {
                self.style = self.before_home;
                self.discard_home();
            }
            return;
        }
        if self.alternate {
            return;
        }
        if let Some(screen) = self.screen.as_ref() {
            if cmd == 'J' && (first == 2 || (first == 0 && screen.home)) {
                self.clear(false, true, out);
            } else if cmd != 'J' || first != 3 {
                self.paint(raw, out);
            }
            return;
        }
        if matches!(cmd, 'H' | 'f')
            && first <= 1
            && values.get(1).copied().flatten().unwrap_or(0) <= 1
        {
            if self.home.is_empty() {
                self.before_home = self.style;
            }
            self.home = raw.to_owned();
            return;
        }
        if cmd == 'J' && (matches!(first, 1..=3) || (first == 0 && !self.home.is_empty())) {
            self.clear(false, first == 0 || first == 2, out);
            return;
        }
        if !self.home.is_empty() {
            if self.overflow {
                return;
            }
            if self.after_home.len() + raw.len() > MAX_ESCAPE {
                self.after_home.clear();
                self.style = self.before_home;
                self.overflow = true;
                return;
            }
            self.after_home.push_str(raw);
        } else {
            out.push_str(raw);
            self.newline = false;
        }
        if cmd == 'm' && params.bytes().all(|b| b.is_ascii_digit() || b == b';') {
            self.style.apply(&values);
        }
    }

    fn clear(&mut self, reset: bool, preserve: bool, out: &mut String) {
        let mut style = self.style;
        if let Some(screen) = self.screen.take() {
            style = screen.style;
            let prior_len = out.len();
            self.render(&screen.lines, true, out);
            if out.len() > prior_len && !out.ends_with("\r\n") {
                out.push_str("\r\n");
            }
        } else {
            let prior = if self.home.is_empty() {
                self.style
            } else {
                self.before_home
            };
            if !preserve {
                style = prior;
            }
            if prior != Style::default() {
                out.push_str("\x1b[0m");
            }
            if self.visible && !self.newline {
                out.push_str("\r\n");
            }
        }
        self.discard_home();
        self.separator = self.visible;
        self.cells = 0;
        let mut screen = Renderer::new(false);
        if !reset {
            screen.style = style;
        }
        self.screen = Some(screen);
    }

    fn render(&mut self, lines: &[Line], complete: bool, out: &mut String) {
        let end = if complete {
            let Some(last) = lines.iter().rposition(|l| l.cells.iter().any(significant)) else {
                return;
            };
            last + 1
        } else {
            lines.len()
        };
        if self.separator {
            out.push_str("\r\n");
            self.separator = false;
        }
        for (index, line) in lines[..end].iter().enumerate() {
            let mut style = Style::default();
            let len = line
                .cells
                .iter()
                .rposition(significant)
                .map_or(0, |i| i + 1);
            for cell in &line.cells[..len] {
                if cell.width == Width::Continuation {
                    continue;
                }
                if cell.style != style {
                    if style != Style::default() {
                        out.push_str("\x1b[0m");
                    }
                    style = cell.style;
                    style.replay_sgr(out);
                }
                out.push_str(&cell.text);
            }
            if style != Style::default() {
                out.push_str("\x1b[0m");
            }
            if index + 1 < lines.len() || !complete {
                out.push_str("\r\n");
            }
        }
        self.visible = true;
    }

    pub fn finish(mut self) -> String {
        let mut out = String::new();
        if let Some(screen) = self.screen.take() {
            self.render(&screen.lines, true, &mut out);
        } else {
            self.flush_home(&mut out);
        }
        out
    }
}

impl ReplayLog {
    fn paint(&mut self, text: &str, out: &mut String) {
        let Some(mut screen) = self.screen.take() else {
            return;
        };
        let control = text.starts_with(['\x1b', '\u{9b}']);
        if control {
            // Never let a sparse remote cursor allocate an unbounded row or column.
            let bounded;
            let mut input = text;
            if text.starts_with("\x1b[") || text.starts_with('\u{9b}') {
                let cmd = text.chars().last().unwrap();
                if matches!(cmd, 'H' | 'f' | 'B' | 'd' | 'e' | 'E') {
                    let params = &text[2..text.len() - cmd.len_utf8()];
                    let (row, rest) = params
                        .split_once(';')
                        .map_or((params, ""), |(a, _)| (a, &params[a.len()..]));
                    let cap = if matches!(cmd, 'B' | 'E' | 'e') {
                        MAX_ROWS.saturating_sub(screen.row + 1)
                    } else {
                        MAX_ROWS
                    };
                    if row.parse::<usize>().is_ok_and(|n| n > cap) {
                        bounded = format!("\x1b[{}{rest}{cmd}", cap.max(1));
                        input = &bounded;
                    }
                }
            }
            screen.budget = self.limit.saturating_add(MAX_ROWS);
            if screen.feed(input, None).is_err() {
                screen = Renderer::new(false);
            }
            screen.col = screen.col.min(self.limit.saturating_sub(1));
            self.cells = screen.lines.iter().map(|l| l.cells.len()).sum();
            self.drain(&mut screen, out);
        } else {
            for c in text.chars() {
                let before = screen.lines[screen.row].cells.len();
                let row = screen.row;
                screen.budget = self.limit.saturating_add(MAX_ROWS);
                if screen.feed(c.encode_utf8(&mut [0; 4]), None).is_err() {
                    screen = Renderer::new(false);
                    self.cells = 0;
                    continue;
                }
                self.cells = self.cells - before + screen.lines[row].cells.len();
                if self.cells > self.limit || screen.lines.len() > MAX_ROWS {
                    self.drain(&mut screen, out);
                }
            }
        }
        self.screen = Some(screen);
    }

    fn drain(&mut self, screen: &mut Renderer, out: &mut String) {
        let target = if self.cells > self.limit {
            self.limit - self.limit / 4
        } else {
            self.limit
        };
        let mut count = 0;
        while count < screen.row && (screen.lines.len() - count > MAX_ROWS || self.cells > target) {
            self.cells -= screen.lines[count].cells.len();
            count += 1;
        }
        if count > 0 {
            self.render(&screen.lines[..count], false, out);
            screen.lines.drain(..count);
            screen.row -= count;
        }
        if self.cells > target {
            let cells = &mut screen.lines[screen.row].cells;
            let mut cut = (self.cells - target).min(cells.len());
            if cells
                .get(cut)
                .is_some_and(|c| c.width == Width::Continuation)
            {
                cut += 1;
            }
            cells.drain(..cut);
            screen.col = screen.col.saturating_sub(cut);
            self.cells -= cut;
            while self.cells > target && screen.lines.len() > screen.row + 1 {
                let last = &mut screen.lines.last_mut().unwrap().cells;
                let n = (self.cells - target).min(last.len());
                last.truncate(last.len() - n);
                self.cells -= n;
                if last.is_empty() {
                    screen.lines.pop();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_split_control_strings_and_alternate_screens_before_truncation() {
        let mut replay = ReplayLog::new(false, 100_000);
        assert_eq!(replay.append("前\x1b]52;c;"), "前");
        assert_eq!(replay.append(&"private".repeat(180_000)), "");
        assert_eq!(replay.append("\x1b"), "");
        assert_eq!(
            replay.append("\\中\x1bPprivate\x07more\u{9c}\x1b[?10"),
            "中"
        );
        assert_eq!(replay.append("49hpaint\x1b[?1049l后"), "后");
        assert_eq!(replay.finish(), "");
    }

    #[test]
    fn repeated_clear_preserves_previous_frames_and_styles() {
        let mut replay = ReplayLog::new(false, 100_000);
        let mut log = String::new();
        for c in "\x1b[31mold\r\n\x1b[H\x1b[2Jnew\x1b[0m\r\n\x1b[2J\x1b[Hx\x1b[3Gz".chars() {
            log.push_str(&replay.append(c.encode_utf8(&mut [0; 4])));
        }
        log.push_str(&replay.finish());
        assert_eq!(
            log,
            "\x1b[31mold\r\n\x1b[0m\r\n\x1b[31mnew\x1b[0m\r\n\r\nx z"
        );
    }

    #[test]
    fn bounded_screen_spills_completed_rows_and_limits_unbroken_paint() {
        let mut replay = ReplayLog::new(false, 200);
        let lines = "test\r\n".repeat(2000);
        let output = replay.append(&format!("\x1b[2J{lines}"));
        assert!(!output.is_empty());
        assert_eq!(output + &replay.finish(), lines);
        let mut replay = ReplayLog::new(false, 200);
        assert_eq!(replay.append(&format!("\x1bc{}END", "x".repeat(5000))), "");
        let tail = replay.finish();
        assert!(tail.len() <= 200 && tail.ends_with("END"));
    }
}
