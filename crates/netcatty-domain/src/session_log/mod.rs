//! Text, raw and HTML session-log export. Rendering the edited terminal stream
//! preserves shell history around clears while suppressing alternate-screen apps.
mod colors;
mod replay;
pub use replay::ReplayLog;
mod retention;
pub use retention::{apply_connection_history_limits, apply_connection_history_limits_with_replays};
mod echo;
pub use echo::LogEchoFilter;
mod format;
pub use format::needs_overwrite_prompt;
pub mod live;
mod width;

use chrono::{DateTime, Datelike, Local, Timelike};
use colors::Style;
use regex::Regex;
use std::{collections::BTreeSet, path::Path, sync::LazyLock};

static ZERO_WIDTH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{Mn}\p{Me}\u1160-\u11ff\ud7b0-\ud7ff]|[\p{Cf}&&\p{Default_Ignorable_Code_Point}&&[^\u00ad]]").unwrap()
});
static RESERVED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)").unwrap()
});

/// The original detail view uses a short month and local date and time.
pub fn display_date(time: i64, locale: &str) -> String {
    let Some(date) = DateTime::from_timestamp_millis(time).map(|t| t.with_timezone(&Local)) else {
        return "Invalid Date".into();
    };
    let day = date.day();
    let month = date.month();
    let year = date.year();
    let clock = date.format("%H:%M");
    let twelve = date.format("%I:%M");
    match locale {
        "zh-CN" => format!("{year}年{month}月{day}日 {clock}"),
        "zh-TW" => format!(
            "{year}年{month}月{day}日 {}{twelve}",
            if date.hour() < 12 { "上午" } else { "下午" }
        ),
        "ar" => format!(
            "{day} {} {year}، {twelve} {}",
            [
                "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو",
                "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر",
            ][date.month0() as usize],
            if date.hour() < 12 { "ص" } else { "م" }
        ),
        "es" => format!(
            "{day} {} {year}, {clock}",
            ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"]
                [date.month0() as usize]
        ),
        "ru" => format!(
            "{day} {} {year} г., {clock}",
            [
                "янв.",
                "февр.",
                "мар.",
                "апр.",
                "мая",
                "июн.",
                "июл.",
                "авг.",
                "сент.",
                "окт.",
                "нояб.",
                "дек."
            ][date.month0() as usize]
        ),
        _ => date.format("%b %-d, %Y, %I:%M %p").to_string(),
    }
}

/// The HTML document uses the system locale (not the selected UI language).
pub fn document_date(time: i64) -> String {
    let Some(date) = DateTime::from_timestamp_millis(time).map(|t| t.with_timezone(&Local)) else {
        return "Invalid Date".into();
    };
    let locale = sys_locale::get_locale().unwrap_or_default();
    let year = date.year();
    let month = date.month();
    let day = date.day();
    match crate::locale::resolve_supported_locale(&locale) {
        "zh-CN" => format!("{year}/{month}/{day} {}", date.format("%H:%M:%S")),
        "zh-TW" => format!(
            "{year}/{month}/{day} {}{}",
            if date.hour() < 12 { "上午" } else { "下午" },
            date.format("%-I:%M:%S")
        ),
        "es" => format!("{day}/{month}/{year}, {}", date.format("%-H:%M:%S")),
        "ru" => date.format("%d.%m.%Y, %H:%M:%S").to_string(),
        _ if locale
            .to_ascii_lowercase()
            .replace('_', "-")
            .starts_with("en-gb") =>
        {
            date.format("%d/%m/%Y, %H:%M:%S").to_string()
        }
        _ => format!("{month}/{day}/{year}, {}", date.format("%-I:%M:%S %p")),
    }
}

fn safe_segment(raw: &str, fallback: &str) -> String {
    let filename: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut name = filename.trim().to_owned();
    if matches!(name.as_str(), "" | "." | "..") {
        name = fallback.into();
    }
    if name.ends_with('.') {
        let len = name.trim_end_matches('.').len();
        name.replace_range(len.., &"_".repeat(name.len() - len));
    }
    if RESERVED.is_match(&name) {
        name.push('_');
    }
    name
}

fn file_stamp(time: i64) -> String {
    DateTime::from_timestamp_millis(time)
        .map(|d| {
            d.with_timezone(&Local)
                .format("%Y-%m-%dT%H-%M-%S")
                .to_string()
        })
        .unwrap_or_else(|| time.to_string())
}

pub fn default_filename(label: &str, hostname: &str, time: i64) -> String {
    let name = safe_segment(if label.is_empty() { hostname } else { label }, "session");
    let stamp = file_stamp(time);
    format!("{name}_{stamp}.txt")
}

/// A screen is already rendered text. In particular its trailing blank rows
/// and typed markup survive the save dialog unchanged.
pub fn export_plain_screen(path:&Path,text:&str,host:&str,date:&str)->String {
    if path.extension().is_some_and(|ext|ext=="html"){colors::document(&colors::escape(text),host,date,BTreeSet::new())}else{text.to_owned()}
}

pub fn export(path: &Path, raw: &str, host: &str, date: &str) -> Result<String, String> {
    let ext = path.extension().and_then(|s| s.to_str());
    if matches!(ext, Some("log" | "raw")) {
        return Ok(raw.to_owned());
    }
    let html = ext == Some("html");
    let mut state = Renderer::new(false);
    state.feed(raw, None)?;
    state.commit_pending();
    Ok(state.snapshot(html, host, date))
}

#[derive(Default, Clone, PartialEq)]
enum Width {
    #[default]
    Single,
    Wide,
    Continuation,
    Zero,
}
#[derive(Clone)]
struct Cell {
    text: String,
    style: Style,
    width: Width,
}
impl Default for Cell {
    fn default() -> Self {
        Self {
            text: " ".into(),
            style: Style::default(),
            width: Width::Single,
        }
    }
}
fn significant(cell: &Cell) -> bool {
    cell.width == Width::Continuation
        || !matches!(cell.text.as_str(), " " | "\t")
        || cell.style != Style::default()
}
#[derive(Clone, Default)]
struct Line {
    cells: Vec<Cell>,
    timestamp: Option<i64>,
}

#[derive(Default, PartialEq)]
enum ParseState {
    #[default]
    Text,
    Escape,
    Csi,
    Osc,
    OscEscape,
}
struct Renderer {
    lines: Vec<Line>,
    row: usize,
    col: usize,
    base: usize,
    style: Style,
    alternate: bool,
    home: bool,
    started: bool,
    preserved: bool,
    pending: Option<Vec<Line>>,
    budget: usize,
    received: usize,
    parser: ParseState,
    params: String,
    timestamp: Option<i64>,
}
impl Renderer {
    fn new(alternate: bool) -> Self {
        Self {
            lines: vec![Line::default()],
            row: 0,
            col: 0,
            base: 0,
            style: Style::default(),
            alternate,
            home: false,
            started: false,
            preserved: false,
            pending: None,
            budget: 100_000,
            received: 0,
            parser: ParseState::Text,
            params: String::new(),
            timestamp: None,
        }
    }
    fn ensure_row(&mut self) -> Result<(), String> {
        if self.row >= self.lines.len() {
            self.spend(self.row - self.lines.len() + 1)?;
            self.lines.resize_with(self.row + 1, Line::default);
        }
        Ok(())
    }
    fn spend(&mut self, amount: usize) -> Result<(), String> {
        self.budget = self
            .budget
            .checked_sub(amount)
            .ok_or("The terminal data requests an excessively large cursor position.")?;
        Ok(())
    }
    fn snapshot(&self, html: bool, host: &str, date: &str) -> String {
        let mut extra_colors = BTreeSet::new();
        let mut output = String::new();
        let mut line = |row: &Line| {
            let text = if html {
                colors::line_html(&row.cells, &mut extra_colors)
            } else {
                row.cells
                    .iter()
                    .map(|c| c.text.as_str())
                    .collect::<String>()
                    .trim_end_matches([' ', '\t'])
                    .to_owned()
            };
            if !text.is_empty() {
                if let Some(time) = row.timestamp.and_then(DateTime::from_timestamp_millis) {
                    use std::fmt::Write;
                    let _ = write!(
                        output,
                        "[{}] ",
                        time.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S%.3f")
                    );
                }
                output.push_str(&text);
            }
            output.push('\n');
        };
        self.lines[..self.base].iter().for_each(&mut line);
        if let Some(rows) = &self.pending {
            if let Some(last) = rows.iter().rposition(|r| r.cells.iter().any(significant)) {
                rows[..=last].iter().for_each(&mut line);
                line(&Line::default());
            }
        }
        self.lines[self.base..].iter().for_each(line);
        output.truncate(output.trim_end_matches('\n').len());
        if html {
            colors::document(&output, host, date, extra_colors)
        } else {
            output
        }
    }

    fn feed(&mut self, raw: &str, timestamp: Option<i64>) -> Result<(), String> {
        let old = self.received.saturating_mul(3).max(100_000);
        self.received = self.received.saturating_add(raw.len());
        self.budget = self
            .budget
            .saturating_add(self.received.saturating_mul(3).max(100_000) - old);
        self.timestamp = timestamp;
        for c in raw.chars() {
            match self.parser {
                ParseState::Escape => {
                    self.parser = match c {
                        '[' => ParseState::Csi,
                        ']' => ParseState::Osc,
                        'D' | 'E' | 'M' if !self.alternate => {
                            self.index(c)?;
                            ParseState::Text
                        }
                        'c' => {
                            self.alternate = false;
                            self.style = Default::default();
                            self.pending = None;
                            while self
                                .lines
                                .last()
                                .is_some_and(|l| !l.cells.iter().any(significant))
                            {
                                self.lines.pop();
                            }
                            self.preserved = !self.lines.is_empty();
                            self.base = self.lines.len();
                            self.lines.push(Line::default());
                            self.row = self.base;
                            self.col = 0;
                            self.started = true;
                            self.home = false;
                            ParseState::Text
                        }
                        _ => ParseState::Text,
                    };
                    continue;
                }
                ParseState::Csi => {
                    if ('@'..='~').contains(&c) {
                        let params = std::mem::take(&mut self.params);
                        self.csi(&params, c)?;
                        self.parser = ParseState::Text;
                    } else {
                        self.params.push(c);
                    }
                    continue;
                }
                ParseState::Osc | ParseState::OscEscape => {
                    self.parser = match c {
                        '\x07' => ParseState::Text,
                        '\\' if self.parser == ParseState::OscEscape => ParseState::Text,
                        '\x1b' => ParseState::OscEscape,
                        _ => ParseState::Osc,
                    };
                    continue;
                }
                ParseState::Text => {}
            }
            match c {
                '\x1b' => self.parser = ParseState::Escape,
                '\u{9b}' => self.parser = ParseState::Csi,
                _ if self.alternate => {}
                '\r' => {
                    self.col = 0;
                    self.home = false;
                }
                '\u{84}' => self.index('D')?,
                '\n' | '\u{85}' => self.index('E')?,
                '\u{8d}' => self.index('M')?,
                '\x08' => self.col = self.col.saturating_sub(1),
                '\t' => {
                    for _ in 0..8 - self.col % 8 {
                        self.write(' ')?;
                    }
                }
                _ if c >= ' ' && c != '\x7f' => self.write(c)?,
                _ => {}
            }
        }
        Ok(())
    }
    // ESC and C1 spellings of IND, NEL and RI have identical cursor effects.
    fn index(&mut self, control: char) -> Result<(), String> {
        if control == 'M' {
            self.row = self.row.saturating_sub(1).max(self.base);
        } else {
            if control == 'E' {
                self.col = 0;
            }
            self.row = self.row.saturating_add(1);
        }
        self.home = false;
        self.ensure_row()
    }
    fn csi(&mut self, params: &str, command: char) -> Result<(), String> {
        let values: Vec<Option<usize>> = params
            .trim_start_matches(['?', '>', '<', '='])
            .split(';')
            .map(|s| s.parse::<usize>().ok())
            .collect();
        let first = values.first().copied().flatten().unwrap_or(0);
        let n = first.max(1);
        if params.contains('?')
            && matches!(command, 'h' | 'l')
            && values.iter().any(|v| matches!(v, Some(47 | 1047 | 1049)))
        {
            self.alternate = command == 'h';
            return Ok(());
        }
        if self.alternate {
            return Ok(());
        }
        match command {
            'A' | 'F' => {
                self.row = self.row.saturating_sub(n).max(self.base);
                if command == 'F' {
                    self.col = 0;
                }
            }
            'B' | 'E' | 'e' => {
                self.row = self.row.saturating_add(n);
                if command == 'E' {
                    self.col = 0;
                }
            }
            'C' | 'a' => self.col = self.col.saturating_add(n),
            'D' => self.col = self.col.saturating_sub(n),
            'G' | '`' => self.col = n - 1,
            'd' => self.row = self.base.saturating_add(n - 1),
            'X' => return self.edit_chars(command, n),
            '@' | 'P' if params.bytes().all(|b| b.is_ascii_digit()) => {
                return self.edit_chars(command, n);
            }
            'H' | 'f' => {
                self.row = self.base.saturating_add(n - 1);
                self.col = values
                    .get(1)
                    .copied()
                    .flatten()
                    .unwrap_or(1)
                    .saturating_sub(1);
                self.home = self.row == self.base && self.col == 0;
                return self.ensure_row();
            }
            'K' => {
                self.erase_line(first);
                return Ok(());
            }
            'J' => {
                self.erase_screen(first);
                return Ok(());
            }
            'm' => {
                self.style.apply(&values);
                return Ok(());
            }
            _ => return Ok(()),
        }
        self.home = false;
        self.ensure_row()
    }
    fn edit_chars(&mut self, command: char, n: usize) -> Result<(), String> {
        let col = self.col;
        let len = self.lines[self.row].cells.len();
        if col >= len {
            return Ok(());
        }
        let end = col.saturating_add(n).min(len);
        // A log has no viewport width. Electron caps each ICH at 4096 cells.
        let inserted = n.min(4096);
        if command == '@' {
            self.spend(inserted)?;
        }
        let row = &mut self.lines[self.row];
        let line = &mut row.cells;
        if command == 'X' {
            if !line[col..end].iter().any(significant) {
                return Ok(());
            }
            for i in col..end {
                Self::clear_wide(line, i);
                line[i] = Cell::default();
            }
        } else {
            // A shift may cut a wide glyph at either edge of a deletion.
            if line[col].width == Width::Continuation {
                Self::clear_wide(line, col);
            }
            if command == 'P' {
                if line
                    .get(end)
                    .is_some_and(|cell| cell.width == Width::Continuation)
                {
                    Self::clear_wide(line, end);
                }
                line.drain(col..end);
            } else {
                let blank = Cell {
                    style: self.style,
                    ..Cell::default()
                };
                line.splice(col..col, std::iter::repeat_n(blank, inserted));
            }
        }
        if self.timestamp.is_some() {
            row.timestamp = self.timestamp;
        }
        Ok(())
    }
    fn clear_wide(line: &mut [Cell], col: usize) {
        if col >= line.len() {
            return;
        }
        let start = if line[col].width == Width::Continuation {
            col.saturating_sub(1)
        } else {
            col
        };
        if line[start].width == Width::Wide {
            for cell in line.iter_mut().skip(start).take(2) {
                *cell = Cell::default();
            }
        }
    }
    fn write(&mut self, c: char) -> Result<(), String> {
        let width = if c.is_ascii() {
            1
        } else if ZERO_WIDTH.is_match(c.encode_utf8(&mut [0; 4])) {
            0
        } else {
            let value = c as u32;
            let i = width::WIDE.partition_point(|(_, end)| *end < value);
            if width::WIDE.get(i).is_some_and(|(start, _)| value >= *start) {
                2
            } else {
                1
            }
        };
        let end = self
            .col
            .checked_add(width.max(1))
            .ok_or("Invalid cursor position.")?;
        let grow = end.saturating_sub(self.lines[self.row].cells.len());
        self.spend(grow)?;
        if let Some(time) = self.timestamp {
            self.lines[self.row].timestamp = Some(time);
        }
        let line = &mut self.lines[self.row].cells;
        if grow > 0 {
            line.resize_with(end, Default::default);
        }
        if width == 0 {
            let mut prev = self.col.checked_sub(1);
            if prev.is_some_and(|p| line[p].width == Width::Continuation) {
                prev = prev.and_then(|p| p.checked_sub(1));
            }
            if let Some(p) = prev {
                line[p].text.push(c);
            } else {
                let cell = &mut line[self.col];
                if cell.width != Width::Zero {
                    *cell = Cell {
                        text: String::new(),
                        style: self.style,
                        width: Width::Zero,
                    };
                }
                cell.text.push(c);
            }
        } else {
            let mut text = if line[self.col].width == Width::Zero {
                std::mem::take(&mut line[self.col].text)
            } else {
                String::new()
            };
            text.push(c);
            for i in self.col..end {
                Self::clear_wide(line, i);
            }
            line[self.col] = Cell {
                text,
                style: self.style,
                width: if width == 2 {
                    Width::Wide
                } else {
                    Width::Single
                },
            };
            if width == 2 {
                line[self.col + 1] = Cell {
                    text: String::new(),
                    style: self.style,
                    width: Width::Continuation,
                };
            }
            self.col = end;
        }
        self.home = false;
        self.started = false;
        Ok(())
    }
    fn erase_line(&mut self, mode: usize) {
        let row = &mut self.lines[self.row];
        let line = &mut row.cells;
        let changed = match mode {
            1 => line
                .iter()
                .take(self.col.saturating_add(1))
                .any(significant),
            2 => line.iter().any(significant),
            _ => line
                .get(self.col..)
                .is_some_and(|cells| cells.iter().any(significant)),
        };
        if changed && self.timestamp.is_some() {
            row.timestamp = self.timestamp;
        }
        match mode {
            1 => {
                for i in 0..line.len().min(self.col.saturating_add(1)) {
                    Self::clear_wide(line, i);
                    line[i] = Cell::default();
                }
            }
            2 => line.clear(),
            _ => {
                if line
                    .get(self.col)
                    .is_some_and(|cell| cell.width == Width::Continuation)
                {
                    Self::clear_wide(line, self.col);
                }
                line.truncate(self.col);
            }
        }
    }
    fn erase_screen(&mut self, mode: usize) {
        match mode {
            3 => self.commit_pending(),
            2 if self.preserved => {
                let active = &mut self.lines[self.base..];
                if active.iter().any(|l| l.cells.iter().any(significant)) {
                    self.pending = Some(active.to_vec());
                }
                active.fill(Line::default());
                self.home = false;
                self.started = true;
            }
            2 => self.start_screen(),
            1 => {
                for line in &mut self.lines[self.base..self.row] {
                    *line = Line::default();
                }
                self.erase_line(1);
            }
            _ if self.row == self.base && self.col == 0 && self.home && !self.preserved => {
                self.start_screen()
            }
            _ => {
                self.erase_line(0);
                self.lines.truncate(self.row + 1);
            }
        }
    }
    fn start_screen(&mut self) {
        if self.started {
            return;
        }
        self.preserved = self.lines.iter().any(|l| l.cells.iter().any(significant));
        if !self.preserved {
            self.lines.clear();
        }
        self.row = self.lines.len();
        self.base = self.row;
        self.lines.push(Line::default());
        self.col = 0;
        self.home = false;
        self.started = true;
        self.pending = None;
    }
    fn commit_pending(&mut self) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        while pending
            .last()
            .is_some_and(|l| !l.cells.iter().any(significant))
        {
            pending.pop();
        }
        let mut active = self.lines.split_off(self.base);
        let offset = self.row - self.base;
        self.lines.append(&mut pending);
        self.lines.push(Line::default());
        self.base = self.lines.len();
        self.row = self.base + offset;
        self.lines.append(&mut active);
        self.home = false;
        self.started = true;
        self.preserved = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connection_log_localized_clock_matches_the_replay_header() {
        use chrono::TimeZone;
        let time = Local.with_ymd_and_hms(2026, 3, 7, 7, 8, 0).earliest().unwrap();
        for (locale, date, separator, clock) in [
            ("ar", "7 مارس 2026", "، ", "07:08 ص"),
            ("ru", "7 мар. 2026 г.", ", ", "07:08"),
            ("es", "7 mar 2026", ", ", "07:08"),
            ("en", "Mar 7, 2026", ", ", "07:08 AM"),
            ("zh-CN", "2026年3月7日", " ", "07:08"),
            ("zh-TW", "2026年3月7日", " ", "上午07:08"),
        ] {
            let ms = time.timestamp_millis();
            assert_eq!(date_and_clock(ms, locale), (date.to_owned(), clock.to_owned()));
            assert_eq!(display_date(ms, locale), format!("{date}{separator}{clock}"));
        }
        for (hour, expected) in [(0, "12:08 ص"), (12, "12:08 م"), (17, "05:08 م")] {
            let ms = time.with_hour(hour).unwrap().timestamp_millis();
            assert_eq!(date_and_clock(ms, "ar").1, expected);
        }
    }

    #[test]
    fn original_recorded_outputs_keep_the_same_text_and_html() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("original_cases.json")).unwrap();
        assert!(cases.len() > 50);
        for case in cases {
            let raw = case["raw"].as_str().unwrap();
            let txt = export(Path::new("test.txt"), raw, "host", "date").unwrap();
            assert_eq!(txt, case["txt"].as_str().unwrap(), "{}", case["label"]);
            let html = export(Path::new("test.html"), raw, "host", "date").unwrap();
            let contents = html
                .split_once("<div class=\"content\">")
                .unwrap()
                .1
                .strip_suffix("</div>\n</body>\n</html>")
                .unwrap();
            assert_eq!(
                contents,
                case["html"].as_str().unwrap(),
                "{}",
                case["label"]
            );
            assert_eq!(
                export(Path::new("test.log"), raw, "host", "date").unwrap(),
                raw
            );
        }
    }
    #[test]
    fn filename_preserves_unicode_and_replaces_invalid_local_names() {
        for (name, expected) in [
            (" 本地/项目 ", "本地_项目_"),
            ("CON.txt", "CON.txt__"),
            (".", "session_"),
            ("a..", "a___"),
            ("a\u{85}b", "a_b_"),
        ] {
            assert!(default_filename(name, "", 0).starts_with(expected));
        }
    }
}

/// Keep the first of duplicate clip IDs. Older records stored a single video ID
/// with its duration, MIME type and size at the top level.
pub fn recording_clips(
    log: &crate::models::ConnectionLog,
) -> Vec<crate::models::RemoteDesktopRecordingClip> {
    let mut seen = BTreeSet::new();
    let clips: Vec<_> = log
        .recordings
        .iter()
        .flatten()
        .filter(|clip| !clip.id.is_empty() && seen.insert(&clip.id))
        .cloned()
        .collect();
    if !clips.is_empty() {
        return clips;
    }
    let Some(id) = log.recording_id.as_ref().filter(|id| !id.is_empty()) else {
        return vec![];
    };
    let numeric = |key: &str| {
        log.extras
            .get(key)
            .and_then(|v| v.as_f64())
            .unwrap_or_default()
            .max(0.) as u64
    };
    let duration = numeric("recordingDurationMs");
    let dt = i64::try_from(duration).unwrap_or(i64::MAX);
    let end = log
        .end_time
        .unwrap_or_else(|| log.start_time.saturating_add(dt));
    vec![crate::models::RemoteDesktopRecordingClip {
        id: id.clone(),
        started_at: if duration == 0 {
            log.start_time
        } else {
            log.start_time.max(end.saturating_sub(dt))
        },
        ended_at: end,
        duration_ms: duration,
        bytes: numeric("recordingBytes"),
        mime_type: log
            .extras
            .get("recordingMimeType")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("video/webm")
            .into(),
        has_audio: log
            .extras
            .get("recordingHasAudio")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        has_thumbnail: None,
        width: None,
        height: None,
    }]
}

pub fn date_and_clock(time: i64, locale: &str) -> (String, String) {
    let text = display_date(time, locale);
    let parts = if locale.starts_with("zh") {
        text.split_once(' ')
    } else if locale == "ar" {
        text.rsplit_once("، ")
    } else {
        text.rsplit_once(", ")
    };
    parts.map_or_else(
        || (text.clone(), String::new()),
        |(d, t)| (d.into(), t.into()),
    )
}

#[cfg(test)]
mod cursor_tests;
